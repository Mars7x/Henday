//! Every calendar and event there is, and changing them. A change says what
//! became of it ([`Change`]), for whatever keeps them.

use crate::Answer;
use crate::occurrences::occurrences;
use crate::{
    Account, AccountId, Calendar, CalendarId, Colour, Details, Event, EventId, Exception,
    Occurrence, Repeat, Unsent, When,
};
use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use std::collections::{HashMap, HashSet};

/// The desktop's accents, those least like the ones before them first.
const ACCENTS: [usize; 10] = [0, 5, 3, 7, 2, 4, 8, 6, 1, 9];

/// How much of a series is changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    This,
    /// This one and those after it. Those before stay as they were.
    Later,
}

/// What became of an event.
#[expect(clippy::large_enum_variant, reason = "nearly all are the large one")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Put(Event),
    Remove(EventId),
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    #[error("That event isn’t there any more")]
    Gone,
    #[error("That calendar can’t be changed")]
    ReadOnly,
    #[error("It has guests, or repeats in a way of its own: change it in iCloud")]
    Locked,
    #[error("It repeats on set days: choose how it repeats again to move them all")]
    DaysAreSet,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Book {
    pub accounts: Vec<Account>,
    pub calendars: Vec<Calendar>,
    pub events: Vec<Event>,
    /// What's been changed here of what's online, and isn't there yet.
    pub unsent: Vec<Unsent>,
    /// The last change's number.
    pub(crate) edits: u64,
}

/// A calendar as an account has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub id: CalendarId,
    pub name: String,
    /// As `0xrrggbb`.
    pub colour: Option<u32>,
    pub read_only: bool,
    /// Whether it's somebody else's, who shares it.
    pub shared: bool,
}

impl Book {
    pub fn calendar(&self, id: &CalendarId) -> Option<&Calendar> {
        self.calendars.iter().find(|calendar| calendar.id == *id)
    }

    pub fn event(&self, id: &EventId) -> Option<&Event> {
        self.events.iter().find(|event| event.id == *id)
    }

    /// Each time any of the events `of` says happens on a day from `from` to
    /// `to`, both included.
    pub fn between(
        &self,
        from: Date,
        to: Date,
        here: &TimeZone,
        of: impl Fn(&Event) -> bool,
    ) -> Vec<Occurrence> {
        let events = self.events.iter().filter(|event| of(event));
        events
            .flat_map(|event| occurrences(event, from, to, here))
            .collect()
    }

    pub fn add(
        &mut self,
        calendar: &CalendarId,
        details: Details,
        repeat: Option<Repeat>,
    ) -> Result<(EventId, Vec<Change>), EditError> {
        self.writable(calendar)?;
        let event = Event {
            id: self.new_id(calendar),
            calendar: calendar.clone(),
            details,
            repeat,
            exceptions: Vec::new(),
            locked: false,
            guests: Vec::new(),
        };
        let id = event.id.clone();
        Ok((id, self.edit(vec![Change::Put(event)], None)))
    }

    /// Adds events out of a file to `calendar`, but for those it has already:
    /// what they're called here, and what that changes.
    pub fn add_all(
        &mut self,
        calendar: &CalendarId,
        events: Vec<Event>,
    ) -> Result<(Vec<EventId>, Vec<Change>), EditError> {
        self.writable(calendar)?;
        fn says(event: &Event) -> (&Details, &Option<Repeat>, &Vec<Exception>) {
            (&event.details, &event.repeat, &event.exceptions)
        }
        let here = self.events.iter().filter(|one| one.calendar == *calendar);
        let mut here: HashMap<_, Vec<_>> = here.fold(HashMap::new(), |mut all, one| {
            let by: &mut Vec<_> = all.entry(one.details.when.start()).or_default();
            by.push(says(one));
            all
        });
        let mut new = Vec::new();
        for event in &events {
            let by = here.entry(event.details.when.start()).or_default();
            if !by.contains(&says(event)) {
                by.push(says(event));
                new.push(Event {
                    id: self.new_id(calendar),
                    calendar: calendar.clone(),
                    locked: false,
                    guests: Vec::new(),
                    ..event.clone()
                });
            }
        }
        let ids = new.iter().map(|event| event.id.clone()).collect();
        let changes = new.into_iter().map(Change::Put).collect();
        Ok((ids, self.edit(changes, None)))
    }

    /// Takes away events just added, as if they never were.
    pub fn take_back(&mut self, ids: &[EventId]) -> Vec<Change> {
        let there = ids.iter().filter(|id| self.event(id).is_some());
        let changes = there.cloned().map(Change::Remove).collect();
        self.edit(changes, None)
    }

    /// Answers whoever asked the reader to an event.
    pub fn answer(&mut self, id: &EventId, answer: Answer) -> Result<Vec<Change>, EditError> {
        let mut event = self.event(id).ok_or(EditError::Gone)?.clone();
        self.writable(&event.calendar)?;
        event.my_answer().ok_or(EditError::Locked)?;
        event.set_my_answer(answer);
        Ok(self.edit(vec![Change::Put(event)], None))
    }

    /// Changes `one` to `details` in `calendar`, repeating as `repeat` says:
    /// all of an event that doesn't repeat, or `scope` of a series. Gives the
    /// event it's part of afterwards.
    ///
    /// One alone can't repeat or be in a calendar of its own, so changing
    /// either changes the later ones with it.
    pub fn change(
        &mut self,
        one: &Occurrence,
        scope: Scope,
        calendar: &CalendarId,
        details: Details,
        repeat: Option<Repeat>,
        here: &TimeZone,
    ) -> Result<(EventId, Vec<Change>), EditError> {
        self.writable(calendar)?;
        let old = self.changeable(&one.event)?;
        let of = old.clone();
        // An event online is one of its calendar's: moved, it's another.
        let moved = *calendar != old.calendar
            && [calendar, &old.calendar]
                .iter()
                .any(|id| self.is_online(id));
        let id = match moved {
            true => self.new_id(calendar),
            false => old.id.clone(),
        };
        let whole_changes = |book: &mut Book, whole: Event| {
            let id = whole.id.clone();
            let mut changes = vec![Change::Put(whole)];
            changes.extend(moved.then(|| Change::Remove(of.id.clone())));
            (id, book.edit(changes, Some(&of)))
        };
        let whole = Event {
            calendar: calendar.clone(),
            details: details.clone(),
            repeat: repeat.clone(),
            exceptions: Vec::new(),
            id,
            locked: false,
            guests: Vec::new(),
        };
        let Some(rule) = &old.repeat else {
            return Ok(whole_changes(self, whole));
        };
        let same = repeat.as_ref() == Some(rule);
        if scope == Scope::This && same && *calendar == old.calendar {
            let mut event = old;
            set_exception(&mut event, one.at, Some(details));
            return Ok((event.id.clone(), self.edit(vec![Change::Put(event)], None)));
        }
        let (was, now) = (one.details.when.start(), details.when.start());
        if same && rule.sets_days() && was.date() != now.date() {
            return Err(EditError::DaysAreSet);
        }
        let gone = before(&old, one.at, here);
        let mut later = whole;
        if same {
            later.repeat = rule.after(gone);
            // The ones that were changed stay changed, by as much.
            let shift = was.date().until(now.date()).unwrap_or_default();
            let timed = matches!(details.when, When::Timed { .. });
            later.exceptions = old
                .exceptions
                .iter()
                .filter(|other| other.at > one.at)
                .map(|other| {
                    let date = other.at.date().saturating_add(shift);
                    let time = if timed { now.time() } else { other.at.time() };
                    let time = if rule.sets_days() && was.time() == now.time() {
                        other.at.time()
                    } else {
                        time
                    };
                    Exception {
                        at: date.to_datetime(time),
                        instead: other.instead.clone(),
                    }
                })
                .collect();
        }
        if gone == 0 {
            return Ok(whole_changes(self, later));
        }
        later.id = self.new_id(calendar);
        let id = later.id.clone();
        let earlier = cut(old.clone(), one.at);
        let changes = vec![Change::Put(earlier), Change::Put(later)];
        Ok((id, self.edit(changes, Some(&old))))
    }

    /// Takes `one` away: all of an event that doesn't repeat, or `scope` of a
    /// series.
    pub fn remove(
        &mut self,
        one: &Occurrence,
        scope: Scope,
        here: &TimeZone,
    ) -> Result<Vec<Change>, EditError> {
        let mut event = self.changeable(&one.event)?;
        let change = match (scope, &event.repeat) {
            (_, None) => Change::Remove(event.id),
            (Scope::This, _) => {
                set_exception(&mut event, one.at, None);
                Change::Put(event)
            }
            (Scope::Later, _) if before(&event, one.at, here) == 0 => Change::Remove(event.id),
            (Scope::Later, _) => Change::Put(cut(event, one.at)),
        };
        Ok(self.edit(vec![change], None))
    }

    fn is_online(&self, id: &CalendarId) -> bool {
        let calendar = self.calendar(id);
        calendar.is_some_and(|calendar| calendar.account.is_some())
    }

    /// An id for a new event in `calendar`: online, where it'll be there.
    fn new_id(&self, calendar: &CalendarId) -> EventId {
        match self.is_online(calendar) {
            true => EventId(format!("{}{}.ics", calendar.0, EventId::new().0)),
            false => EventId::new(),
        }
    }

    /// The event `id`, if it's one that can be changed.
    fn changeable(&self, id: &EventId) -> Result<Event, EditError> {
        let event = self.event(id).ok_or(EditError::Gone)?.clone();
        self.writable(&event.calendar)?;
        match event.locked {
            true => Err(EditError::Locked),
            false => Ok(event),
        }
    }

    fn writable(&self, id: &CalendarId) -> Result<(), EditError> {
        match self.calendar(id) {
            Some(calendar) if !calendar.read_only => Ok(()),
            _ => Err(EditError::ReadOnly),
        }
    }

    /// A new calendar of our own.
    pub fn add_calendar(&mut self, name: &str, colour: Colour) -> CalendarId {
        let id = CalendarId::new();
        self.calendars.push(Calendar {
            id: id.clone(),
            name: name.to_owned(),
            colour,
            shown: true,
            read_only: false,
            account: None,
            shared: false,
        });
        id
    }

    /// Takes one of our own away, with all that's in it.
    pub fn remove_calendar(&mut self, id: &CalendarId) -> Result<Vec<Change>, EditError> {
        self.writable(id)?;
        if self.is_online(id) {
            return Err(EditError::ReadOnly);
        }
        Ok(self.drop_calendars(|calendar| calendar.id == *id))
    }

    /// Has an account's calendars be those `there` are. The names are
    /// the account's to say. Their colour is only its to suggest: once here,
    /// that's the reader's.
    pub fn set_calendars(&mut self, account: &AccountId, there: &[Listed]) -> Vec<Change> {
        for one in there {
            if let Some(known) = self.calendars.iter_mut().find(|known| known.id == one.id) {
                known.name.clone_from(&one.name);
                (known.read_only, known.shared) = (one.read_only, one.shared);
                continue;
            }
            let unlike = self.unlike();
            self.calendars.push(Calendar {
                id: one.id.clone(),
                name: one.name.clone(),
                colour: one.colour.map_or(unlike, Colour::Custom),
                shown: true,
                read_only: one.read_only,
                account: Some(account.clone()),
                shared: one.shared,
            });
        }
        self.drop_calendars(|calendar| {
            calendar.account.as_ref() == Some(account)
                && !there.iter().any(|one| one.id == calendar.id)
        })
    }

    /// Takes an account away, with its calendars and all that's in them.
    pub fn remove_account(&mut self, account: &AccountId) -> Vec<Change> {
        self.accounts.retain(|other| other.id != *account);
        self.drop_calendars(|calendar| calendar.account.as_ref() == Some(account))
    }

    fn drop_calendars(&mut self, gone: impl Fn(&Calendar) -> bool) -> Vec<Change> {
        self.calendars.retain(|calendar| !gone(calendar));
        let kept: HashSet<_> = self.calendars.iter().map(|calendar| &calendar.id).collect();
        self.unsent.retain(|one| {
            let event = one.now.as_ref().or(one.base.as_ref());
            event.is_some_and(|event| kept.contains(&event.calendar))
        });
        let events = self.events.iter();
        let events = events.filter(|event| !kept.contains(&event.calendar));
        let changes = events
            .map(|event| Change::Remove(event.id.clone()))
            .collect();
        self.apply(changes)
    }

    /// The accent fewest calendars have.
    pub fn unlike(&self) -> Colour {
        let count = |colour: &Colour| {
            let same = |calendar: &&Calendar| calendar.colour == *colour;
            self.calendars.iter().filter(same).count()
        };
        let all = ACCENTS.map(Colour::Accent).into_iter();
        all.min_by_key(count).unwrap_or(Colour::Accent(0))
    }

    /// Takes in what's changed somewhere else, whoever's it is to change.
    pub fn apply(&mut self, changes: Vec<Change>) -> Vec<Change> {
        // By where they are, as a first sync has thousands.
        let mut places: HashMap<EventId, usize> = self
            .events
            .iter()
            .enumerate()
            .map(|(at, event)| (event.id.clone(), at))
            .collect();
        let mut gone = HashSet::new();
        for change in &changes {
            match change {
                Change::Put(event) => {
                    gone.remove(&event.id);
                    match places.get(&event.id) {
                        Some(&at) => self.events[at] = event.clone(),
                        None => {
                            places.insert(event.id.clone(), self.events.len());
                            self.events.push(event.clone());
                        }
                    }
                }
                Change::Remove(id) => {
                    gone.insert(id);
                }
            }
        }
        if !gone.is_empty() {
            self.events.retain(|event| !gone.contains(&event.id));
        }
        changes
    }
}

fn set_exception(event: &mut Event, at: DateTime, instead: Option<Details>) {
    event.exceptions.retain(|other| other.at != at);
    event.exceptions.push(Exception { at, instead });
    event.exceptions.sort_by_key(|one| one.at);
}

/// How many of a series its rule has before `at`, exceptions among them.
fn before(event: &Event, at: DateTime, here: &TimeZone) -> usize {
    let start = event.details.when.start();
    let zone = event.details.when.zone(here);
    let all = event
        .repeat
        .iter()
        .flat_map(|rule| rule.between(start, &zone, start, at));
    all.filter(|other| *other < at).count()
}

/// A series ending before `at`.
fn cut(mut event: Event, at: DateTime) -> Event {
    let all_day = matches!(event.details.when, When::AllDay { .. });
    event.repeat = event.repeat.map(|rule| rule.ending_before(at, all_day));
    event.exceptions.retain(|other| other.at < at);
    event
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Shown;

    const HERE: TimeZone = TimeZone::UTC;

    fn day(day: i8) -> Date {
        Date::constant(2026, 12, day)
    }

    fn details(title: &str, on: i8, hour: i8) -> Details {
        Details {
            title: title.into(),
            when: When::Timed {
                start: day(on).at(hour, 0, 0, 0),
                end: day(on).at(hour + 1, 0, 0, 0),
                zone: Some("Europe/London".into()),
            },
            place: String::new(),
            notes: String::new(),
            alert: None,
            tentative: false,
        }
    }

    fn book() -> (Book, CalendarId) {
        let calendar = |name: &str, read_only| Calendar {
            id: CalendarId(name.into()),
            name: name.into(),
            colour: Colour::Accent(0),
            shown: true,
            read_only,
            account: None,
            shared: false,
        };
        let book = Book {
            accounts: Vec::new(),
            calendars: vec![calendar("home", false), calendar("holidays", true)],
            ..Book::default()
        };
        (book, CalendarId("home".into()))
    }

    fn daily(rule: &str) -> (Book, CalendarId) {
        let (mut book, home) = book();
        book.add(
            &home,
            details("Walk", 1, 9),
            Some(Repeat::new(rule).unwrap()),
        )
        .unwrap();
        (book, home)
    }

    fn listed(book: &Book) -> Vec<String> {
        let mut all = book.between(day(1), day(31), &HERE, |_| true);
        all.sort_by_key(|one| match one.shown {
            Shown::Timed { start, .. } => start,
            Shown::AllDay { first, .. } => first.at(0, 0, 0, 0),
        });
        let line = |one: &Occurrence| {
            let start = one.details.when.start();
            format!("{} {}", start.strftime("%-d %H"), one.details.title)
        };
        all.iter().map(line).collect()
    }

    fn on(book: &Book, date: i8) -> Occurrence {
        book.between(day(date), day(date), &HERE, |_| true)
            .remove(0)
    }

    #[test]
    fn one_of_a_series_changes_alone() {
        let (mut book, home) = daily("FREQ=DAILY;COUNT=3");
        let (one, rule) = (on(&book, 2), book.events[0].repeat.clone());
        let late = details("Late walk", 2, 11);
        book.change(&one, Scope::This, &home, late, rule.clone(), &HERE)
            .unwrap();
        assert_eq!(listed(&book), ["1 09 Walk", "2 11 Late walk", "3 09 Walk"]);
        assert_eq!(book.events.len(), 1);
        // And again: it's the same one.
        let one = on(&book, 2);
        let later = details("Later walk", 2, 12);
        book.change(&one, Scope::This, &home, later, rule, &HERE)
            .unwrap();
        assert_eq!(listed(&book), ["1 09 Walk", "2 12 Later walk", "3 09 Walk"]);
        assert_eq!(book.events[0].exceptions.len(), 1);
    }

    #[test]
    fn the_later_ones_change_and_the_earlier_stay() {
        let (mut book, home) = daily("FREQ=DAILY;COUNT=5");
        let rule = book.events[0].repeat.clone();
        let four = on(&book, 4);
        book.remove(&four, Scope::This, &HERE).unwrap();
        let three = on(&book, 3);
        let run = details("Run", 3, 7);
        let (id, changes) = book
            .change(&three, Scope::Later, &home, run, rule, &HERE)
            .unwrap();
        // Five in all still, and the one taken away stays away.
        assert_eq!(
            listed(&book),
            ["1 09 Walk", "2 09 Walk", "3 07 Run", "5 07 Run"]
        );
        assert_eq!((changes.len(), book.events.len()), (2, 2));
        assert_ne!(id, three.event);
    }

    #[test]
    fn the_later_ones_from_the_first_are_the_event_itself() {
        let (mut book, home) = daily("FREQ=DAILY;COUNT=2");
        let (one, rule) = (on(&book, 1), book.events[0].repeat.clone());
        let run = details("Run", 2, 9);
        let (id, _) = book
            .change(&one, Scope::Later, &home, run, rule, &HERE)
            .unwrap();
        assert_eq!(listed(&book), ["2 09 Run", "3 09 Run"]);
        assert_eq!((id, book.events.len()), (one.event, 1));
    }

    #[test]
    fn a_new_rule_starts_from_the_one_its_given_to() {
        let (mut book, home) = daily("FREQ=DAILY;COUNT=5");
        let three = on(&book, 3);
        let same = three.details.clone();
        // It can't be this one's alone, whatever's asked.
        book.change(&three, Scope::This, &home, same, None, &HERE)
            .unwrap();
        assert_eq!(listed(&book), ["1 09 Walk", "2 09 Walk", "3 09 Walk"]);
        assert_eq!(book.events[1].repeat, None);
    }

    #[test]
    fn set_days_move_only_by_a_new_rule() {
        // 1 December 2026 is a Tuesday.
        let (mut book, home) = daily("FREQ=WEEKLY;BYDAY=TU;COUNT=3");
        let (one, rule) = (on(&book, 8), book.events[0].repeat.clone());
        let before = book.clone();
        let moved = details("Walk", 9, 9);
        let refused = book.change(&one, Scope::Later, &home, moved, rule.clone(), &HERE);
        assert_eq!(refused, Err(EditError::DaysAreSet));
        assert_eq!(book, before);
        let sooner = details("Walk", 8, 7);
        book.change(&one, Scope::Later, &home, sooner, rule, &HERE)
            .unwrap();
        assert_eq!(listed(&book), ["1 09 Walk", "8 07 Walk", "15 07 Walk"]);
    }

    #[test]
    fn taking_away_one_the_later_ones_or_all() {
        let (book, _) = daily("FREQ=DAILY;COUNT=4");
        let without = |date, scope| {
            let mut book = book.clone();
            book.remove(&on(&book, date), scope, &HERE).unwrap();
            (listed(&book).len(), book.events.len())
        };
        assert_eq!(without(2, Scope::This), (3, 1));
        assert_eq!(without(3, Scope::Later), (2, 1));
        assert_eq!(without(1, Scope::Later), (0, 0));
    }

    #[test]
    fn a_whole_day_series_is_cut_the_day_before() {
        let (mut book, home) = book();
        let mut away = details("Away", 1, 9);
        away.when = When::AllDay {
            first: day(1),
            last: day(1),
        };
        book.add(&home, away, Some(Repeat::new("FREQ=DAILY").unwrap()))
            .unwrap();
        let three = on(&book, 3);
        book.remove(&three, Scope::Later, &HERE).unwrap();
        assert_eq!(listed(&book), ["1 00 Away", "2 00 Away"]);
    }

    #[test]
    fn others_calendars_are_left_alone() {
        let (mut book, home) = book();
        let holidays = CalendarId("holidays".into());
        let refused = book.add(&holidays, details("Mine", 1, 9), None);
        assert_eq!(refused, Err(EditError::ReadOnly));
        book.add(&home, details("Mine", 1, 9), None).unwrap();
        let one = on(&book, 1);
        let same = one.details.clone();
        let refused = book.change(&one, Scope::This, &holidays, same.clone(), None, &HERE);
        assert_eq!(refused, Err(EditError::ReadOnly));
        book.remove(&one, Scope::This, &HERE).unwrap();
        let gone = book.change(&one, Scope::This, &home, same, None, &HERE);
        assert_eq!(gone, Err(EditError::Gone));
    }

    #[test]
    fn a_new_calendar_looks_unlike_the_others_and_goes_with_its_events() {
        let (mut book, home) = book();
        let id = book.add_calendar("Garden", book.unlike());
        let garden = book.calendar(&id).unwrap();
        assert_ne!(garden.colour, Colour::Accent(0));
        book.add(&id, details("Prune", 1, 9), None).unwrap();
        book.add(&home, details("Rest", 1, 12), None).unwrap();
        assert_eq!(book.remove_calendar(&id).unwrap().len(), 1);
        assert_eq!(listed(&book), ["1 12 Rest"]);
        assert_eq!(book.calendar(&id), None);
        let holidays = CalendarId("holidays".into());
        assert_eq!(book.remove_calendar(&holidays), Err(EditError::ReadOnly));
    }

    #[test]
    fn an_accounts_calendars_come_and_go_as_it_says() {
        let (mut book, _) = book();
        let own = book.clone();
        let account = AccountId("icloud".into());
        book.accounts.push(Account {
            id: account.clone(),
            user: "someone".into(),
        });
        let there = |id: &str, name: &str| Listed {
            id: CalendarId(id.into()),
            name: name.to_owned(),
            colour: Some(0xff),
            read_only: true,
            shared: false,
        };
        let both = [there("a", "Trips"), there("b", "Club")];
        assert!(book.set_calendars(&account, &both).is_empty());
        let event = |id: &str, calendar: &str| Event {
            id: EventId(id.into()),
            calendar: CalendarId(calendar.into()),
            details: details(id, 2, 9),
            repeat: None,
            exceptions: Vec::new(),
            locked: false,
            guests: Vec::new(),
        };
        book.apply(vec![
            Change::Put(event("fly", "a")),
            Change::Put(event("meet", "b")),
        ]);
        let trips = both[0].id.clone();
        let one = on(&book, 2);
        let refused = book.remove(&one, Scope::Later, &HERE);
        assert_eq!(refused, Err(EditError::ReadOnly));
        // A colour chosen here stays; a name changed there comes.
        let at = book.calendars.iter().position(|one| one.id == trips);
        book.calendars[at.unwrap()].colour = Colour::Accent(4);
        let gone = book.set_calendars(&account, &[there("a", "Travel")]);
        assert_eq!(gone, [Change::Remove(EventId("meet".into()))]);
        let travel = book.calendar(&trips).unwrap();
        assert_eq!(
            (travel.name.as_str(), travel.colour),
            ("Travel", Colour::Accent(4))
        );
        book.remove_account(&account);
        assert_eq!(book, own);
    }
}
