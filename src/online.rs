//! Calendars online, fetched and changed on a thread of its own, so the window
//! never waits for the network. It's asked ([`Ask`]), and tells ([`Heard`]) what it
//! finds; the window puts that in the book and has it kept.

use crate::secrets::{Secrets, Trouble};
use henday_core::{
    Account, AccountId, CalendarId, Change, EventId, Listed, Progress as Kept, Sent, Unsent,
};
use henday_icloud::{Client, Error, Found, Password, Progress};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

/// How often it's looked at for changes: iCloud doesn't tell of them.
const EVERY: Duration = Duration::from_secs(5 * 60);
/// How soon it's tried again when it couldn't be, and then twice that, up to
/// as often as ever.
const AGAIN: Duration = Duration::from_secs(20);

pub enum Ask {
    /// What there was last time.
    Start {
        accounts: Vec<Account>,
        progress: Vec<Kept>,
        unsent: Vec<Unsent>,
    },
    /// Signs in to `account`, or to a new one.
    SignIn {
        account: Option<Account>,
        user: String,
        password: Password,
    },
    SignOut(AccountId),
    /// All that's to be sent now, in place of what was.
    Send(Vec<Unsent>),
    /// Syncs without waiting for its time.
    Sync,
    /// Changes an account's calendars themselves, at once or not at all: that
    /// isn't kept to be tried again.
    Calendar(AccountId, Wish),
}

/// Something asked of an account's calendars.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
    /// One in a colour (`0xrrggbb`).
    Add { name: String, colour: u32 },
    /// From what it `was` to what it's `now` called.
    Rename {
        id: CalendarId,
        was: String,
        now: String,
    },
    /// It and all that's in it.
    Delete { id: CalendarId, name: String },
}

pub enum Heard {
    SignedIn(Account),
    /// Signing in didn't work.
    Refused(Problem),
    /// How an account's doing.
    State(AccountId, State),
    /// The calendars an account has now.
    Calendars(AccountId, Vec<Listed>),
    /// How sending a change to an event went, by the change's number.
    Sent(EventId, u64, Sent),
    /// How changing the calendars went; for a new one, what it's called.
    Granted(AccountId, Wish, Result<Option<CalendarId>, Problem>),
    /// What changed in a calendar, and how far that brings it.
    Changes(Vec<Change>, Kept),
}

#[derive(Debug)]
pub enum State {
    Syncing,
    Synced,
    Failed(Problem),
}

#[derive(Debug, thiserror::Error)]
pub enum Problem {
    #[error(transparent)]
    ICloud(#[from] Error),
    #[error(transparent)]
    Secrets(#[from] Trouble),
    #[error(
        "The password for iCloud isn’t in the {} any more",
        crate::secrets::NAME
    )]
    NoPassword,
    #[error("iCloud isn’t connected any more")]
    NotConnected,
}

impl Problem {
    /// Whether only signing in again helps.
    pub fn signed_out(&self) -> bool {
        matches!(
            self,
            Problem::ICloud(Error::SignedOut) | Problem::NoPassword
        )
    }

    /// Whether trying again might. Not with a keyring that's locked: it would
    /// ask to be opened each time.
    fn passes(&self) -> bool {
        matches!(self, Problem::ICloud(error) if !matches!(error, Error::SignedOut))
    }
}

/// Starts it, asking `secrets` for passwords and `connect` for a way to an
/// account.
pub fn start(
    secrets: impl Secrets,
    connect: impl Fn(&str, &Password) -> Client + Send + 'static,
    heard: async_channel::Sender<Heard>,
) -> std::io::Result<Sender<Ask>> {
    let (asks, waiting) = channel();
    let online = Online {
        secrets,
        connect,
        heard,
        accounts: Vec::new(),
        progress: HashMap::new(),
        unsent: Vec::new(),
    };
    std::thread::Builder::new()
        .name("online".into())
        .spawn(move || online.run(&waiting))?;
    Ok(asks)
}

/// An account, and when it's next looked at.
struct Signed {
    account: Account,
    client: Option<Client>,
    /// None is not until it's asked for.
    next: Option<Instant>,
    /// How long until it's tried again, while it can't be reached.
    again: Duration,
}

impl Signed {
    fn new(account: Account, client: Option<Client>) -> Self {
        Signed {
            account,
            client,
            next: Some(Instant::now()),
            again: AGAIN,
        }
    }
}

impl Signed {
    /// Whether an event's in one of its calendars: the account's own part of
    /// the id tells.
    fn has(&self, event: &EventId) -> bool {
        event.0.starts_with(&self.account.id.0)
    }
}

struct Online<S, C> {
    secrets: S,
    connect: C,
    heard: async_channel::Sender<Heard>,
    accounts: Vec<Signed>,
    progress: HashMap<CalendarId, Progress>,
    unsent: Vec<Unsent>,
}

impl<S: Secrets, C: Fn(&str, &Password) -> Client> Online<S, C> {
    fn run(mut self, waiting: &Receiver<Ask>) {
        loop {
            let next = self.accounts.iter().filter_map(|signed| signed.next).min();
            let ask = match next {
                Some(next) => waiting.recv_timeout(next.saturating_duration_since(Instant::now())),
                None => waiting.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match ask {
                Ok(ask) => self.answer(ask),
                Err(RecvTimeoutError::Timeout) => self.sync(),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn tell(&self, heard: Heard) {
        // Nobody's left to hear it only as the app closes.
        let _ = self.heard.send_blocking(heard);
    }

    fn answer(&mut self, ask: Ask) {
        match ask {
            Ask::Start {
                accounts,
                progress,
                unsent,
            } => {
                self.unsent = unsent;
                // One that can't be read is started over.
                let read = |(id, data): Kept| Some((id, serde_json::from_str(&data).ok()?));
                self.progress = progress.into_iter().filter_map(read).collect();
                let accounts = accounts.into_iter();
                self.accounts = accounts.map(|one| Signed::new(one, None)).collect();
            }
            Ask::SignIn {
                account,
                user,
                password,
            } => match self.sign_in(account, user, &password) {
                Ok(signed) => {
                    self.tell(Heard::SignedIn(signed.account.clone()));
                    self.accounts
                        .retain(|other| other.account.id != signed.account.id);
                    self.accounts.push(signed);
                }
                Err(problem) => self.tell(Heard::Refused(problem)),
            },
            Ask::SignOut(account) => {
                self.accounts.retain(|other| other.account.id != account);
                self.unsent.retain(|one| !one.id.0.starts_with(&account.0));
                self.progress
                    .retain(|calendar, _| !calendar.0.starts_with(&account.0));
                if let Err(trouble) = self.secrets.forget(&account) {
                    log::warn!("A password is still in the keyring: {trouble}");
                }
            }
            Ask::Send(unsent) => {
                self.unsent = unsent;
                for signed in &mut self.accounts {
                    let mut unsent = self.unsent.iter();
                    // Not where it takes signing in again first.
                    if unsent.any(|one| signed.has(&one.id)) && signed.next.is_some() {
                        signed.next = Some(Instant::now());
                    }
                }
            }
            Ask::Calendar(account, wish) => self.grant(account, wish),
            Ask::Sync => {
                for signed in &mut self.accounts {
                    signed.next = Some(Instant::now());
                }
            }
        }
    }

    /// Does what's asked of an account's calendars, says how it went, and has
    /// the rest follow soon.
    fn grant(&mut self, account: AccountId, wish: Wish) {
        let place = self
            .accounts
            .iter()
            .position(|one| one.account.id == account);
        let how = match place {
            Some(place) => {
                let mut signed = self.accounts.remove(place);
                let how = self.do_wish(&mut signed, &wish);
                match &how {
                    Ok(_) => signed.next = Some(Instant::now()),
                    Err(problem) => {
                        log::warn!("Couldn’t change the calendars: {problem:?}");
                        signed.client = None;
                    }
                }
                self.accounts.insert(place, signed);
                how
            }
            None => Err(Problem::NotConnected),
        };
        self.tell(Heard::Granted(account, wish, how));
    }

    fn do_wish(&self, signed: &mut Signed, wish: &Wish) -> Result<Option<CalendarId>, Problem> {
        let account = signed.account.id.clone();
        let client = self.client_of(signed)?;
        let path = |id: &CalendarId| {
            let path = id.0.strip_prefix(&account.0).map(str::to_owned);
            path.ok_or(Problem::NotConnected)
        };
        let made = match wish {
            Wish::Add { name, colour } => {
                let path = client.add_calendar(name, *colour)?;
                Some(CalendarId(format!("{}{path}", account.0)))
            }
            Wish::Rename { id, now, .. } => {
                client.rename_calendar(&path(id)?, now)?;
                None
            }
            Wish::Delete { id, .. } => {
                client.delete_calendar(&path(id)?)?;
                None
            }
        };
        // It's done, whether or not this says so.
        if let Ok(there) = client.calendars() {
            self.tell(Heard::Calendars(account.clone(), listed(&account, &there)));
        }
        Ok(made)
    }

    /// The way to an account, made if there's none yet.
    fn client_of<'a>(&self, signed: &'a mut Signed) -> Result<&'a Client, Problem> {
        if signed.client.is_none() {
            let password = self.secrets.find(&signed.account.id)?;
            let password = password.ok_or(Problem::NoPassword)?;
            signed.client = Some((self.connect)(&signed.account.user, &password));
        }
        signed.client.as_ref().ok_or(Problem::NotConnected)
    }

    /// Tries the password before anything's kept.
    fn sign_in(
        &self,
        account: Option<Account>,
        user: String,
        password: &Password,
    ) -> Result<Signed, Problem> {
        let client = (self.connect)(&user, password);
        client.calendars()?;
        // Signed in again, it may be with another address.
        let account = match account {
            Some(account) => Account { user, ..account },
            None => Account {
                id: AccountId::new(),
                user,
            },
        };
        self.secrets.keep(&account.id, password)?;
        Ok(Signed::new(account, Some(client)))
    }

    /// Syncs those accounts whose time it is.
    fn sync(&mut self) {
        for mut signed in std::mem::take(&mut self.accounts) {
            if signed.next.is_some_and(|next| next <= Instant::now()) {
                let id = signed.account.id.clone();
                self.tell(Heard::State(id.clone(), State::Syncing));
                let state = match self.sync_one(&mut signed) {
                    Ok(()) => {
                        signed.again = AGAIN;
                        signed.next = Some(Instant::now() + EVERY);
                        State::Synced
                    }
                    Err(problem) => {
                        log::warn!("Couldn’t sync: {problem:?}");
                        // Asked for afresh: it may be another by then.
                        signed.client = None;
                        signed.next = problem.passes().then(|| Instant::now() + signed.again);
                        signed.again = (signed.again * 2).min(EVERY);
                        State::Failed(problem)
                    }
                };
                self.tell(Heard::State(id, state));
            }
            self.accounts.push(signed);
        }
    }

    /// Notes where a change was written, so that it's looked at again.
    fn wrote(&mut self, account: &AccountId, one: &Unsent) {
        for event in [&one.now, &one.base, &one.from].into_iter().flatten() {
            if let Some(path) = event.id.0.strip_prefix(&account.0)
                && let Some(progress) = self.progress.get_mut(&event.calendar)
            {
                progress.wrote(path, &event.id);
            }
        }
    }

    fn sync_one(&mut self, signed: &mut Signed) -> Result<(), Problem> {
        let account = signed.account.clone();
        let client = self.client_of(signed)?;
        let mut there = client.calendars()?;
        // The account's own part of the id tells which are whose.
        let id = |path: &str| CalendarId(format!("{}{path}", account.id.0));
        self.tell(Heard::Calendars(
            account.id.clone(),
            listed(&account.id, &there),
        ));
        self.progress.retain(|calendar, _| {
            !calendar.0.starts_with(&account.id.0)
                || there.iter().any(|one| id(one.path()) == *calendar)
        });
        // What's changed here first, so what comes back has it. One that can't
        // be sent just now holds up none of the rest.
        let (mut sent, mut wrote) = (Ok(()), false);
        let (ours, others) = std::mem::take(&mut self.unsent)
            .into_iter()
            .partition(|one| one.id.0.starts_with(&account.id.0));
        self.unsent = others;
        let mut ours = new_first(ours);
        while let Some(one) = ours.next() {
            match client.send(&account.id, &one) {
                Ok(how) => {
                    self.wrote(&account.id, &one);
                    wrote = true;
                    self.tell(Heard::Sent(one.id, one.edit, how));
                }
                Err(error) => {
                    log::warn!("A change couldn’t be sent: {error:?}");
                    self.unsent.push(one);
                    if matches!(error, Error::Offline(_) | Error::SignedOut) {
                        self.unsent.extend(ours);
                        return Err(error.into());
                    }
                    sent = sent.and(Err(Problem::from(error)));
                }
            }
        }
        if wrote {
            // They aren't as they were when they were asked for.
            there = client.calendars()?;
        }
        for one in &there {
            let calendar = id(one.path());
            let mut progress = self.progress.get(&calendar).cloned().unwrap_or_default();
            let before = progress.clone();
            // One that can't be read doesn't keep the rest from being.
            let changes = match client.changes(one, &calendar, &mut progress) {
                Ok(changes) => changes,
                Err(error) => {
                    let all = matches!(error, Error::Offline(_) | Error::SignedOut);
                    if sent.is_ok() {
                        sent = Err(error.into());
                    }
                    if all {
                        break;
                    }
                    continue;
                }
            };
            if progress == before {
                continue;
            }
            match serde_json::to_string(&progress) {
                Ok(data) => {
                    self.progress.insert(calendar.clone(), progress);
                    self.tell(Heard::Changes(changes, (calendar, data)));
                }
                Err(error) => log::error!("How far it got can’t be written: {error}"),
            }
        }
        sent
    }
}

/// The calendars `there`, called what they are here.
fn listed(account: &AccountId, there: &[Found]) -> Vec<Listed> {
    let listed = there.iter().map(|one| Listed {
        id: CalendarId(format!("{}{}", account.0, one.path())),
        name: one.name.clone(),
        colour: one.colour,
        read_only: one.read_only,
        shared: one.shared,
    });
    listed.collect()
}

/// New events before changes: the later part of a series is made like the
/// whole, so it's to be there before that's cut short.
fn new_first(unsent: Vec<Unsent>) -> impl Iterator<Item = Unsent> {
    let (new, old): (Vec<_>, Vec<_>) = unsent.into_iter().partition(|one| one.base.is_none());
    new.into_iter().chain(old)
}

#[cfg(test)]
#[path = "../crates/henday-icloud/tests/server/mod.rs"]
#[allow(dead_code)]
mod server;

#[cfg(test)]
mod tests {
    use super::server::{PASSWORD, Server, USER, december, said};
    use super::*;
    use henday_core::Book;
    use std::sync::{Arc, Mutex};

    /// Passwords kept nowhere.
    #[derive(Clone, Default)]
    struct Memory(Arc<Mutex<HashMap<AccountId, Password>>>);

    impl Secrets for Memory {
        fn keep(&self, account: &AccountId, password: &Password) -> Result<(), Trouble> {
            let mut all = self.0.lock().unwrap();
            all.insert(account.clone(), password.clone());
            Ok(())
        }

        fn find(&self, account: &AccountId) -> Result<Option<Password>, Trouble> {
            Ok(self.0.lock().unwrap().get(account).cloned())
        }

        fn forget(&self, account: &AccountId) -> Result<(), Trouble> {
            self.0.lock().unwrap().remove(account);
            Ok(())
        }
    }

    struct Tried {
        server: Server,
        secrets: Memory,
        asks: Sender<Ask>,
        heard: async_channel::Receiver<Heard>,
        book: Book,
        progress: HashMap<CalendarId, String>,
        granted: Vec<bool>,
    }

    impl Tried {
        fn new(server: Server, secrets: Memory) -> Tried {
            let (send, heard) = async_channel::unbounded();
            let address: String = server.address.clone();
            let connect = move |user: &str, password: &Password| {
                Client::at(address.parse().unwrap(), user, password)
            };
            Tried {
                asks: start(secrets.clone(), connect, send).unwrap(),
                server,
                secrets,
                heard,
                book: Book::default(),
                progress: HashMap::new(),
                granted: Vec::new(),
            }
        }

        fn sign_in(&self, password: &str) {
            let ask = Ask::SignIn {
                account: None,
                user: USER.into(),
                password: Password::new(password),
            };
            self.asks.send(ask).unwrap();
        }

        /// Does as the window does with what it hears, until a sync's over
        /// or a sign-in refused: what went wrong, if anything did.
        fn until_done(&mut self) -> Option<Problem> {
            loop {
                match self.heard.recv_blocking().unwrap() {
                    Heard::SignedIn(account) => self.book.accounts.push(account),
                    Heard::Refused(problem) => return Some(problem),
                    Heard::Calendars(account, there) => {
                        self.book.set_calendars(&account, &there);
                    }
                    Heard::Changes(changes, (calendar, data)) => {
                        self.book.synced(changes);
                        self.progress.insert(calendar, data);
                    }
                    Heard::Sent(id, edit, how) => {
                        self.book.sent(&id, edit, &how);
                    }
                    Heard::State(_, State::Syncing) => {}
                    Heard::Granted(_, _, how) => self.granted.push(how.is_ok()),
                    Heard::State(_, State::Synced) => return None,
                    Heard::State(_, State::Failed(problem)) => return Some(problem),
                }
            }
        }
    }

    #[test]
    fn signed_in_to_it_comes_and_the_next_time_only_whats_new() {
        let mut one = Tried::new(Server::start(0, december()), Memory::default());
        one.sign_in("not it");
        assert!(one.until_done().unwrap().signed_out());
        assert!(one.secrets.0.lock().unwrap().is_empty());
        one.sign_in(PASSWORD);
        assert!(one.until_done().is_none());
        assert_eq!((one.book.calendars.len(), one.book.events.len()), (2, 4));

        // Another day: it starts from what was kept.
        let mut next = Tried::new(one.server.clone(), one.secrets.clone());
        next.book = one.book.clone();
        let progress = one.progress.clone().into_iter().collect();
        let accounts = one.book.accounts.clone();
        next.server.state().asked.clear();
        let start = Ask::Start {
            accounts,
            progress,
            unsent: Vec::new(),
        };
        next.asks.send(start).unwrap();
        assert!(next.until_done().is_none());
        let asked = next.server.state().asked.clone();
        assert!(asked.iter().all(|(method, ..)| method == "PROPFIND"));
        assert_eq!(next.book, one.book);

        // Signed out, the password's gone too.
        let account = one.book.accounts[0].id.clone();
        next.asks.send(Ask::SignOut(account)).unwrap();
        next.sign_in("wait for it");
        next.until_done();
        assert!(next.secrets.0.lock().unwrap().is_empty());
    }

    #[test]
    fn a_password_taken_back_is_said_and_trouble_leaves_whats_here() {
        let mut one = Tried::new(Server::start(0, december()), Memory::default());
        one.sign_in(PASSWORD);
        assert!(one.until_done().is_none());
        let before = one.book.clone();
        let mut asked = |answer: &str| {
            one.server.state().instead = Some(("/", said(answer, "")));
            one.asks.send(Ask::Sync).unwrap();
            let problem = one.until_done().unwrap();
            assert_eq!(one.book, before);
            (problem.signed_out(), problem.passes())
        };
        assert_eq!(asked("503 Service Unavailable"), (false, true));
        assert_eq!(asked("401 Unauthorized"), (true, false));
        one.server.state().instead = None;
        one.asks.send(Ask::Sync).unwrap();
        assert!(one.until_done().is_none());
    }

    #[test]
    fn whats_changed_offline_is_sent_another_day_and_only_once() {
        let mut one = Tried::new(Server::start(0, december()), Memory::default());
        one.sign_in(PASSWORD);
        assert!(one.until_done().is_none());
        let train = one.book.events.iter();
        let train = train.clone().find(|one| one.id.0.ends_with("train.ics"));
        let mut new = train.unwrap().clone();
        new.details.title = "Taxi".into();
        one.book.add(&new.calendar, new.details, None).unwrap();
        one.server.state().instead = Some((".ics", said("503 Busy", "")));
        one.asks.send(Ask::Send(one.book.unsent.clone())).unwrap();
        assert!(one.until_done().unwrap().passes());
        assert_eq!(one.book.unsent.len(), 1);

        // Closed, and opened again.
        let mut next = Tried::new(one.server.clone(), one.secrets.clone());
        next.book = one.book.clone();
        next.server.state().instead = None;
        let start = Ask::Start {
            accounts: one.book.accounts.clone(),
            progress: one.progress.clone().into_iter().collect(),
            unsent: one.book.unsent.clone(),
        };
        next.asks.send(start).unwrap();
        assert!(next.until_done().is_none());
        assert!(next.book.unsent.is_empty());
        let there = |tried: &Tried| {
            let state = tried.server.state();
            state.calendars["family"]
                .files
                .keys()
                .cloned()
                .collect::<Vec<_>>()
        };
        assert_eq!((next.book.events.len(), there(&next).len()), (5, 4));

        // Taken away elsewhere right after, it goes here too.
        let taxi = there(&next)
            .into_iter()
            .find(|name| name.len() > 12)
            .unwrap();
        next.server
            .state()
            .calendars
            .get_mut("family")
            .unwrap()
            .files
            .remove(&taxi);
        next.asks.send(Ask::Sync).unwrap();
        assert!(next.until_done().is_none());
        assert_eq!(next.book.events.len(), 4);
    }

    #[test]
    fn calendars_are_changed_there_and_come_back_as_they_are() {
        let mut one = Tried::new(Server::start(0, december()), Memory::default());
        one.sign_in(PASSWORD);
        assert!(one.until_done().is_none());
        let account = one.book.accounts[0].id.clone();
        let wish = |one: &mut Tried, wish| {
            let ask = Ask::Calendar(account.clone(), wish);
            one.asks.send(ask).unwrap();
            one.until_done();
            let names = one.book.calendars.iter().map(|one| one.name.clone());
            let mut names: Vec<_> = names.collect();
            names.sort();
            (one.granted.pop(), names.join(", "))
        };
        let (name, colour) = ("Trips".to_owned(), 0x1badf8);
        let (granted, names) = wish(&mut one, Wish::Add { name, colour });
        assert_eq!(
            (granted, &*names),
            (Some(true), "Family, Running club, Trips")
        );
        let trips = one.book.calendars.iter().find(|one| one.name == "Trips");
        let id = trips.unwrap().id.clone();
        let rename = Wish::Rename {
            id: id.clone(),
            was: "Trips".into(),
            now: "Away".into(),
        };
        let (_, names) = wish(&mut one, rename);
        assert_eq!(names, "Away, Family, Running club");

        // Refused, all's as it was.
        one.server
            .state()
            .calendars
            .get_mut("club")
            .unwrap()
            .read_only = true;
        let club = one
            .book
            .calendars
            .iter()
            .find(|one| one.name == "Running club");
        let club = club.unwrap().id.clone();
        let name = String::new();
        let ask = Ask::Calendar(
            one.book.accounts[0].id.clone(),
            Wish::Delete {
                id: club,
                name: name.clone(),
            },
        );
        one.asks.send(ask).unwrap();
        loop {
            if let Heard::Granted(_, _, how) = one.heard.recv_blocking().unwrap() {
                assert!(matches!(how, Err(Problem::ICloud(Error::Refused(403)))));
                break;
            }
        }
        let (granted, names) = wish(&mut one, Wish::Delete { id, name });
        assert_eq!((granted, &*names), (Some(true), "Family, Running club"));
    }
}
