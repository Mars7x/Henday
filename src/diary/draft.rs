//! An event being added or changed: what's typed so far, and whether it
//! makes sense yet.

use crate::entries::{Entry, parse_time};
use crate::settings::Settings;
use henday_core::{Alert, CalendarId, Custom, EventId, Often, Repeat, Unit, When};
use jiff::ToSpan;
use serde::{Deserialize, Serialize};
use skaera::widgets::calendar::{Date, DateTime, Time, Weekday};
use skaera::widgets::{CalendarClock, TextInput};
use skaera::{App, Entity, SharedString, prelude::*};

/// What's chosen for how it repeats.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Repeats {
    #[default]
    Never,
    Plain(Often),
    /// Put together by hand.
    Custom(Custom),
    /// The rule it came with, which there's no choice for.
    Own(Repeat),
}

/// All that's said of an event, to tell if any of it has changed.
#[derive(Default, PartialEq)]
struct SoFar {
    words: [String; 5],
    days: (Date, Date, Option<Date>),
    all_day: bool,
    zone: Option<String>,
    repeats: Repeats,
    calendar: usize,
    alert: Option<Alert>,
}

/// What's typed so far, as it's kept for the next time Henday opens.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Unfinished {
    /// Which event it changes, and which of a series; none for a new one.
    pub event: Option<(EventId, DateTime)>,
    pub calendar: CalendarId,
    words: [String; 5],
    first: Date,
    last: Date,
    all_day: bool,
    zone: Option<String>,
    repeat: Option<Repeat>,
    until: Option<Date>,
    alert: Option<Alert>,
}

pub struct Draft {
    pub scroll: skaera::ScrollHandle,
    pub bar: skaera::widgets::ScrollBar,
    /// The event being changed; none for a new one.
    pub id: Option<usize>,
    pub title: Entity<TextInput>,
    pub place: Entity<TextInput>,
    pub notes: Entity<TextInput>,
    pub from: Entity<TextInput>,
    pub to: Entity<TextInput>,
    pub first: Date,
    pub last: Date,
    pub all_day: bool,
    /// The zone its times are in; none is wherever the reader is.
    pub zone: Option<String>,
    pub repeats: Repeats,
    /// The last day it may be on, unless its rule's its own.
    pub until: Option<Date>,
    /// The rule it came with, until another's chosen.
    pub came: Option<Repeat>,
    pub calendar: usize,
    pub alert: Option<Alert>,
    /// How its times are written, though they may be typed either way.
    clock: CalendarClock,
    /// Whether it's being given a place, and notes.
    placing: bool,
    noting: bool,
    /// As it was to begin with.
    before: SoFar,
}

fn field(
    text: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    label: &'static str,
    cx: &mut App,
) -> Entity<TextInput> {
    let (text, hint) = (text.into(), hint.into());
    cx.new(|cx| TextInput::new(text, hint, cx).label(label))
}

/// The fields it starts and ends in.
fn times([from, to]: [String; 2], clock: CalendarClock, cx: &mut App) -> [Entity<TextInput>; 2] {
    let hint = |hour| clock.words(Time::constant(hour, 0, 0, 0));
    [
        field(from, hint(9), "Start time", cx),
        field(to, hint(10), "End time", cx),
    ]
}

fn notes(text: impl Into<SharedString>, cx: &mut App) -> Entity<TextInput> {
    let text = text.into();
    cx.new(|cx| {
        TextInput::new(text, "Anything to remember", cx)
            .lines(3..=8)
            .label("Notes")
    })
}

impl Repeats {
    /// The choice that says what `repeat` does for one that starts on
    /// `first`, and the last day it may be on.
    fn of(repeat: Option<&Repeat>, first: Date) -> (Repeats, Option<Date>) {
        let Some(repeat) = repeat else {
            return (Repeats::Never, None);
        };
        if let Some((often, until)) = repeat.plain() {
            return (Repeats::Plain(often), until);
        }
        match repeat.as_custom(first) {
            Some((custom, until)) => (Repeats::Custom(custom), until),
            None => (Repeats::Own(repeat.clone()), None),
        }
    }
}

impl Draft {
    pub(super) fn labels(&self) -> (&'static str, &'static str) {
        match self.id {
            Some(_) => ("Edit event", "Save"),
            None => ("New event", "Add"),
        }
    }

    /// A new event at `start`, as long as they're set to be.
    pub fn new(
        start: DateTime,
        zone: Option<String>,
        calendar: usize,
        settings: &Settings,
        cx: &mut App,
    ) -> Self {
        let end = start.saturating_add(i64::from(settings.length).minutes());
        let clock = settings.clock();
        let written = [start, end].map(|at| clock.words(at.time()));
        let [from, to] = times(written, clock, cx);
        let draft = Draft {
            scroll: Default::default(),
            bar: Default::default(),
            id: None,
            title: field("", "New event", "Title", cx),
            place: field("", "Where it is", "Location", cx),
            notes: notes("", cx),
            from,
            to,
            first: start.date(),
            last: end.date(),
            all_day: false,
            zone,
            repeats: Repeats::Never,
            until: None,
            came: None,
            calendar,
            alert: settings.alert,
            clock,
            placing: false,
            noting: false,
            before: SoFar::default(),
        };
        Draft {
            before: draft.so_far(cx),
            ..draft
        }
    }

    /// `entry` as it is, by its own clock. `here` is the zone it would have
    /// were it to have times.
    pub fn of(entry: &Entry, here: Option<String>, clock: CalendarClock, cx: &mut App) -> Self {
        let details = &entry.one.details;
        let (start, end, zone) = match &details.when {
            When::Timed { start, end, zone } => (*start, *end, zone.clone()),
            // Office hours do to start from.
            When::AllDay { first, last } => (first.at(9, 0, 0, 0), last.at(10, 0, 0, 0), here),
        };
        let (repeats, until) = Repeats::of(entry.repeat.as_ref(), entry.one.at.date());
        let written = [start, end].map(|at| clock.words(at.time()));
        let [from, to] = times(written, clock, cx);
        let draft = Draft {
            scroll: Default::default(),
            bar: Default::default(),
            id: Some(entry.id),
            title: field(entry.title.clone(), "New event", "Title", cx),
            place: field(entry.place.clone(), "Where it is", "Location", cx),
            notes: notes(entry.notes.clone(), cx),
            from,
            to,
            first: start.date(),
            last: end.date(),
            all_day: matches!(details.when, When::AllDay { .. }),
            zone,
            repeats,
            until,
            came: entry.repeat.clone(),
            calendar: entry.calendar,
            alert: entry.alert,
            clock,
            placing: false,
            noting: false,
            before: SoFar::default(),
        };
        Draft {
            before: draft.so_far(cx),
            ..draft
        }
    }

    /// What was `left` when Henday closed, for `calendar`: a change to
    /// `entry`, or without one a new event.
    pub fn again(
        left: Unfinished,
        entry: Option<&Entry>,
        calendar: usize,
        clock: CalendarClock,
        cx: &mut App,
    ) -> Self {
        // Told from the event as it is now, to know if any of it's changed.
        let before = entry.map(|entry| Draft::of(entry, None, clock, cx).before);
        let (repeats, until) = Repeats::of(left.repeat.as_ref(), left.first);
        let [title, place, words, from, to] = left.words;
        let [from, to] = times([from, to], clock, cx);
        Draft {
            scroll: Default::default(),
            bar: Default::default(),
            id: entry.map(|entry| entry.id),
            title: field(title, "New event", "Title", cx),
            place: field(place, "Where it is", "Location", cx),
            notes: notes(words, cx),
            from,
            to,
            first: left.first,
            last: left.last,
            all_day: left.all_day,
            zone: left.zone,
            repeats,
            until: until.or(left.until),
            came: left.repeat,
            calendar,
            alert: left.alert,
            clock,
            placing: false,
            noting: false,
            before: before.unwrap_or_default(),
        }
    }

    /// All of it, to be kept: a change to `event`, for `calendar`.
    pub fn unfinished(
        &self,
        event: Option<(EventId, DateTime)>,
        calendar: CalendarId,
        cx: &App,
    ) -> Unfinished {
        Unfinished {
            event,
            calendar,
            words: self.so_far(cx).words,
            first: self.first,
            last: self.last,
            all_day: self.all_day,
            zone: self.zone.clone(),
            repeat: self.repeat(),
            until: self.until,
            alert: self.alert,
        }
    }

    /// Whether it has a place, or is being given one.
    pub fn has_place(&self, cx: &App) -> bool {
        self.placing || !self.place.read(cx).text().is_empty()
    }

    pub fn has_notes(&self, cx: &App) -> bool {
        self.noting || !self.notes.read(cx).text().is_empty()
    }

    /// Makes room for its notes, or else its place, and says which field
    /// that's in.
    pub fn open_words(&mut self, notes: bool) -> &Entity<TextInput> {
        match notes {
            true => {
                self.noting = true;
                &self.notes
            }
            false => {
                self.placing = true;
                &self.place
            }
        }
    }

    /// Whether it repeats in a way that can be given an end here.
    pub fn can_stop(&self) -> bool {
        matches!(self.repeats, Repeats::Plain(_) | Repeats::Custom(_))
    }

    fn so_far(&self, cx: &App) -> SoFar {
        let fields = [&self.title, &self.place, &self.notes, &self.from, &self.to];
        SoFar {
            words: fields.map(|field| field.read(cx).text().to_owned()),
            days: (self.first, self.last, self.until),
            all_day: self.all_day,
            zone: self.zone.clone(),
            repeats: self.repeats.clone(),
            calendar: self.calendar,
            alert: self.alert,
        }
    }

    /// Whether anything's been said that would be lost with it.
    pub fn is_changed(&self, cx: &App) -> bool {
        self.before != self.so_far(cx)
    }

    /// Moves the day it starts, and with it the day it ends.
    pub fn start_on(&mut self, date: Date) {
        let long = self.first.duration_until(self.last);
        if let Repeats::Custom(custom) = &mut self.repeats {
            custom.follow(self.first, date);
        }
        self.first = date;
        self.last = date.saturating_add(long);
    }

    /// The time it starts, or `end`s, if what's typed is one.
    pub fn time(&self, end: bool, cx: &App) -> Option<Time> {
        let field = if end { &self.to } else { &self.from };
        parse_time(field.read(cx).text())
    }

    /// Moves the time it starts, and with it the end, or the time it `end`s alone.
    pub fn set_time(&mut self, end: bool, time: Time, cx: &mut App) {
        let write = |field: &Entity<TextInput>, time, cx: &mut App| {
            let words = self.clock.words(time);
            field.update(cx, |field, cx| field.set_text(words, cx));
        };
        if end {
            return write(&self.to, time, cx);
        }
        let was = self
            .time(false, cx)
            .map(|from| self.first.to_datetime(from));
        let ends = self.time(true, cx).map(|to| self.last.to_datetime(to));
        write(&self.from, time, cx);
        if let (Some(was), Some(ends)) = (was, ends)
            && ends >= was
        {
            let long = was.duration_until(ends);
            let ends = self.first.to_datetime(time).saturating_add(long);
            write(&self.to, ends.time(), cx);
            self.last = ends.date();
        }
    }

    /// Has a repeat by the week be on `day`, or not. If that was the first
    /// one's day, it starts on the next there is.
    pub fn repeat_on(&mut self, day: Weekday, on: bool) {
        let Repeats::Custom(custom) = &mut self.repeats else {
            return;
        };
        custom.set_day(day, on);
        let first = custom.next_day(self.first);
        self.came = None;
        if first != self.first {
            self.start_on(first);
        }
    }

    /// What there is to begin with of a repeat that's put together by hand.
    pub fn custom(&self, week_starts: Weekday) -> Custom {
        if let Repeats::Custom(custom) = &self.repeats {
            return custom.clone();
        }
        let rule = self.repeat().and_then(|rule| rule.as_custom(self.first));
        let custom = rule.map(|(custom, _)| Custom {
            week_starts,
            ..custom
        });
        custom.unwrap_or_else(|| Custom::new(self.first, week_starts))
    }

    /// A last day to start choosing from: far enough on to have several.
    pub fn some_until(&self) -> Date {
        match self.repeats {
            Repeats::Plain(Often::Yearly)
            | Repeats::Custom(Custom {
                unit: Unit::Year, ..
            }) => self.first.saturating_add(5.years()),
            _ => self.first.saturating_add(3.months()),
        }
    }

    /// What it's called: "New event" until it has a title.
    pub fn name(&self, cx: &App) -> SharedString {
        match self.title.read(cx).text().trim() {
            "" => "New event".into(),
            title => title.to_owned().into(),
        }
    }

    pub fn repeat(&self) -> Option<Repeat> {
        match &self.repeats {
            Repeats::Never => None,
            Repeats::Plain(often) => Some(Repeat::often(*often, self.until)),
            Repeats::Custom(custom) => {
                // As it was written, if that still says the same.
                let came = self.came.as_ref().filter(|came| {
                    let says = came.as_custom(self.first);
                    says.is_some_and(|(says, until)| says == *custom && until == self.until)
                });
                let new = || Repeat::custom(custom, self.first, self.until);
                Some(came.cloned().unwrap_or_else(new))
            }
            Repeats::Own(repeat) => Some(repeat.clone()),
        }
    }

    /// When it is, or what's wrong with that.
    pub fn when(&self, cx: &App) -> Result<When, &'static str> {
        const BACKWARDS: &str = "It ends before it starts";
        let when = if self.all_day {
            let (first, last) = (self.first, self.last);
            if last < first {
                return Err(BACKWARDS);
            }
            When::AllDay { first, last }
        } else {
            let time = |field: &Entity<TextInput>| parse_time(field.read(cx).text());
            let (Some(from), Some(to)) = (time(&self.from), time(&self.to)) else {
                return Err(match self.clock {
                    CalendarClock::TwentyFour => "Write a time as 09:30",
                    CalendarClock::Twelve => "Write a time as 9:30 am",
                });
            };
            let (start, end) = (self.first.to_datetime(from), self.last.to_datetime(to));
            if end < start {
                return Err(BACKWARDS);
            }
            When::Timed {
                start,
                end,
                zone: self.zone.clone(),
            }
        };
        let plain = self.can_stop();
        match self.until {
            Some(until) if plain && until < self.first => {
                Err("It stops repeating before it starts")
            }
            _ => Ok(when),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entries::tests::entry;
    use skaera::TestAppContext;
    use skaera::widgets::EventTime;

    fn draft(rule: &str, cx: &mut TestAppContext) -> Draft {
        // Friday 25 December.
        let start = Date::constant(2026, 12, 25).at(9, 0, 0, 0);
        let end = Date::constant(2026, 12, 25).at(10, 0, 0, 0);
        let mut entry = entry("Swim", EventTime::Timed { start, end });
        entry.repeat = Some(Repeat::new(rule).unwrap());
        cx.update(|cx| Draft::of(&entry, None, Settings::default().clock(), cx))
    }

    fn rule(draft: &Draft) -> String {
        draft.repeat().unwrap().rule().to_owned()
    }

    fn days(draft: &Draft) -> Vec<Weekday> {
        match &draft.repeats {
            Repeats::Custom(custom) => custom.days.clone(),
            _ => Vec::new(),
        }
    }

    #[skaera::test]
    fn a_rule_thats_left_alone_stays_as_it_was_written(cx: &mut TestAppContext) {
        for written in [
            "INTERVAL=2;FREQ=WEEKLY;BYDAY=FR,MO",
            "FREQ=MONTHLY;BYDAY=-1FR",
            "FREQ=MONTHLY;BYDAY=FR;BYSETPOS=2;COUNT=3",
        ] {
            assert_eq!(rule(&draft(written, cx)), written);
        }
    }

    #[skaera::test]
    fn the_first_is_always_on_one_of_the_days_chosen(cx: &mut TestAppContext) {
        let mut draft = draft("FREQ=WEEKLY;BYDAY=FR", cx);
        assert!(matches!(draft.repeats, Repeats::Custom(_)));
        draft.repeat_on(Weekday::Monday, true);
        assert_eq!(draft.first, Date::constant(2026, 12, 25));
        assert!(rule(&draft).contains("BYDAY=MO,FR"), "{}", rule(&draft));
        // Without its own day it's on from the next there is.
        draft.repeat_on(Weekday::Friday, false);
        assert_eq!(draft.first, Date::constant(2026, 12, 28));
        assert_eq!(draft.last, draft.first);
        assert_eq!(days(&draft), [Weekday::Monday]);
        // The last can't go.
        draft.repeat_on(Weekday::Monday, false);
        assert_eq!(days(&draft), [Weekday::Monday]);
        // Moved to another day, that's the day it's on.
        draft.start_on(Date::constant(2026, 12, 30));
        assert_eq!(days(&draft), [Weekday::Wednesday]);
        assert_eq!(rule(&draft), "FREQ=WEEKLY");
    }

    /// Its end goes with its start, on into the next day, and the other way it doesn't.
    #[skaera::test]
    fn an_event_keeps_its_length_as_its_start_moves(cx: &mut TestAppContext) {
        let mut draft = draft("FREQ=WEEKLY", cx);
        let time = |hour, minute| Time::constant(hour, minute, 0, 0);
        let long = |draft: &Draft, cx: &App| match draft.when(cx) {
            Ok(When::Timed { start, end, .. }) => (start.time(), start.duration_until(end)),
            _ => panic!("no times"),
        };
        cx.update(|cx| {
            let (_, was) = long(&draft, cx);
            for hour in [14, 23, 0, 8] {
                draft.set_time(false, time(hour, 30), cx);
                assert_eq!(long(&draft, cx), (time(hour, 30), was));
            }
            draft.set_time(true, time(20, 0), cx);
            assert_eq!(draft.time(false, cx), Some(time(8, 30)));
            assert_eq!(draft.time(true, cx), Some(time(20, 0)));
        });
    }

    #[skaera::test]
    fn what_would_be_lost_is_known(cx: &mut TestAppContext) {
        let mut draft = draft("FREQ=WEEKLY", cx);
        assert!(!cx.update(|cx| draft.is_changed(cx)));
        // Opening a line for its place says nothing yet.
        draft.open_words(false);
        assert!(cx.update(|cx| draft.has_place(cx) && !draft.has_notes(cx)));
        assert!(!cx.update(|cx| draft.is_changed(cx)));
        cx.update(|cx| {
            draft
                .place
                .update(cx, |place, cx| place.set_text("Lido", cx))
        });
        assert!(cx.update(|cx| draft.is_changed(cx)));
        cx.update(|cx| draft.place.update(cx, |place, cx| place.set_text("", cx)));
        draft.all_day = true;
        assert!(cx.update(|cx| draft.is_changed(cx)));
    }
}
