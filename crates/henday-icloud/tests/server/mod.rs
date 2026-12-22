//! A CalDAV server with a made-up account, answering as iCloud does: enough
//! to try the client on without one. Its calendars are on another port than
//! the one asked first, as iCloud's are on another host.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard};

pub const USER: &str = "someone@example.com";
pub const PASSWORD: &str = "abcd-efgh-ijkl-mnop";

#[derive(Clone, Default)]
pub struct Calendar {
    pub name: String,
    pub colour: String,
    /// `VEVENT`, or `VTODO` for reminders.
    pub kind: &'static str,
    /// iCalendar by file name.
    pub files: BTreeMap<String, String>,
    /// Whether the account may only read it.
    pub read_only: bool,
    /// Whether somebody else shares it.
    pub shared: bool,
}

type Meanwhile = dyn FnOnce(&mut BTreeMap<String, Calendar>) + Send;

#[derive(Default)]
pub struct State {
    pub calendars: BTreeMap<String, Calendar>,
    /// Every request there's been: its method, path and how many files it
    /// asked for.
    pub asked: Vec<(String, String, usize)>,
    /// An answer to give instead to any request with this in its path.
    pub instead: Option<(&'static str, String)>,
    /// What somebody else does just before the next change gets here.
    pub meanwhile: Option<Box<Meanwhile>>,
    /// Whether changes are made, but nothing said of it.
    pub silent: bool,
    /// Whether a new calendar's name isn't listened to, as some servers don't.
    pub deaf: bool,
}

#[derive(Clone)]
pub struct Server {
    pub address: String,
    state: Arc<Mutex<State>>,
}

impl Server {
    /// One on `port`, or on any that's free for 0.
    pub fn start(port: u16, state: State) -> Server {
        let state = Arc::new(Mutex::new(state));
        let first = TcpListener::bind(("127.0.0.1", port)).unwrap();
        let second = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = |listener: &TcpListener| format!("http://{}", listener.local_addr().unwrap());
        let (server, home) = (address(&first), address(&second));
        for listener in [first, second] {
            let (state, home) = (state.clone(), home.clone());
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let (state, home) = (state.clone(), home.clone());
                    std::thread::spawn(move || serve(stream, &state, &home));
                }
            });
        }
        Server {
            address: server,
            state,
        }
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }
}

fn serve(stream: TcpStream, state: &Mutex<State>, home: &str) -> Option<()> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut stream = stream;
    loop {
        let mut first = String::new();
        if reader.read_line(&mut first).ok()? == 0 {
            return None;
        }
        let mut words = first.split_whitespace();
        let (method, path) = (words.next()?.to_owned(), words.next()?.to_owned());
        let (mut length, mut signed_in, mut only_if) = (0, false, None);
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).ok()?;
            let Some((name, value)) = line.trim().split_once(": ") else {
                break;
            };
            match name.to_lowercase().as_str() {
                "if-match" => only_if = Some(value.to_owned()),
                "if-none-match" => only_if = Some(String::new()),
                "content-length" => length = value.parse().ok()?,
                // USER:PASSWORD, in base64.
                "authorization" => {
                    signed_in =
                        value == "Basic c29tZW9uZUBleGFtcGxlLmNvbTphYmNkLWVmZ2gtaWprbC1tbm9w"
                }
                _ => {}
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).ok()?;
        let body = String::from_utf8_lossy(&body);
        let mut state = state.lock().unwrap();
        let files = body.matches(".ics").count();
        state.asked.push((method.clone(), path.clone(), files));
        let instead = state.instead.as_ref();
        let answer = match instead.filter(|(part, _)| path.contains(part)) {
            Some((_, answer)) => answer.clone(),
            None if !signed_in => "HTTP/1.1 401 Unauthorized\r\n\
                 WWW-Authenticate: Basic realm=\"MMCalDav\"\r\nContent-Length: 0\r\n\r\n"
                .into(),
            None if matches!(&*method, "PUT" | "DELETE" | "MKCOL" | "PROPPATCH") => {
                if let Some(meanwhile) = state.meanwhile.take() {
                    meanwhile(&mut state.calendars);
                }
                let answer = change(&mut state, &method, &path, &body, only_if.as_deref());
                if state.silent {
                    return None;
                }
                answer
            }
            None => answer(&state, &method, &path, &body, home),
        };
        drop(state);
        stream.write_all(answer.as_bytes()).ok()?;
    }
}

/// An answer of `status` with `body`.
pub fn said(status: &str, body: &str) -> String {
    let length = body.len();
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/xml; charset=UTF-8\r\n\
         Content-Length: {length}\r\n\r\n{body}"
    )
}

/// Tells one version of anything from another.
fn tag(of: &impl std::hash::Hash) -> String {
    use std::hash::{DefaultHasher, Hasher};
    let mut hasher = DefaultHasher::new();
    of.hash(&mut hasher);
    format!("{:x}", hasher.finish())
}

/// What's between `<name …>` and its end, whatever it's prefixed with.
fn within(body: &str, name: &str) -> Option<String> {
    let at = body
        .find(&format!("{name}>"))
        .or_else(|| body.find(&format!("{name} ")))?;
    let text = &body[at + body[at..].find('>')? + 1..];
    let text = &text[..text.find("</")?];
    Some(
        text.replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&"),
    )
}

/// Makes, renames or deletes a whole calendar.
fn change_calendar(state: &mut State, method: &str, id: &str, body: &str) -> String {
    let there = state.calendars.get(id);
    if there.is_some_and(|one| one.read_only) {
        return said("403 Forbidden", "");
    }
    match (method, there.is_some()) {
        ("MKCOL", false) => {
            let name = within(body, "displayname").filter(|_| !state.deaf);
            let made = Calendar {
                name: name.unwrap_or_else(|| "untitled".into()),
                colour: within(body, "calendar-color").unwrap_or_default(),
                kind: "VEVENT",
                ..Calendar::default()
            };
            state.calendars.insert(id.to_owned(), made);
            said("201 Created", "")
        }
        ("PROPPATCH", true) => {
            let name = within(body, "displayname").unwrap_or_default();
            state.calendars.get_mut(id).unwrap().name = name;
            let body = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?><multistatus xmlns=\"DAV:\">\
                 <response><href>/77/calendars/{id}/</href><propstat><prop><displayname/></prop>\
                 <status>HTTP/1.1 200 OK</status></propstat></response></multistatus>"
            );
            said("207 Multi-Status", &body)
        }
        ("DELETE", true) => {
            state.calendars.remove(id);
            "HTTP/1.1 204 No Content\r\n\r\n".into()
        }
        ("MKCOL", true) => said("405 Method Not Allowed", ""),
        _ => said("404 Not Found", ""),
    }
}

/// Makes a change, if the file's still the one it's to be made to. `only_if`
/// is its tag, or nothing if there's to be none.
fn change(
    state: &mut State,
    method: &str,
    path: &str,
    body: &str,
    only_if: Option<&str>,
) -> String {
    let place = path
        .strip_prefix("/77/calendars/")
        .and_then(|rest| rest.split_once('/'));
    let Some((id, name)) = place else {
        return said("405 Method Not Allowed", "");
    };
    if name.is_empty() {
        return change_calendar(state, method, id, body);
    }
    let Some(calendar) = state.calendars.get_mut(id) else {
        return said("404 Not Found", "");
    };
    if calendar.read_only {
        return said("403 Forbidden", "");
    }
    let now = calendar.files.get(name);
    let now = now.map_or(String::new(), |text| format!("\"{}\"", tag(text)));
    // Never without saying what it's a change to.
    if only_if != Some(&now) {
        return said("412 Precondition Failed", "");
    }
    if method == "DELETE" {
        calendar.files.remove(name);
        return "HTTP/1.1 204 No Content\r\n\r\n".into();
    }
    if !body.starts_with("BEGIN:VCALENDAR\r\n") || !body.contains("\r\nUID:") {
        return said("400 Bad Request", "");
    }
    calendar.files.insert(name.to_owned(), body.to_owned());
    said(
        if now.is_empty() {
            "201 Created"
        } else {
            "204 No Content"
        },
        "",
    )
}

fn answer(state: &State, method: &str, path: &str, body: &str, home: &str) -> String {
    let many = |responses: String| {
        let body = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
             <multistatus xmlns=\"DAV:\">{responses}</multistatus>"
        );
        said("207 Multi-Status", &body)
    };
    let one = |href: &str, properties: String| {
        format!(
            "<response><href>{href}</href><propstat><prop>{properties}</prop>\
             <status>HTTP/1.1 200 OK</status></propstat></response>"
        )
    };
    let calendar = path
        .strip_prefix("/77/calendars/")
        .and_then(|rest| state.calendars.get(rest.trim_end_matches('/')));
    match (method, path) {
        ("PROPFIND", "/") => many(one(
            "/",
            "<current-user-principal><href>/77/principal/</href></current-user-principal>".into(),
        )),
        ("PROPFIND", "/77/principal/") if body.contains("user-address-set") => many(one(
            path,
            format!(
                "<calendar-user-address-set xmlns=\"urn:ietf:params:xml:ns:caldav\">\
                 <href xmlns=\"DAV:\">mailto:{USER}</href>\
                 <href xmlns=\"DAV:\">/77/principal/</href></calendar-user-address-set>"
            ),
        )),
        ("PROPFIND", "/77/principal/") => many(one(
            path,
            format!(
                "<calendar-home-set xmlns=\"urn:ietf:params:xml:ns:caldav\">\
                 <href xmlns=\"DAV:\">{home}/77/calendars/</href></calendar-home-set>"
            ),
        )),
        ("PROPFIND", "/77/calendars/") => {
            let mut all = one(path, "<resourcetype><collection/></resourcetype>".into());
            all += &one(
                "/77/calendars/inbox/",
                "<resourcetype><collection/>\
                 <schedule-inbox xmlns=\"urn:ietf:params:xml:ns:caldav\"/></resourcetype>"
                    .into(),
            );
            for (id, calendar) in &state.calendars {
                all += &one(
                    &format!("/77/calendars/{id}/"),
                    format!(
                        "<displayname>{}</displayname><resourcetype><collection/>\
                         <calendar xmlns=\"urn:ietf:params:xml:ns:caldav\"/>{}</resourcetype>\
                         <calendar-color xmlns=\"http://apple.com/ns/ical/\">{}</calendar-color>\
                         <supported-calendar-component-set xmlns=\"urn:ietf:params:xml:ns:caldav\">\
                         <comp name=\"{}\"/></supported-calendar-component-set>\
                         <getctag xmlns=\"http://calendarserver.org/ns/\">{}</getctag>\
                         <current-user-privilege-set><privilege><read/></privilege>{}\
                         </current-user-privilege-set>",
                        calendar.name.replace('&', "&amp;").replace('<', "&lt;"),
                        match calendar.shared {
                            true => "<shared xmlns=\"http://calendarserver.org/ns/\"/>",
                            false => "",
                        },
                        calendar.colour,
                        calendar.kind,
                        tag(&calendar.files),
                        match calendar.read_only {
                            true => "",
                            false => "<privilege><write/></privilege>",
                        }
                    ),
                );
            }
            many(all)
        }
        ("REPORT", _) if let Some(calendar) = calendar => {
            let whole = body.contains("calendar-multiget");
            let files = calendar
                .files
                .iter()
                .filter(|(name, _)| !whole || body.contains(&format!("{path}{name}<")));
            let files = files.map(|(name, text)| {
                let mut properties = format!("<getetag>\"{}\"</getetag>", tag(text));
                if whole {
                    let text = text.replace('&', "&amp;").replace('<', "&lt;");
                    properties += &format!(
                        "<calendar-data xmlns=\"urn:ietf:params:xml:ns:caldav\">{text}</calendar-data>"
                    );
                }
                one(&format!("{path}{name}"), properties)
            });
            many(files.collect())
        }
        _ => said("404 Not Found", ""),
    }
}

/// An event's file: `lines` of it, each ended by a line feed.
pub fn file(lines: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:-//Apple Inc.//iCloud//EN\n\
         BEGIN:VEVENT\nUID:1\nDTSTAMP:20261201T000000Z\n{lines}END:VEVENT\nEND:VCALENDAR\n"
    )
}

/// A made-up December.
pub fn december() -> State {
    let mut state = State::default();
    let calendar = |name: &str, colour: &str, kind, files: &[(&str, &str)]| Calendar {
        name: name.into(),
        colour: colour.into(),
        kind,
        files: files
            .iter()
            .map(|(name, lines)| (format!("{name}.ics"), file(lines)))
            .collect(),
        read_only: false,
        shared: false,
    };
    let family = calendar(
        "Family",
        "#FF2968FF",
        "VEVENT",
        &[
            (
                "train",
                "SUMMARY:Train to York\nLOCATION:Platform 4\nDTSTART;TZID=Europe/London:20261223T101500\nDTEND;TZID=Europe/London:20261223T123000\nDESCRIPTION:Seats 21 and 22 & a table\n",
            ),
            (
                "away",
                "SUMMARY:At Gran's\nDTSTART;VALUE=DATE:20261223\nDTEND;VALUE=DATE:20261227\n",
            ),
            (
                "choir",
                "SUMMARY:Choir\nDTSTART;TZID=Europe/London:20261103T190000\nDURATION:PT1H30M\nRRULE:FREQ=WEEKLY\nEXDATE;TZID=Europe/London:20261229T190000\n",
            ),
        ],
    );
    let club = calendar(
        "Running club",
        "#1BADF8",
        "VEVENT",
        &[(
            "run",
            "SUMMARY:Long run\nDTSTART:20261220T080000Z\nDTEND:20261220T100000Z\n",
        )],
    );
    let reminders = calendar("Reminders", "#CCCCCC", "VTODO", &[]);
    state.calendars.insert("family".into(), family);
    state.calendars.insert("club".into(), club);
    state.calendars.insert("reminders".into(), reminders);
    state
}

/// Asked to dinner by Sam, with Alex, and to a run each week.
pub fn invited(state: &mut State) {
    let me = format!("ATTENDEE;CN=Me;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:{USER}\n");
    let dinner = format!(
        "SUMMARY:Dinner with Sam\n\
         ORGANIZER;CN=Sam Carter;EMAIL=sam@example.com:/78/principal/\n\
         ATTENDEE;CN=Sam Carter;PARTSTAT=ACCEPTED;EMAIL=sam@example.com:/78/principal/\n\
         ATTENDEE;CN=Alex Reed;PARTSTAT=TENTATIVE:mailto:alex@example.com\n{me}\
         DTSTART;TZID=Europe/London:20261224T190000\nDURATION:PT2H\n"
    );
    let run = format!(
        "SUMMARY:Club run\nORGANIZER;CN=Jo Ellis:mailto:jo@example.com\n{me}\
         DTSTART;TZID=Europe/London:20261226T140000\nDURATION:PT1H\nRRULE:FREQ=WEEKLY\n"
    );
    let mut add = |calendar: &str, name: &str, lines: &str| {
        let calendar = state.calendars.get_mut(calendar).expect("it's there");
        calendar.files.insert(format!("{name}.ics"), file(lines));
    };
    add("family", "guests", &dinner);
    add("club", "club-run", &run);
}
