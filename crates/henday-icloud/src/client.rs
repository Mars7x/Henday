//! Asking the server.

use crate::guests::address;
use crate::read::{Unreadable, read_for};
use base64::Engine;
use henday_core::{CalendarId, Change, Event, EventId};
use http::header::{AUTHORIZATION, HeaderValue, LOCATION};
use http::{Request, Uri};
use libdav::caldav::{
    CalendarComponent, CreateCalendar, GetCalendarResources, ListCalendarResources,
};
use libdav::dav::put_resource::PutResourceParseError;
use libdav::dav::{Delete, Propfind, SetProperty};
use libdav::requests::{DavRequest, ParseResponseError};
use libdav::{Depth, PropertyName, names};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::time::Duration;
use zeroize::Zeroizing;

const ICLOUD: &str = "https://caldav.icloud.com";
/// How many events are asked for at a time.
const BATCH: usize = 50;
/// The most of an answer that's read.
const LARGEST: u64 = 64 << 20;
/// How many times an address may send us on to another.
const MOVES: usize = 5;

/// A calendar's tag, which changes with anything in it.
static TAG: PropertyName = PropertyName::from_static(names::CALENDAR_SERVER, "getctag");
/// What the account may do with a calendar (RFC 3744).
static MAY: PropertyName = PropertyName::from_static(names::DAV, "current-user-privilege-set");

/// Said of a calendar somebody else shares (CalendarServer's sharing).
static SHARED: PropertyName = PropertyName::from_static(names::CALENDAR_SERVER, "shared");

/// Which way of reading files this is. After another, they're all read again.
const READING: u32 = 2;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The password's wrong, or was taken back.
    #[error("iCloud didn’t accept the email address or password")]
    SignedOut,
    #[error("iCloud can’t be reached")]
    Offline(#[source] ureq::Error),
    /// It's there, and won't answer: it's busy, or broken.
    #[error("iCloud isn’t answering just now ({0})")]
    Refused(u16),
    #[error("iCloud sent something that can’t be read: {0}")]
    Unexpected(String),
}

/// One more attempt for an interrupted request. A refusal that needs
/// the reader's attention (for example, no permission) is final.
fn calendar_request<T>(mut request: impl FnMut(bool) -> Result<T, Error>) -> Result<T, Error> {
    match request(false) {
        Err(Error::Offline(_) | Error::Refused(408 | 500 | 502 | 503 | 504)) => {
            #[cfg(not(test))]
            std::thread::sleep(Duration::from_secs(1));
            request(true)
        }
        answer => answer,
    }
}

/// A password: out of logs, and wiped once it's done with.
#[derive(Clone)]
pub struct Password(Zeroizing<String>);

impl Password {
    pub fn new(password: impl Into<String>) -> Self {
        Password(Zeroizing::new(password.into()))
    }

    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Password {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Password")
    }
}

/// A calendar there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    address: Uri,
    pub name: String,
    /// As `0xrrggbb`.
    pub colour: Option<u32>,
    /// Whether events in it can only be looked at.
    pub read_only: bool,
    /// Whether it's somebody else's, who shares it.
    pub shared: bool,
    tag: Option<String>,
}

impl Found {
    /// Its path, the same whichever of iCloud's hosts has it.
    pub fn path(&self) -> &str {
        self.address.path()
    }
}

/// What's here already of a calendar.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    #[serde(default)]
    reading: u32,
    tag: Option<String>,
    /// Its files by their paths.
    files: BTreeMap<String, File>,
}

impl Progress {
    /// Notes that `event`'s file, at `path`, has been written to from here.
    /// It's seen for itself next time, and missed if it goes.
    pub fn wrote(&mut self, path: &str, event: &EventId) {
        self.tag = None;
        let file = self.files.entry(path.to_owned()).or_default();
        if file.events.is_empty() {
            file.events.push(event.clone());
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct File {
    /// Changes with the file.
    tag: Option<String>,
    events: Vec<EventId>,
}

pub struct Client {
    agent: ureq::Agent,
    server: Uri,
    authorization: HeaderValue,
    /// Where the account's calendars are, once that's been asked.
    home: RefCell<Option<Uri>>,
    /// What the account's called where it's asked to events.
    mine: RefCell<Vec<String>>,
}

impl Client {
    pub fn icloud(user: &str, password: &Password) -> Client {
        Client::at(Uri::from_static(ICLOUD), user, password)
    }

    /// One for another server: only for trying it without iCloud.
    pub fn at(server: Uri, user: &str, password: &Password) -> Client {
        let agent = ureq::Agent::config_builder()
            .user_agent("Henday")
            .timeout_global(Some(Duration::from_secs(60)))
            .timeout_connect(Some(Duration::from_secs(15)))
            .allow_non_standard_methods(true)
            // Both are looked at here: an answer that isn't "yes" says
            // which, and nobody else is sent the password.
            .http_status_as_error(false)
            .max_redirects(0)
            .build()
            .new_agent();
        let pair = Zeroizing::new(format!("{user}:{}", password.reveal()));
        let pair = Zeroizing::new(base64::engine::general_purpose::STANDARD.encode(&*pair));
        let mut authorization =
            HeaderValue::try_from(format!("Basic {}", *pair)).expect("base64 can be in a header");
        authorization.set_sensitive(true);
        Client {
            agent,
            server,
            authorization,
            home: RefCell::default(),
            mine: RefCell::new(vec![address(user)]),
        }
    }

    /// Whether the password may be sent to `address`: the server it's for,
    /// or another of iCloud's, and never in the open.
    fn trusts(&self, address: &Uri) -> bool {
        let host = address.host().unwrap_or_default();
        let ours = self.server.host().unwrap_or_default();
        let icloud = |host: &str| host == "icloud.com" || host.ends_with(".icloud.com");
        let same = host == ours || (icloud(ours) && icloud(host));
        let private = match address.scheme_str() {
            Some("https") => true,
            Some("http") => matches!(host, "127.0.0.1" | "[::1]" | "localhost"),
            _ => false,
        };
        same && private
    }

    /// Asks `what` at `address`, going on to wherever that sends us: the
    /// answer, and where it came from.
    pub(crate) fn ask<R>(&self, address: &Uri, what: &R) -> Result<(R::Response, Uri), Error>
    where
        R: DavRequest,
        R::ParseError: Into<Error>,
    {
        let unexpected = |error: &dyn std::fmt::Display| Error::Unexpected(error.to_string());
        let mut request = what
            .prepare_request(address.clone())
            .map_err(|error| unexpected(&error))?;
        for _ in 0..MOVES {
            let at = request.uri().clone();
            if !self.trusts(&at) {
                return Err(Error::Unexpected(format!(
                    "it’s at {at}, which isn’t iCloud’s"
                )));
            }
            let mut sent = Request::builder().method(request.method()).uri(&at);
            for (name, value) in request.headers() {
                sent = sent.header(name, value);
            }
            let sent = sent
                .header(AUTHORIZATION, &self.authorization)
                .body(request.body().as_str())
                .map_err(|error| unexpected(&error))?;
            let mut answer = self.agent.run(sent).map_err(failed)?;
            let status = answer.status();
            if status.is_redirection() {
                let to = answer
                    .headers()
                    .get(LOCATION)
                    .and_then(|to| to.to_str().ok());
                let to =
                    to.ok_or_else(|| Error::Unexpected("it’s moved, and not said where".into()))?;
                *request.uri_mut() = joined(&at, to)?;
                continue;
            }
            let body = answer
                .body_mut()
                .with_config()
                .limit(LARGEST)
                .read_to_vec()
                .map_err(failed)?;
            match status.as_u16() {
                401 => return Err(Error::SignedOut),
                200..300 => {}
                status => return Err(Error::Refused(status)),
            }
            let (parts, ()) = answer.map(|_| ()).into_parts();
            let read = what.parse_response(&parts, &body).map_err(Into::into)?;
            return Ok((read, at));
        }
        Err(Error::Unexpected("it keeps moving".into()))
    }

    /// The address `property` gives of something, asked for at `address`.
    fn address(&self, address: &Uri, property: &PropertyName) -> Result<Uri, Error> {
        let ask = Propfind::new(address.path()).with_properties(&[property]);
        let (answer, at) = self.ask(address, &ask)?;
        let tree = answer.xml_tree().map_err(Error::from)?;
        let found = named(tree.root(), property)
            .and_then(|found| named(found, &names::HREF))
            .and_then(|href| href.text())
            .ok_or_else(|| Error::Unexpected(format!("it has no {}", property.name())))?;
        joined(&at, found.trim())
    }

    /// Where the account's calendars are.
    pub(crate) fn home(&self) -> Result<Uri, Error> {
        if let Some(home) = &*self.home.borrow() {
            return Ok(home.clone());
        }
        let start = joined(&self.server, "/")?;
        let user = self.address(&start, &names::CURRENT_USER_PRINCIPAL)?;
        let home = self.address(&user, &names::CALENDAR_HOME_SET)?;
        self.mine.borrow_mut().extend(self.addresses(&user)?);
        *self.home.borrow_mut() = Some(home.clone());
        Ok(home)
    }

    /// Every address the account's called by (RFC 6638), if that's said.
    fn addresses(&self, user: &Uri) -> Result<Vec<String>, Error> {
        let property = &names::CALENDAR_USER_ADDRESS_SET;
        let ask = Propfind::new(user.path()).with_properties(&[property]);
        let answer = match self.ask(user, &ask) {
            Ok((answer, _)) => answer,
            // Then it's only the one it's signed in to with.
            Err(Error::Refused(400..500)) => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let tree = answer.xml_tree().map_err(Error::from)?;
        let set = named(tree.root(), property).into_iter();
        let all = set.flat_map(|set| set.descendants());
        let all = all.filter(|node| is(*node, &names::HREF));
        Ok(all.filter_map(|href| href.text()).map(address).collect())
    }

    /// The events in a file of this account's.
    pub(crate) fn read(
        &self,
        text: &str,
        id: &str,
        calendar: &CalendarId,
    ) -> Result<Vec<Event>, Unreadable> {
        read_for(&self.mine.borrow(), text, id, calendar)
    }

    pub(crate) fn mine(&self) -> Vec<String> {
        self.mine.borrow().clone()
    }

    /// Makes a calendar for events, in `colour` (`0xrrggbb`): its path.
    ///
    /// iCloud says it takes `MKCOL`, not that it makes a calendar as asked, so
    /// what's there afterwards is looked at.
    pub fn add_calendar(&self, name: &str, colour: u32) -> Result<String, Error> {
        let id = EventId::new();
        calendar_request(|retry| {
            let home = self.home()?;
            let path = format!("{}/{}/", home.path().trim_end_matches('/'), id.0);
            // A lost reply can mean the calendar already exists. Look for
            // the original path before asking to make it a second time.
            let existing = retry && self.calendars()?.iter().any(|one| one.path() == path);
            if !existing {
                let colour = format!("#{colour:06X}FF");
                let make = CreateCalendar::new(&path)
                    .with_display_name(name)
                    .with_colour(&colour)
                    .with_components(&[CalendarComponent::VEvent]);
                self.ask(&home, &make)?;
            }
            let there = self.calendars()?;
            let made = there.iter().find(|one| one.path() == path);
            let made = made.ok_or_else(|| Error::Unexpected("it made no calendar".into()))?;
            if made.name != name {
                let set = SetProperty::new(&path, &names::DISPLAY_NAME, Some(name));
                self.ask(&home, &set)?;
            }
            Ok(path)
        })
    }

    pub fn rename_calendar(&self, path: &str, name: &str) -> Result<(), Error> {
        let set = SetProperty::new(path, &names::DISPLAY_NAME, Some(name));
        calendar_request(|_| self.ask(&self.home()?, &set).map(|_| ()))
    }

    /// Deletes a calendar and all that's in it, for good. One that's gone
    /// already is no trouble.
    pub fn delete_calendar(&self, path: &str) -> Result<(), Error> {
        calendar_request(|_| self.delete_once(path))
    }

    fn delete_once(&self, path: &str) -> Result<(), Error> {
        let home = self.home()?;
        // Never more than one calendar, whatever the path has come to be.
        let inside = path.strip_prefix(home.path().trim_end_matches('/'));
        let one = inside.map(|rest| rest.trim_matches('/'));
        if one.is_none_or(|one| one.is_empty() || one.contains('/')) {
            return Err(Error::Unexpected(format!("{path} isn’t a calendar")));
        }
        match self.ask(&home, &Delete::new(path).force()) {
            Ok(_) | Err(Error::Refused(404 | 410)) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// The account's calendars that events can be in.
    pub fn calendars(&self) -> Result<Vec<Found>, Error> {
        let home = self.home()?;
        let properties = [
            &names::RESOURCETYPE,
            &names::DISPLAY_NAME,
            &names::CALENDAR_COLOUR,
            &names::SUPPORTED_CALENDAR_COMPONENT_SET,
            &TAG,
            &MAY,
        ];
        let ask = Propfind::new(home.path())
            .with_properties(&properties)
            .with_depth(Depth::One);
        let (answer, at) = self.ask(&home, &ask)?;
        let tree = answer.xml_tree().map_err(Error::from)?;
        let mut calendars = Vec::new();
        for one in tree
            .root()
            .descendants()
            .filter(|node| is(*node, &names::RESPONSE))
        {
            let kinds = named(one, &names::RESOURCETYPE);
            if kinds
                .and_then(|kinds| named(kinds, &names::CALENDAR))
                .is_none()
            {
                continue;
            }
            // Reminders are calendars too, of a kind with no events. One that
            // doesn't say may have anything.
            if let Some(kinds) = named(one, &names::SUPPORTED_CALENDAR_COMPONENT_SET)
                && kinds.has_children()
                && !kinds
                    .descendants()
                    .any(|kind| kind.attribute("name") == Some("VEVENT"))
            {
                continue;
            }
            // One that doesn't say will, when it's tried.
            let may = named(one, &MAY).filter(|may| may.has_children());
            let read_only = may.is_some_and(|may| {
                let write = ["all", "write", "write-content", "bind"];
                let mut each = may.descendants();
                !each.any(|one| write.contains(&one.tag_name().name()))
            });
            let text = |property| {
                let text = named(one, property)?.text()?.trim();
                (!text.is_empty()).then(|| text.to_owned())
            };
            let Some(href) = text(&names::HREF) else {
                continue;
            };
            calendars.push(Found {
                address: joined(&at, &href)?,
                name: text(&names::DISPLAY_NAME).unwrap_or_else(|| "Calendar".into()),
                colour: text(&names::CALENDAR_COLOUR).and_then(|colour| colour_of(&colour)),
                read_only,
                shared: kinds.is_some_and(|kinds| named(kinds, &SHARED).is_some()),
                tag: text(&TAG),
            });
        }
        Ok(calendars)
    }

    /// What's changed in a calendar since `progress`, which is brought up to
    /// date with it. Its events are given to `calendar`.
    ///
    /// Its tag says whether anything has, and each file's which. That's older
    /// than asking for the changes alone (RFC 6578), and always right: what
    /// was missed last time is seen this time.
    pub fn changes(
        &self,
        found: &Found,
        calendar: &CalendarId,
        progress: &mut Progress,
    ) -> Result<Vec<Change>, Error> {
        let again = progress.reading != READING;
        if found.tag.is_some() && found.tag == progress.tag && !again {
            return Ok(Vec::new());
        }
        let path = found.path();
        let list = ListCalendarResources::new(path).with_component(CalendarComponent::VEvent);
        let (listed, _) = self.ask(&found.address, &list)?;
        let listed: BTreeMap<String, Option<String>> = listed
            .resources
            .into_iter()
            .filter(|file| file.status.is_none_or(|status| status.is_success()))
            .map(|file| (file.href, file.etag))
            .collect();

        let mut now = progress.clone();
        let mut changes = Vec::new();
        now.files.retain(|path, file| {
            let there = listed.contains_key(path);
            if !there {
                changes.extend(file.events.drain(..).map(Change::Remove));
            }
            there
        });
        let changed: Vec<&String> = listed
            .iter()
            .filter(|(path, tag)| {
                let known = now.files.get(*path);
                again || tag.is_none() || known.is_none_or(|file| file.tag != **tag)
            })
            .map(|(path, _)| path)
            .collect();
        for some in changed.chunks(BATCH) {
            let ask = GetCalendarResources::new(path).with_hrefs(some);
            let (files, _) = self.ask(&found.address, &ask)?;
            for file in files.resources {
                // Gone since it was listed: next time it won't be.
                let Ok(content) = file.content else {
                    continue;
                };
                let id = format!(
                    "{}{}",
                    calendar.0,
                    file.href.rsplit('/').next().unwrap_or("")
                );
                let events = self
                    .read(&content.data, &id, calendar)
                    .unwrap_or_else(|why| {
                        // One bad event is no reason to go without the others.
                        log::warn!("An event was left out: {why}");
                        Vec::new()
                    });
                let ids: Vec<_> = events.iter().map(|event| event.id.clone()).collect();
                let new = File {
                    tag: Some(content.etag),
                    events: ids.clone(),
                };
                let old = now.files.insert(file.href, new).unwrap_or_default();
                let gone = old.events.into_iter().filter(|id| !ids.contains(id));
                changes.extend(gone.map(Change::Remove));
                changes.extend(events.into_iter().map(Change::Put));
            }
        }
        (now.tag, now.reading) = (found.tag.clone(), READING);
        *progress = now;
        Ok(changes)
    }
}

impl From<ParseResponseError> for Error {
    fn from(error: ParseResponseError) -> Self {
        // Refused in the answer itself, not as the whole of it.
        if let ParseResponseError::BadStatusCode(status) = error {
            return Error::Refused(status.as_u16());
        }
        Error::Unexpected(error.to_string())
    }
}

impl From<PutResourceParseError> for Error {
    fn from(error: PutResourceParseError) -> Self {
        Error::Unexpected(error.to_string())
    }
}

fn failed(error: ureq::Error) -> Error {
    match error {
        ureq::Error::Io(_)
        | ureq::Error::Timeout(_)
        | ureq::Error::HostNotFound
        | ureq::Error::ConnectionFailed => Error::Offline(error),
        error => Error::Unexpected(error.to_string()),
    }
}

/// `to`, a whole address or a path, from `at`.
fn joined(at: &Uri, to: &str) -> Result<Uri, Error> {
    let unexpected = |_| Error::Unexpected(format!("“{to}” isn’t an address"));
    let to: Uri = to.parse().map_err(unexpected)?;
    if to.scheme().is_some() {
        return Ok(to);
    }
    let mut parts = at.clone().into_parts();
    parts.path_and_query = to.into_parts().path_and_query;
    Uri::from_parts(parts).map_err(|error| Error::Unexpected(error.to_string()))
}

fn is(node: roxmltree::Node, name: &PropertyName) -> bool {
    node.is_element()
        && node.tag_name().name() == name.name()
        && node.tag_name().namespace() == Some(name.namespace())
}

fn named<'a, 'i>(
    node: roxmltree::Node<'a, 'i>,
    name: &PropertyName,
) -> Option<roxmltree::Node<'a, 'i>> {
    node.descendants().find(|node| is(*node, name))
}

/// `#rrggbb`, or as Apple writes it `#rrggbbaa`.
fn colour_of(text: &str) -> Option<u32> {
    let digits = text.strip_prefix('#')?;
    let digits = digits.get(..6)?;
    u32::from_str_radix(digits, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_retries_are_bounded_and_only_for_transient_errors() {
        let mut attempts = Vec::new();
        let result = calendar_request(|retry| {
            attempts.push(retry);
            if retry {
                Ok(1)
            } else {
                Err(Error::Refused(503))
            }
        });
        assert_eq!(result.unwrap(), 1);
        assert_eq!(attempts, [false, true]);
        for (status, expected) in [(403, 1), (404, 1), (504, 2)] {
            let mut calls = 0;
            let _: Result<(), _> = calendar_request(|_| {
                calls += 1;
                Err(Error::Refused(status))
            });
            assert_eq!(calls, expected);
        }
    }

    #[test]
    fn the_password_goes_only_to_icloud_and_never_in_the_open() {
        let password = Password::new("secret");
        let client = Client::icloud("someone", &password);
        let trusts = |address: &str| client.trusts(&address.parse().unwrap());
        assert!(trusts("https://caldav.icloud.com/"));
        assert!(trusts("https://p42-caldav.icloud.com:443/1/calendars/"));
        for not in [
            "http://caldav.icloud.com/",
            "https://icloud.com.example.org/",
            "https://noticloud.com/",
            "http://127.0.0.1/",
        ] {
            assert!(!trusts(not), "{not}");
        }
        assert!(!format!("{password:?} {:?}", client.authorization).contains("secret"));
        let test = Client::at("http://127.0.0.1:8080".parse().unwrap(), "a", &password);
        assert!(!test.trusts(&"https://caldav.icloud.com/".parse().unwrap()));
    }

    #[test]
    fn colours_are_read_with_or_without_how_solid_they_are() {
        assert_eq!(colour_of("#FF2968FF"), Some(0xff2968));
        assert_eq!(colour_of("#1badf8"), Some(0x1badf8));
        assert_eq!(colour_of("red"), None);
        assert_eq!(colour_of("#é1234"), None);
    }
}
