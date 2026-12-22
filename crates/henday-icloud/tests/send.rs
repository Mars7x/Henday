//! Sending changes to a server that answers as iCloud does, with others
//! changing things there too.

mod server;

use henday_core::{
    AccountId, Answer, Book, Change, Details, Event, EventId, Listed, Repeat, Scope, Sent, Unsent,
};
use henday_icloud::{Client, Error, Password, Progress};
use jiff::tz::TimeZone;
use server::{PASSWORD, Server, USER, december, said};

const HERE: TimeZone = TimeZone::UTC;

/// The account, as the app has it.
struct Tried {
    server: Server,
    client: Client,
    account: AccountId,
    book: Book,
}

impl Tried {
    fn new() -> Tried {
        Tried::with(december())
    }

    fn with(state: server::State) -> Tried {
        let server = Server::start(0, state);
        let password = Password::new(PASSWORD);
        let client = Client::at(server.address.parse().unwrap(), USER, &password);
        let mut tried = Tried {
            server,
            client,
            account: AccountId("me".into()),
            book: Book::default(),
        };
        let found = tried.client.calendars().unwrap();
        let id = |path: &str| henday_core::CalendarId(format!("me{path}"));
        let listed: Vec<_> = found
            .iter()
            .map(|one| Listed {
                id: id(one.path()),
                name: one.name.clone(),
                colour: one.colour,
                read_only: one.read_only,
                shared: one.shared,
            })
            .collect();
        tried.book.set_calendars(&tried.account, &listed);
        for one in &found {
            let mut progress = Progress::default();
            let changes = tried.client.changes(one, &id(one.path()), &mut progress);
            tried.book.synced(changes.unwrap());
        }
        tried
    }

    fn event(&self, title: &str) -> Event {
        let mut events = self.book.events.iter();
        events
            .find(|one| one.details.title == title)
            .unwrap()
            .clone()
    }

    /// Changes the details of an event, all of it, into `calendar`.
    fn change(&mut self, title: &str, calendar: &str, how: impl Fn(&mut Details)) -> EventId {
        let event = self.event(title);
        let day = event.details.when.start().date();
        let one = self
            .book
            .between(day, day, &HERE, |other| other.id == event.id)
            .remove(0);
        let mut details = one.details.clone();
        how(&mut details);
        let calendar = henday_core::CalendarId(format!("me/77/calendars/{calendar}/"));
        self.book
            .change(&one, Scope::Later, &calendar, details, event.repeat, &HERE)
            .unwrap()
            .0
    }

    fn unsent(&self) -> Unsent {
        assert_eq!(self.book.unsent.len(), 1);
        self.book.unsent[0].clone()
    }

    fn send(&mut self) -> Result<Sent, Error> {
        let one = self.unsent();
        let sent = self.client.send(&self.account, &one)?;
        self.book.sent(&one.id, one.edit, &sent);
        Ok(sent)
    }

    fn file(&self, calendar: &str, name: &str) -> Option<String> {
        self.server.state().calendars[calendar]
            .files
            .get(name)
            .cloned()
    }

    /// Everything there, and here, is the same.
    fn same(&self) {
        let mut fresh = Tried {
            server: self.server.clone(),
            client: Client::at(
                self.server.address.parse().unwrap(),
                USER,
                &Password::new(PASSWORD),
            ),
            account: self.account.clone(),
            book: Book::default(),
        };
        for one in fresh.client.calendars().unwrap() {
            let id = henday_core::CalendarId(format!("me{}", one.path()));
            let mut progress = Progress::default();
            let changes = fresh.client.changes(&one, &id, &mut progress).unwrap();
            fresh.book.apply(changes);
        }
        let sorted = |book: &Book| {
            let mut events = book.events.clone();
            events.sort_by(|a, b| a.id.0.cmp(&b.id.0));
            events
        };
        assert_eq!(sorted(&self.book), sorted(&fresh.book));
        assert!(self.book.unsent.is_empty());
    }
}

#[test]
fn a_change_is_only_to_what_was_changed() {
    let mut one = Tried::new();
    let before = one.file("family", "train.ics").unwrap();
    one.change("Train to York", "family", |it| {
        it.title = "Train, late".into()
    });
    assert!(matches!(one.send(), Ok(Sent::Done(Some(_)))));
    let after = one.file("family", "train.ics").unwrap();
    let kept = before
        .lines()
        .filter(|line| !line.starts_with("SUMMARY") && !line.starts_with("DTSTAMP"));
    for line in kept {
        assert!(after.contains(line), "{line} is gone from {after}");
    }
    assert!(after.contains("SUMMARY:Train\\, late\r\n"));
    one.same();
}

#[test]
fn somebody_quicker_is_kept_beside() {
    let mut one = Tried::new();
    one.change("Train to York", "family", |it| {
        it.notes = "Bring lunch".into()
    });
    one.server.state().meanwhile = Some(Box::new(|calendars| {
        let files = &mut calendars.get_mut("family").unwrap().files;
        let text = files.get_mut("train.ics").unwrap();
        *text = text.replace("Platform 4", "Platform 9");
    }));
    let Ok(Sent::Done(Some(event))) = one.send() else {
        panic!("it's sent");
    };
    assert_eq!(event.details.place, "Platform 9");
    assert_eq!(event.details.notes, "Bring lunch");
    one.same();
}

#[test]
fn a_new_one_and_one_deleted() {
    let mut one = Tried::new();
    let calendar = one.event("Train to York").calendar;
    let details = Details {
        title: "Dinner; with Sam".into(),
        place: String::new(),
        notes: "Two\nlines".into(),
        ..one.event("Train to York").details
    };
    one.book.add(&calendar, details, None).unwrap();
    // It gets there, but we aren't told, and so try again.
    one.server.state().silent = true;
    assert!(matches!(one.send(), Err(Error::Offline(_))));
    one.server.state().silent = false;
    assert!(matches!(one.send(), Ok(Sent::Done(Some(_)))));
    assert_eq!(one.server.state().calendars["family"].files.len(), 4);
    one.same();

    let day = one.event("At Gran's").details.when.start().date();
    let gran = one
        .book
        .between(day, day, &HERE, |event| event.details.title == "At Gran's")
        .remove(0);
    one.book.remove(&gran, Scope::Later, &HERE).unwrap();
    one.server.state().silent = true;
    assert!(one.send().is_err());
    one.server.state().silent = false;
    assert_eq!(one.send().unwrap(), Sent::Done(None));
    assert_eq!(one.file("family", "away.ics"), None);
    one.same();
}

#[test]
fn deleted_and_changed_the_change_stands() {
    let mut one = Tried::new();
    let train = one.event("Train to York");
    let day = train.details.when.start().date();
    let it = one
        .book
        .between(day, day, &HERE, |event| event.id == train.id)
        .remove(0);
    one.book.remove(&it, Scope::Later, &HERE).unwrap();
    {
        let mut state = one.server.state();
        let files = &mut state.calendars.get_mut("family").unwrap().files;
        let text = files.get_mut("train.ics").unwrap();
        *text = text.replace("Platform 4", "Platform 9");
    }
    assert!(matches!(one.send(), Ok(Sent::Lost(Some(_)))));
    assert_eq!(one.event("Train to York").details.place, "Platform 9");
    one.same();
    // And the other way about.
    one.change("Train to York", "family", |it| {
        it.place = "Platform 1".into()
    });
    let mut state = one.server.state();
    state
        .calendars
        .get_mut("family")
        .unwrap()
        .files
        .remove("train.ics");
    drop(state);
    assert_eq!(one.send().unwrap(), Sent::Lost(None));
    one.same();
}

#[test]
fn moved_to_another_calendar_it_takes_everything_along() {
    let mut one = Tried::new();
    {
        let mut state = one.server.state();
        let files = &mut state.calendars.get_mut("family").unwrap().files;
        let text = files.get_mut("train.ics").unwrap();
        *text = text.replace("LOCATION", "X-SEAT:21\nURL:https://example.com/\nLOCATION");
    }
    let id = one.change("Train to York", "club", |it| it.title = "Train".into());
    // It's there, but the old one can't be taken away just now.
    let whole = one.unsent();
    one.server.state().instead = Some(("train.ics", said("503 Busy", "")));
    assert!(matches!(one.send(), Err(Error::Refused(503))));
    one.server.state().instead = None;
    assert_eq!(one.unsent(), whole);
    assert!(matches!(one.send(), Ok(Sent::Done(Some(_)))));
    assert_eq!(one.file("family", "train.ics"), None);
    let text = one.file("club", id.0.rsplit('/').next().unwrap()).unwrap();
    assert!(text.contains("X-SEAT:21\r\n") && text.contains("URL:https://example.com/\r\n"));
    assert!(!text.contains("UID:1\r\n"));
    one.same();
}

#[test]
fn a_series_cut_in_two_is_two_there() {
    let mut one = Tried::new();
    let choir = one.event("Choir");
    let day = jiff::civil::date(2026, 12, 15);
    let it = one
        .book
        .between(day, day, &HERE, |event| event.id == choir.id)
        .remove(0);
    let mut details = it.details.clone();
    details.place = "The hall".into();
    one.book
        .change(
            &it,
            Scope::Later,
            &choir.calendar,
            details,
            choir.repeat,
            &HERE,
        )
        .unwrap();
    assert_eq!(one.book.unsent.len(), 2);
    for unsent in one.book.unsent.clone() {
        let sent = one.client.send(&one.account, &unsent).unwrap();
        assert!(matches!(sent, Sent::Done(Some(_))));
        one.book.sent(&unsent.id, unsent.edit, &sent);
    }
    assert_eq!(one.server.state().calendars["family"].files.len(), 4);
    one.same();
}

#[test]
fn what_it_wont_take_goes_back_to_how_it_was() {
    let mut one = Tried::new();
    let before = one.book.clone();
    one.change("Train to York", "family", |it| it.title = "No".into());
    one.server
        .state()
        .calendars
        .get_mut("family")
        .unwrap()
        .read_only = true;
    assert!(matches!(one.send(), Ok(Sent::Refused(Some(_)))));
    assert_eq!(one.book.events, before.events);
    // It says so of itself, too.
    let all = one.client.calendars().unwrap();
    let read_only: Vec<_> = all.iter().map(|one| one.read_only).collect();
    assert_eq!(read_only, [false, true]);
    // Busy is no answer: it's kept, to be sent later.
    one.server
        .state()
        .calendars
        .get_mut("family")
        .unwrap()
        .read_only = false;
    one.change("Train to York", "family", |it| it.title = "Yes".into());
    one.server.state().instead = Some((".ics", said("503 Busy", "")));
    assert!(matches!(one.send(), Err(Error::Refused(503))));
    assert_eq!(one.book.unsent.len(), 1);
    one.server.state().instead = None;
    assert!(one.send().is_ok());
    one.same();
}

#[test]
fn a_new_series_is_there_as_it_is_here() {
    let mut one = Tried::new();
    let train = one.event("Train to York");
    let rule = Repeat::new("FREQ=WEEKLY;UNTIL=20270401").unwrap();
    let (id, changes) = one
        .book
        .add(&train.calendar, train.details, Some(rule))
        .unwrap();
    assert!(matches!(&changes[..], [Change::Put(event)] if event.id == id));
    assert!(matches!(one.send(), Ok(Sent::Done(Some(_)))));
    let text = one
        .file("family", id.0.rsplit('/').next().unwrap())
        .unwrap();
    // The last second of the first of April, in summer time.
    assert!(text.contains("UNTIL=20270401T225959Z"), "{text}");
    assert!(text.contains("BEGIN:VTIMEZONE\r\nTZID:Europe/London\r\n"));
    one.same();
}

#[test]
fn an_answer_is_sent_and_nothing_else_of_the_file_changes() {
    let mut state = december();
    server::invited(&mut state);
    let mut tried = Tried::with(state);
    let dinner = tried.event("Dinner with Sam");
    assert!(dinner.locked);
    assert_eq!(dinner.my_answer(), Some(Answer::None));
    let names: Vec<_> = dinner.guests.iter().map(|one| &*one.name).collect();
    assert_eq!(names, ["Sam Carter", "Alex Reed", "Me"]);

    // Somebody else answers just before.
    tried.server.state().meanwhile = Some(Box::new(|calendars| {
        let files = &mut calendars.get_mut("family").unwrap().files;
        let file = files.get_mut("guests.ics").unwrap();
        *file = file.replace("PARTSTAT=TENTATIVE", "PARTSTAT=DECLINED");
    }));
    tried.book.answer(&dinner.id, Answer::Going).unwrap();
    assert!(matches!(tried.send(), Ok(Sent::Done(Some(_)))));
    assert!(tried.book.unsent.is_empty());
    let file = tried.server.state().calendars["family"].files["guests.ics"].clone();
    let file = file.replace("\r\n ", "").replace("\r\n", "\n");
    assert!(file.contains(&format!(
        "ATTENDEE;CN=Me;RSVP=TRUE;PARTSTAT=ACCEPTED:mailto:{USER}\n"
    )));
    assert!(file.contains("CN=Alex Reed;PARTSTAT=DECLINED"));
    assert!(file.contains("DTSTAMP:20261201T000000Z\n") && !file.contains("SEQUENCE"));
    let now = tried.event("Dinner with Sam");
    let answers: Vec<_> = now.guests.iter().map(|one| one.answer).collect();
    assert_eq!(answers, [Answer::Going, Answer::NotGoing, Answer::Going]);

    // Called off, there's nobody left to answer.
    tried.book.answer(&dinner.id, Answer::Maybe).unwrap();
    let mut state = tried.server.state();
    state
        .calendars
        .get_mut("family")
        .unwrap()
        .files
        .remove("guests.ics");
    drop(state);
    assert_eq!(tried.send().unwrap(), Sent::Lost(None));
}

#[test]
fn calendars_are_made_renamed_and_deleted() {
    let tried = Tried::new();
    let client = &tried.client;
    let named = |name: &str| {
        let found = client.calendars().unwrap().into_iter();
        found.filter(|one| one.name == name).collect::<Vec<_>>()
    };
    let path = client.add_calendar("Trips & <plans>", 0x1badf8).unwrap();
    let made = named("Trips & <plans>");
    assert_eq!((made[0].path(), made[0].colour), (&*path, Some(0x1badf8)));
    // One that isn't called as asked at first is renamed.
    tried.server.state().deaf = true;
    client.add_calendar("Garden", 0).unwrap();
    assert_eq!(named("Garden").len(), 1);

    client.rename_calendar(&path, "Holidays").unwrap();
    assert_eq!(named("Holidays")[0].path(), path);
    client.delete_calendar(&path).unwrap();
    assert!(named("Holidays").is_empty());
    // Gone already is as good.
    client.delete_calendar(&path).unwrap();
    // Never all of them, nor anything in one.
    for path in [
        "/77/calendars/",
        "/77/calendars/family/train.ics",
        "/77/",
        "/",
    ] {
        assert!(client.delete_calendar(path).is_err(), "{path}");
    }
    assert_eq!(client.calendars().unwrap().len(), 3);
}

#[test]
fn a_calendar_that_may_not_be_changed_says_so() {
    let mut state = december();
    let club = state.calendars.get_mut("club").unwrap();
    (club.read_only, club.shared) = (true, true);
    let tried = Tried::with(state);
    let shared = |one: &henday_core::Calendar| one.shared;
    assert_eq!(
        tried
            .book
            .calendars
            .iter()
            .filter(|one| shared(one))
            .count(),
        1
    );
    let path = "/77/calendars/club/";
    for refused in [
        tried.client.rename_calendar(path, "Mine"),
        tried.client.delete_calendar(path),
    ] {
        assert!(matches!(refused, Err(Error::Refused(403))));
    }
}
