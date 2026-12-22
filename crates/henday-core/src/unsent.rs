//! Changes made here to what's kept online, until they're there. Each is an
//! event as it was there and as it's wanted, so that what's changed there
//! meanwhile can be kept beside it ([`merge`]).

use crate::{Book, Change, Details, Event, EventId, Exception};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unsent {
    pub id: EventId,
    /// Which change this is: another number once it's changed again.
    pub edit: u64,
    /// The event as it is there, as far as is known; none for a new one.
    pub base: Option<Event>,
    /// As it's to be; none if it's to go.
    pub now: Option<Event>,
    /// The event a new one was made out of, which may say more there than is
    /// known here.
    #[serde(default)]
    pub like: Option<EventId>,
    /// The event a new one was moved from, to go once this is there.
    #[serde(default)]
    pub from: Option<Event>,
}

/// How sending one went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sent {
    /// It's there, as this; or it's gone, as asked.
    Done(Option<Event>),
    /// What was changed had been deleted there, or what was deleted had been
    /// changed: that stands, as this.
    Lost(Option<Event>),
    /// It won't be taken. What's there is this.
    Refused(Option<Event>),
}

impl Book {
    fn online(&self, event: &Event) -> bool {
        let calendar = self.calendar(&event.calendar);
        calendar.is_some_and(|calendar| calendar.account.is_some())
    }

    fn take_unsent(&mut self, id: &EventId) -> Option<Unsent> {
        let at = self.unsent.iter().position(|one| one.id == *id)?;
        Some(self.unsent.remove(at))
    }

    /// Makes changes of the reader's own, to `of` if to any there was, and
    /// notes what's to be sent of them.
    pub(crate) fn edit(&mut self, changes: Vec<Change>, of: Option<&Event>) -> Vec<Change> {
        let of_online = of.filter(|of| self.online(of));
        // Gone from where it was, with a new one somewhere: it was moved.
        let mut left = of.filter(|of| {
            let gone = |change: &Change| matches!(change, Change::Remove(id) if *id == of.id);
            changes.iter().any(gone)
        });
        for change in &changes {
            match change {
                Change::Put(event) if self.online(event) => {
                    self.edits += 1;
                    let edit = self.edits;
                    if let Some(one) = self.unsent.iter_mut().find(|one| one.id == event.id) {
                        (one.edit, one.now) = (edit, Some(event.clone()));
                        continue;
                    }
                    let mut one = Unsent {
                        id: event.id.clone(),
                        edit,
                        base: self.event(&event.id).cloned(),
                        now: Some(event.clone()),
                        like: None,
                        from: None,
                    };
                    if one.base.is_none() {
                        one.like = of_online.map(|of| of.id.clone());
                        if let Some(left) = left.take() {
                            match self.take_unsent(&left.id) {
                                // It never got there itself.
                                Some(before) if before.base.is_none() => {
                                    (one.like, one.from) = (before.like, before.from);
                                }
                                Some(before) => one.from = before.base,
                                None => one.from = Some(left.clone()),
                            }
                        }
                    }
                    self.unsent.push(one);
                }
                Change::Put(_) => {}
                Change::Remove(id) => {
                    // One that was moved goes with where it went.
                    let moved = of.is_some_and(|of| of.id == *id) && left.is_none();
                    let Some(event) = self.event(id).cloned().filter(|_| !moved) else {
                        continue;
                    };
                    let there = match self.take_unsent(id) {
                        Some(before) if before.base.is_none() => before.from,
                        Some(before) => before.base,
                        None => Some(event),
                    };
                    let Some(there) = there.filter(|there| self.online(there)) else {
                        continue;
                    };
                    self.edits += 1;
                    self.unsent.push(Unsent {
                        id: there.id.clone(),
                        edit: self.edits,
                        base: Some(there),
                        now: None,
                        like: None,
                        from: None,
                    });
                }
            }
        }
        self.unsent.retain(|one| one.base != one.now);
        self.apply(changes)
    }

    /// Has an event be as it was `before` a change that left it as `after`,
    /// or took it away. What's come from online since then stays.
    pub fn undo(&mut self, before: &Event, after: Option<&Event>) -> Vec<Change> {
        let back = match (after, self.event(&before.id)) {
            (Some(after), Some(now)) => merge(after, before, now),
            (None, None) if self.calendar(&before.calendar).is_some() => before.clone(),
            // It's back already, or there's nowhere for it any more.
            _ => return Vec::new(),
        };
        self.edit(vec![Change::Put(back)], None)
    }

    /// Takes in what's changed online, beside what's yet to be sent. Gives
    /// what that changes here, and the titles of events whose changes are
    /// lost as they've been deleted there.
    pub fn synced(&mut self, changes: Vec<Change>) -> (Vec<Change>, Vec<String>) {
        let (mut here, mut lost) = (Vec::new(), Vec::new());
        for change in changes {
            let id = match &change {
                Change::Put(event) => &event.id,
                Change::Remove(id) => id,
            };
            let is_it = |event: &Event| event.id == *id;
            if let Some(one) = self
                .unsent
                .iter_mut()
                .find(|one| one.from.as_ref().is_some_and(is_it))
            {
                // On its way elsewhere.
                one.from = match change {
                    Change::Put(event) => Some(event),
                    Change::Remove(_) => None,
                };
                continue;
            }
            let Some(at) = self.unsent.iter().position(|one| one.id == *id) else {
                here.push(change);
                continue;
            };
            let one = &mut self.unsent[at];
            match (change, &mut one.now) {
                (Change::Put(theirs), Some(ours)) => {
                    let base = one.base.as_ref().unwrap_or(&theirs);
                    let merged = merge(base, ours, &theirs);
                    here.push(Change::Put(merged.clone()));
                    *ours = merged;
                    one.base = Some(theirs);
                    self.edits += 1;
                    one.edit = self.edits;
                }
                (Change::Put(theirs), None) if one.base.as_ref() == Some(&theirs) => {}
                (change, now) => {
                    let gone = matches!(change, Change::Remove(_));
                    lost.extend(now.take().filter(|_| gone).map(|now| now.details.title));
                    self.unsent.remove(at);
                    here.push(change);
                }
            }
        }
        self.unsent.retain(|one| one.base != one.now);
        (self.apply(here), lost)
    }

    /// Takes in how sending `edit` of an event went: what that changes here.
    pub fn sent(&mut self, id: &EventId, edit: u64, how: &Sent) -> Vec<Change> {
        let Some(at) = self.unsent.iter().position(|one| one.id == *id) else {
            return Vec::new();
        };
        let (Sent::Done(there) | Sent::Lost(there) | Sent::Refused(there)) = how;
        // Changed again while it was on its way: that's still to be sent.
        if let Sent::Done(there) = how
            && self.unsent[at].edit != edit
        {
            let one = &mut self.unsent[at];
            (one.base, one.like, one.from) = (there.clone(), None, None);
            self.edits += 1;
            one.edit = self.edits;
            self.unsent.retain(|one| one.base != one.now);
            return Vec::new();
        }
        let one = self.unsent.remove(at);
        let mut changes = vec![match there {
            Some(event) => Change::Put(event.clone()),
            None => Change::Remove(id.clone()),
        }];
        if let (Sent::Refused(_), Some(from)) = (how, one.from) {
            changes.push(Change::Put(from));
        }
        self.apply(changes)
    }
}

/// `theirs`, with what `ours` changed of `base`. Where both changed the same,
/// it's ours: the reader has just said so.
pub fn merge(base: &Event, ours: &Event, theirs: &Event) -> Event {
    fn pick<T: PartialEq + Clone>(base: &T, ours: &T, theirs: &T) -> T {
        if ours == base { theirs } else { ours }.clone()
    }
    macro_rules! details {
        ($($field:ident),*) => {
            Details { $($field: pick(
                &base.details.$field,
                &ours.details.$field,
                &theirs.details.$field,
            )),* }
        };
    }
    // Another start or rule, and the times of the others are ours too.
    let moved =
        base.details.when.start() != ours.details.when.start() || base.repeat != ours.repeat;
    let exceptions = if moved {
        ours.exceptions.clone()
    } else {
        let find = |event: &Event, one: &Exception| {
            let mut all = event.exceptions.iter();
            all.find(|other| other.at == one.at).cloned()
        };
        let mut all: Vec<_> = theirs
            .exceptions
            .iter()
            .filter(|one| find(base, one) == find(ours, one))
            .cloned()
            .collect();
        let changed = ours.exceptions.iter();
        all.extend(
            changed
                .filter(|one| find(base, one).as_ref() != Some(one))
                .cloned(),
        );
        all.sort_by_key(|one: &Exception| one.at);
        all
    };
    let mut merged = Event {
        details: details!(title, when, place, notes, alert, tentative),
        repeat: pick(&base.repeat, &ours.repeat, &theirs.repeat),
        exceptions,
        ..theirs.clone()
    };
    // Who's asked is theirs to say, and the reader's answer the reader's.
    if let Some(answer) = ours
        .my_answer()
        .filter(|_| ours.my_answer() != base.my_answer())
    {
        merged.set_my_answer(answer);
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AccountId, CalendarId, EditError, Listed, Occurrence, Repeat, Scope, Store, When};
    use crate::{Answer, Guest};
    use jiff::civil::Date;
    use jiff::tz::TimeZone;

    const HERE: TimeZone = TimeZone::UTC;

    fn day(day: i8) -> Date {
        Date::constant(2026, 12, day)
    }

    fn details(title: &str, on: i8) -> Details {
        Details {
            title: title.into(),
            when: When::Timed {
                start: day(on).at(9, 0, 0, 0),
                end: day(on).at(10, 0, 0, 0),
                zone: Some("Europe/London".into()),
            },
            place: String::new(),
            notes: String::new(),
            alert: None,
            tentative: false,
        }
    }

    fn online(name: &str) -> CalendarId {
        CalendarId(format!("icloud/{name}/"))
    }

    /// A book with a calendar here, two online, and Swim in one of those.
    fn book() -> (Book, CalendarId, Event) {
        let mut book = Book::default();
        let home = book.add_calendar("Home", crate::Colour::Accent(0));
        let listed = |name: &str| Listed {
            id: online(name),
            name: name.into(),
            colour: None,
            read_only: false,
            shared: false,
        };
        book.set_calendars(&AccountId("icloud".into()), &[listed("a"), listed("b")]);
        let swim = Event {
            id: EventId("icloud/a/swim.ics".into()),
            calendar: online("a"),
            details: details("Swim", 1),
            repeat: None,
            exceptions: Vec::new(),
            locked: false,
            guests: Vec::new(),
        };
        assert!(book.synced(vec![Change::Put(swim.clone())]).1.is_empty());
        (book, home, swim)
    }

    fn on(book: &Book, date: i8) -> Occurrence {
        book.between(day(date), day(date), &HERE, |_| true)
            .remove(0)
    }

    /// Swim as something else, in `calendar`.
    fn change(book: &mut Book, details: Details, calendar: &CalendarId) -> EventId {
        let one = on(book, 1);
        let repeat = book.event(&one.event).unwrap().repeat.clone();
        book.change(&one, Scope::Later, calendar, details, repeat, &HERE)
            .unwrap()
            .0
    }

    #[test]
    fn only_whats_online_is_sent_and_only_what_it_comes_to() {
        let (mut book, home, swim) = book();
        book.add(&home, details("Here", 2), None).unwrap();
        assert!(book.unsent.is_empty());
        let (id, _) = book.add(&online("a"), details("There", 2), None).unwrap();
        assert!(id.0.starts_with("icloud/a/") && id.0.ends_with(".ics"));
        assert_eq!((book.unsent.len(), &book.unsent[0].base), (1, &None));
        // Taken away before it ever got there.
        book.remove(&on(&book, 2), Scope::Later, &HERE).unwrap();
        book.remove(&on(&book, 2), Scope::Later, &HERE).unwrap();
        assert!(book.unsent.is_empty());
        // Changed twice, it's one change; changed back, none.
        change(&mut book, details("Run", 1), &online("a"));
        change(&mut book, details("Walk", 1), &online("a"));
        assert_eq!(book.unsent.len(), 1);
        assert_eq!(book.unsent[0].base.as_ref(), Some(&swim));
        change(&mut book, details("Swim", 1), &online("a"));
        assert!(book.unsent.is_empty());
        book.remove(&on(&book, 1), Scope::Later, &HERE).unwrap();
        assert_eq!((book.unsent.len(), &book.unsent[0].now), (1, &None));
    }

    #[test]
    fn moved_it_goes_from_where_it_was_once_its_there() {
        let (mut book, home, swim) = book();
        let b = change(&mut book, details("Run", 1), &online("b"));
        assert_eq!(book.events.len(), 1);
        assert_eq!(book.unsent.len(), 1);
        assert_eq!(book.unsent[0].from.as_ref(), Some(&swim));
        assert_eq!(book.unsent[0].like.as_ref(), Some(&swim.id));
        // Synced meanwhile, it isn't there twice.
        book.synced(vec![Change::Put(swim.clone())]);
        assert_eq!(book.events.len(), 1);
        let before = book.clone();
        // It won't be taken: it's back where it was.
        let edit = book.unsent[0].edit;
        book.sent(&b, edit, &Sent::Refused(None));
        assert_eq!(
            (&book.events[..], book.unsent.len()),
            (&[swim.clone()][..], 0)
        );
        // Moved on to here before it's sent, only the first is to go.
        book = before;
        change(&mut book, details("Run", 1), &home);
        assert_eq!(book.events.len(), 1);
        assert_eq!((book.unsent.len(), &book.unsent[0].id), (1, &swim.id));
        assert_eq!(book.unsent[0].now, None);
        // One of ours that isn't taken there comes back here.
        let before = book.events[0].clone();
        let id = change(&mut book, details("Run", 1), &online("a"));
        let edit = book.unsent[1].edit;
        book.sent(&id, edit, &Sent::Refused(None));
        assert_eq!(book.events, [before]);
    }

    #[test]
    fn whats_changed_there_and_here_is_kept_beside_each_other() {
        let (mut book, _, swim) = book();
        change(&mut book, details("Run", 1), &online("a"));
        let mut theirs = swim.clone();
        theirs.details.place = "The lake".into();
        theirs.details.title = "Dip".into();
        let (_, lost) = book.synced(vec![Change::Put(theirs.clone())]);
        assert!(lost.is_empty());
        let both = &book.events[0].details;
        assert_eq!(
            (both.title.as_str(), both.place.as_str()),
            ("Run", "The lake")
        );
        assert_eq!(book.unsent[0].base.as_ref(), Some(&theirs));
        // Deleted there, there's nothing left to change.
        let (_, lost) = book.synced(vec![Change::Remove(swim.id.clone())]);
        assert_eq!(lost, ["Run"]);
        assert!(book.events.is_empty() && book.unsent.is_empty());
    }

    #[test]
    fn deleted_here_and_changed_there_it_stays() {
        let (mut book, _, swim) = book();
        book.remove(&on(&book, 1), Scope::Later, &HERE).unwrap();
        book.synced(vec![Change::Put(swim.clone())]);
        assert!(book.events.is_empty());
        let mut theirs = swim;
        theirs.details.place = "The lake".into();
        book.synced(vec![Change::Put(theirs.clone())]);
        assert_eq!(book.events, [theirs]);
        assert!(book.unsent.is_empty());
    }

    #[test]
    fn changed_again_on_its_way_its_sent_again() {
        let (mut book, _, swim) = book();
        change(&mut book, details("Run", 1), &online("a"));
        let first = book.unsent[0].clone();
        change(&mut book, details("Swim", 1), &online("a"));
        // Changed back, but the first has gone already.
        book.unsent.push(first.clone());
        let mut again = first.clone();
        (again.edit, again.now) = (first.edit + 1, Some(swim.clone()));
        book.unsent = vec![again];
        assert!(
            book.sent(&swim.id, first.edit, &Sent::Done(first.now.clone()))
                .is_empty()
        );
        assert_eq!(book.events[0], swim);
        assert_eq!(book.unsent[0].base, first.now);
        let edit = book.unsent[0].edit;
        book.sent(&swim.id, edit, &Sent::Done(Some(swim.clone())));
        assert!(book.unsent.is_empty());
    }

    #[test]
    fn one_of_a_series_each_is_changed_by_both() {
        let (_, _, mut base) = book();
        base.repeat = Some(Repeat::new("FREQ=DAILY").unwrap());
        let out = |date| Exception {
            at: day(date).at(9, 0, 0, 0),
            instead: None,
        };
        base.exceptions = vec![out(2)];
        let (mut ours, mut theirs) = (base.clone(), base.clone());
        ours.exceptions = vec![out(3)];
        theirs.exceptions = vec![out(2), out(4)];
        let both = merge(&base, &ours, &theirs);
        assert_eq!(both.exceptions, [out(3), out(4)]);
        assert_eq!(both.repeat, base.repeat);
    }

    #[test]
    fn whats_unsent_is_kept_and_whats_locked_left_alone() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("calendar.db");
        let (mut book, _, _) = book();
        let (_, changes) = book.add(&online("a"), details("There", 2), None).unwrap();
        let mut store = Store::open(&path).unwrap();
        store.keep(&changes, &book.unsent).unwrap();
        assert_eq!(store.load().unwrap().unsent, book.unsent);
        book.events[0].locked = true;
        let refused = book.remove(&on(&book, 1), Scope::Later, &HERE);
        assert_eq!(refused, Err(EditError::Locked));
        // An account that's left takes them along.
        book.remove_account(&AccountId("icloud".into()));
        assert!(book.unsent.is_empty());
    }

    #[test]
    fn a_deletion_undone_leaves_nothing_to_send() {
        let (mut book, _, _) = book();
        let weekly = Some(Repeat::often(crate::Often::Weekly, None));
        let (id, _) = book.add(&online("a"), details("Choir", 1), weekly).unwrap();
        // As if it had been there all along.
        book.unsent.clear();
        let before = book.event(&id).unwrap().clone();
        let one = |book: &Book, on| -> Occurrence {
            let mut all = book.between(day(on), day(on), &HERE, |event| event.id == id);
            all.remove(0)
        };
        for (on, scope) in [(1, Scope::Later), (8, Scope::This), (8, Scope::Later)] {
            let one = one(&book, on);
            book.remove(&one, scope, &HERE).unwrap();
            assert_eq!(book.unsent.len(), 1);
            let after = book.event(&id).cloned();
            assert_ne!(after.as_ref(), Some(&before));
            book.undo(&before, after.as_ref());
            assert_eq!(book.event(&id), Some(&before));
            assert!(book.unsent.is_empty());
        }
    }

    #[test]
    fn undoing_a_deletion_keeps_whats_come_from_online_since() {
        let (mut book, home, _) = book();
        let weekly = Some(Repeat::often(crate::Often::Weekly, None));
        let (id, _) = book.add(&online("a"), details("Choir", 1), weekly).unwrap();
        book.unsent.clear();
        let before = book.event(&id).unwrap().clone();
        let one = book
            .between(day(8), day(8), &HERE, |event| event.id == id)
            .remove(0);
        book.remove(&one, Scope::This, &HERE).unwrap();
        let after = book.event(&id).cloned();
        let mut theirs = before.clone();
        theirs.details.place = "Hall".into();
        book.synced(vec![Change::Put(theirs.clone())]);
        book.undo(&before, after.as_ref());
        assert_eq!(book.event(&id), Some(&theirs));
        assert!(book.unsent.is_empty());
        // With its calendar gone there's nowhere to put one back.
        let (id, _) = book.add(&home, details("Lunch", 2), None).unwrap();
        let lunch = book.event(&id).unwrap().clone();
        book.remove_calendar(&home).unwrap();
        assert!(book.undo(&lunch, None).is_empty());
    }

    #[test]
    fn an_answer_is_kept_beside_what_the_others_say_and_can_be_taken_back() {
        let (mut book, _, _) = book();
        let (id, _) = book.add(&online("a"), details("Party", 1), None).unwrap();
        let guest = |name: &str, me, organiser| Guest {
            name: name.into(),
            address: name.into(),
            answer: Answer::None,
            me,
            organiser,
        };
        let mut party = book.event(&id).unwrap().clone();
        assert!(book.answer(&id, Answer::Going).is_err());
        (party.locked, party.guests) = (
            true,
            vec![guest("Sam", false, true), guest("Me", true, false)],
        );
        book.unsent.clear();
        book.apply(vec![Change::Put(party.clone())]);

        book.answer(&id, Answer::Going).unwrap();
        assert_eq!(book.unsent.len(), 1);
        // Meanwhile it's moved, and somebody else is asked.
        let mut theirs = party.clone();
        theirs.details.place = "Upstairs".into();
        theirs.guests.push(guest("Alex", false, false));
        book.synced(vec![Change::Put(theirs)]);
        let now = book.event(&id).unwrap().clone();
        assert_eq!(now.my_answer(), Some(Answer::Going));
        assert_eq!((now.guests.len(), &*now.details.place), (3, "Upstairs"));

        // Undone, there's nothing left to send, and the rest stays.
        book.undo(
            &party,
            Some(&{
                let mut after = party.clone();
                after.set_my_answer(Answer::Going);
                after
            }),
        );
        assert!(book.unsent.is_empty());
        let back = book.event(&id).unwrap();
        assert_eq!(
            (back.my_answer(), back.guests.len()),
            (Some(Answer::None), 3)
        );
    }

    #[test]
    fn a_file_added_twice_is_there_once_and_can_be_taken_back() {
        let (mut book, home, _) = book();
        let file = vec![
            Event {
                locked: true,
                ..Event {
                    id: EventId("x".into()),
                    calendar: home.clone(),
                    details: details("Flight", 1),
                    repeat: None,
                    exceptions: Vec::new(),
                    locked: false,
                    guests: Vec::new(),
                }
            };
            2
        ];
        let before = book.events.len();
        let (added, _) = book.add_all(&online("a"), file.clone()).unwrap();
        assert_eq!((added.len(), book.unsent.len()), (1, 1));
        assert!(!book.event(&added[0]).unwrap().locked);
        assert!(book.add_all(&online("a"), file).unwrap().0.is_empty());
        book.take_back(&added);
        assert_eq!((book.events.len(), book.unsent.len()), (before, 0));
    }
}
