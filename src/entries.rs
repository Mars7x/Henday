//! The calendar as the window shows it: calendars in the toolkit's colours,
//! each time an event happens as an entry, and the words for them.

use crate::settings::Settings;
use henday_core::{
    Alert, Answer, Calendar, CalendarId, Colour, Custom, Event, Guest, MonthDay, Occurrence, Often,
    Repeat, Shown, Unit, When, nth,
};
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};
use skaera::SharedString;
use skaera::widgets::calendar::{Date, DateTime, Time, Weekday};
use skaera::widgets::{CalendarClock, CalendarColour, CalendarEvent, EventTime};

/// Where calendars come from, as they're listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Group {
    /// Made here, to be named and deleted here.
    Mine,
    ICloud,
    Subscribed,
}

impl Group {
    pub const ALL: [Group; 3] = [Group::Mine, Group::ICloud, Group::Subscribed];

    pub fn words(self) -> &'static str {
        match self {
            Group::Mine => "My calendars",
            Group::ICloud => "iCloud",
            Group::Subscribed => "Subscribed",
        }
    }

    fn of(calendar: &Calendar) -> Group {
        match (&calendar.account, calendar.read_only) {
            (Some(_), _) => Group::ICloud,
            (None, false) => Group::Mine,
            (None, true) => Group::Subscribed,
        }
    }
}

/// A calendar: its events are given its name and colour as they're drawn.
#[derive(Clone, PartialEq, Eq)]
pub struct Source {
    pub id: CalendarId,
    pub name: SharedString,
    pub colour: CalendarColour,
    /// Whether it's ticked.
    pub shown: bool,
    pub group: Group,
    /// Whether its whole group is put away, ticked or not.
    pub hidden: bool,
    /// Whether its events can be changed.
    pub writable: bool,
    /// Whether it's the reader's to name and delete.
    pub own: bool,
}

impl Source {
    pub fn of(calendar: &Calendar, settings: &Settings) -> Source {
        let group = Group::of(calendar);
        Source {
            id: calendar.id.clone(),
            name: calendar.name.clone().into(),
            colour: match calendar.colour {
                Colour::Accent(at) => CalendarColour::Accent(at),
                Colour::Custom(own) => CalendarColour::Custom(own),
            },
            shown: calendar.shown,
            group,
            hidden: settings.hides(group),
            writable: !calendar.read_only,
            own: !calendar.read_only && !calendar.shared,
        }
    }

    /// Whether its events are to be seen.
    pub fn seen(&self) -> bool {
        self.shown && !self.hidden
    }

    /// Whether a new event could go in it.
    pub fn takes_events(&self) -> bool {
        self.writable && !self.hidden
    }
}

pub fn kept_colour(colour: CalendarColour) -> Colour {
    match colour {
        CalendarColour::Accent(at) => Colour::Accent(at),
        CalendarColour::Custom(own) => Colour::Custom(own),
    }
}

/// An event once, by the reader's clock.
#[derive(Clone, PartialEq, Eq)]
pub struct Entry {
    /// The same for as long as the window is open.
    pub id: usize,
    pub one: Occurrence,
    pub repeat: Option<Repeat>,
    /// Its calendar's place among the sources.
    pub calendar: usize,
    pub title: SharedString,
    pub time: EventTime,
    pub place: SharedString,
    pub notes: SharedString,
    pub alert: Option<Alert>,
    /// Whether it's to be changed only where it was made.
    pub locked: bool,
    pub guests: Vec<Guest>,
    /// What the reader's said, if they were asked to it.
    pub answer: Option<Answer>,
}

impl Entry {
    /// `one` of `event`'s, called `id`.
    pub fn of(id: usize, one: Occurrence, event: &Event, calendar: usize) -> Entry {
        Entry {
            id,
            repeat: event.repeat.clone(),
            locked: event.locked,
            guests: event.guests.clone(),
            answer: event.my_answer(),
            calendar,
            title: one.details.title.clone().into(),
            time: match one.shown {
                Shown::AllDay { first, last } => EventTime::AllDay { first, last },
                Shown::Timed { start, end } => EventTime::Timed { start, end },
            },
            place: one.details.place.clone().into(),
            notes: one.details.notes.clone().into(),
            alert: one.details.alert,
            one,
        }
    }

    /// As the calendar widgets draw it, in its calendar's colours.
    pub fn event(&self, sources: &[Source]) -> CalendarEvent {
        let source = &sources[self.calendar];
        let event = CalendarEvent::new(self.id.to_string(), self.title.clone(), self.time)
            .calendar(source.name.clone(), source.colour)
            .tentative(
                self.one.details.tentative
                    || matches!(self.answer, Some(Answer::None | Answer::Maybe)),
            );
        match self.place.is_empty() {
            true => event,
            false => event.place(self.place.clone()),
        }
    }

    /// Its first and last days.
    pub fn days(&self) -> (Date, Date) {
        self.one.shown.days()
    }

    /// Whether the reader said they aren't going: it's only found by looking
    /// for it.
    pub fn declined(&self) -> bool {
        self.answer == Some(Answer::NotGoing)
    }

    /// Whoever asked the reader to it.
    pub fn asked_by(&self) -> Option<&str> {
        let asker = self.guests.iter().find(|guest| guest.organiser);
        self.answer.and(asker).map(|guest| guest.name.as_str())
    }

    /// The last moment of it.
    pub fn ends(&self) -> DateTime {
        match self.time {
            EventTime::AllDay { last, .. } => last.at(23, 59, 59, 0),
            EventTime::Timed { end, .. } => end,
        }
    }

    /// Whether `words`, in lower case, are in its title, place or notes, in any case.
    pub fn matches(&self, words: &str) -> bool {
        [&self.title, &self.place, &self.notes]
            .iter()
            .any(|text| text.to_lowercase().contains(words))
    }

    /// Its order in a day: whole days first, then by when it starts.
    pub fn order(&self) -> (Option<DateTime>, usize) {
        match self.time {
            EventTime::AllDay { .. } => (None, self.id),
            EventTime::Timed { start, .. } => (Some(start), self.id),
        }
    }

    /// When it starts where it was made, if clocks there say otherwise than
    /// here: "15:00 in New York".
    pub fn elsewhere(&self, clock: CalendarClock) -> Option<String> {
        let When::Timed {
            start,
            zone: Some(zone),
            ..
        } = &self.one.details.when
        else {
            return None;
        };
        let here = matches!(self.time, EventTime::Timed { start: here, .. } if here == *start);
        (!here).then(|| format!("{} in {}", clock.words(start.time()), city(zone)))
    }
}

/// `entries` by day, from `from` for `days` days: each on its first day, or
/// on `from` if it had begun by then.
pub fn agenda<'a>(
    entries: impl Iterator<Item = &'a Entry>,
    from: Date,
    days: i32,
) -> Vec<(Date, Vec<&'a Entry>)> {
    let until = from.saturating_add(jiff::Span::new().days(days));
    let mut listed: Vec<_> = entries
        .filter(|entry| entry.days().1 >= from && entry.days().0 < until)
        .map(|entry| (entry.days().0.max(from), entry))
        .collect();
    listed.sort_by_key(|(day, entry)| (*day, entry.order()));
    let mut agenda: Vec<(Date, Vec<&Entry>)> = Vec::new();
    for (day, entry) in listed {
        match agenda.last_mut() {
            Some((last, entries)) if *last == day => entries.push(entry),
            _ => agenda.push((day, vec![entry])),
        }
    }
    agenda
}

/// `entries` by day as a search lists them: those from `today` on, the next first, then
/// those before it, the latest first. And how many days are of the first kind.
pub fn found<'a>(
    entries: impl Iterator<Item = &'a Entry>,
    today: Date,
) -> (Vec<(Date, Vec<&'a Entry>)>, usize) {
    let (coming, past): (Vec<_>, Vec<_>) = entries.partition(|entry| entry.days().1 >= today);
    let mut days = agenda(coming.into_iter(), today, i32::from(i16::MAX) * 200);
    let coming = days.len();
    let past = agenda(past.into_iter(), Date::MIN, i32::from(i16::MAX) * 200);
    days.extend(past.into_iter().rev());
    (days, coming)
}

/// A time as people write one: "9", "9:30", "09.30", "0930", "9:30 pm",
/// "9pm", whichever way they're shown.
pub fn parse_time(text: &str) -> Option<Time> {
    let text = text.trim().to_ascii_lowercase();
    let half = |half: &str| text.strip_suffix(half).map(str::trim_end);
    let (text, later) = match (half("am"), half("pm")) {
        (Some(text), _) => (text, Some(0)),
        (_, Some(text)) => (text, Some(12)),
        _ => (text.as_str(), None),
    };
    let (hour, minute) = match text.split_once([':', '.']) {
        Some((hour, minute)) if minute.len() == 2 => (hour, minute),
        Some(_) => return None,
        None if text.len() > 2 && text.is_ascii() => text.split_at(text.len() - 2),
        None => (text, "0"),
    };
    let number = |digits: &str| {
        let plain = digits.bytes().all(|digit| digit.is_ascii_digit());
        plain.then(|| digits.parse().ok()).flatten()
    };
    let hour: i8 = number(hour)?;
    let hour = match later {
        None => hour,
        Some(later) if (1..=12).contains(&hour) => hour % 12 + later,
        Some(_) => return None,
    };
    Time::new(hour, number(minute)?, 0, 0).ok()
}

/// "March 1, 2027".
pub fn long_date(date: Date) -> String {
    date.strftime("%B %-d, %Y").to_string()
}

/// "Mon, January 11", and the year unless it's `this` one.
pub fn day_and_year(date: Date, this: i16) -> String {
    let words = if date.year() == this {
        "%a, %B %-d"
    } else {
        "%a, %B %-d, %Y"
    };
    date.strftime(words).to_string()
}

/// When there's a choice of being told of an event.
pub const ALERTS: [Option<Alert>; 5] = {
    const fn before(minutes_before: u32) -> Option<Alert> {
        Some(Alert { minutes_before })
    }
    [None, before(0), before(10), before(60), before(24 * 60)]
};

pub fn alert_words(alert: Option<Alert>) -> SharedString {
    let Some(Alert { minutes_before }) = alert else {
        return "None".into();
    };
    let (many, unit) = match minutes_before {
        0 => return "When it starts".into(),
        minutes if minutes % (24 * 60) == 0 => (minutes / (24 * 60), "day"),
        minutes if minutes % 60 == 0 => (minutes / 60, "hour"),
        minutes => (minutes, "minute"),
    };
    let s = if many == 1 { "" } else { "s" };
    format!("{many} {unit}{s} before").into()
}

pub fn often_words(often: Often) -> &'static str {
    match often {
        Often::Daily => "Every day",
        Often::Weekly => "Every week",
        Often::Fortnightly => "Every 2 weeks",
        Often::Monthly => "Every month",
        Often::Yearly => "Every year",
    }
}

pub fn unit_words(unit: Unit, every: u32) -> &'static str {
    match (unit, every) {
        (Unit::Day, 1) => "day",
        (Unit::Day, _) => "days",
        (Unit::Week, 1) => "week",
        (Unit::Week, _) => "weeks",
        (Unit::Month, 1) => "month",
        (Unit::Month, _) => "months",
        (Unit::Year, 1) => "year",
        (Unit::Year, _) => "years",
    }
}

/// Which day of its month `date` is, one way of saying it.
pub fn month_day_words(on: MonthDay, date: Date) -> String {
    let which = match on {
        MonthDay::Date => return format!("Day {}", date.day()),
        MonthDay::Last => "last",
        MonthDay::Nth => ["first", "second", "third", "fourth", "fifth"][nth(date) as usize - 1],
    };
    format!("The {which} {}", date.strftime("%A"))
}

/// "Monday, Wednesday and Friday".
fn days_words(days: &[Weekday]) -> String {
    let names: Vec<_> = days.iter().map(|day| day_name(*day)).collect();
    match names.split_last() {
        Some((last, [])) => (*last).to_owned(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    }
}

pub fn day_name(day: Weekday) -> &'static str {
    match day {
        Weekday::Monday => "Monday",
        Weekday::Tuesday => "Tuesday",
        Weekday::Wednesday => "Wednesday",
        Weekday::Thursday => "Thursday",
        Weekday::Friday => "Friday",
        Weekday::Saturday => "Saturday",
        Weekday::Sunday => "Sunday",
    }
}

fn custom_words(custom: &Custom, date: Date, says_days: bool) -> String {
    let every = match custom.every {
        1 => format!("Every {}", unit_words(custom.unit, 1)),
        many => format!("Every {many} {}", unit_words(custom.unit, many)),
    };
    match custom.unit {
        Unit::Week if says_days => match custom.every {
            1 => format!("Every {}", days_words(&custom.days)),
            _ => format!("{every} on {}", days_words(&custom.days)),
        },
        Unit::Month if custom.on != MonthDay::Date => {
            let on = month_day_words(custom.on, date);
            format!("{every} on {}", on.replacen("The", "the", 1))
        }
        _ => every,
    }
}

/// How one that's on `date` by its rule repeats, as far as there are words
/// for it.
pub fn repeat_words(repeat: &Repeat, date: Date) -> String {
    if let Some((custom, until)) = repeat.as_custom(date) {
        let words = custom_words(&custom, date, repeat.rule().contains("BYDAY"));
        return match until {
            Some(day) => format!("{words} until {}", long_date(day)),
            None => words,
        };
    }
    // One that ends after so many, or at a time: its days at least.
    let part = |name: &str| {
        let mut parts = repeat
            .rule()
            .split(';')
            .filter_map(|part| part.split_once('='));
        parts.find(|(key, _)| *key == name).map(|(_, value)| value)
    };
    let known = ["FREQ", "INTERVAL", "BYDAY", "WKST", "UNTIL", "COUNT"];
    let mut names = repeat
        .rule()
        .split(';')
        .filter_map(|part| part.split('=').next());
    let day = |day: &str| match day {
        "MO" => Some(Weekday::Monday),
        "TU" => Some(Weekday::Tuesday),
        "WE" => Some(Weekday::Wednesday),
        "TH" => Some(Weekday::Thursday),
        "FR" => Some(Weekday::Friday),
        "SA" => Some(Weekday::Saturday),
        "SU" => Some(Weekday::Sunday),
        _ => None,
    };
    let days = part("BYDAY").and_then(|on| on.split(',').map(day).collect::<Option<Vec<_>>>());
    match days {
        Some(days)
            if names.all(|name| known.contains(&name))
                && part("FREQ") == Some("WEEKLY")
                && matches!(part("INTERVAL"), None | Some("1")) =>
        {
            format!("Every {}", days_words(&days))
        }
        _ => "Repeats by a rule of its own".into(),
    }
}

/// The place a zone's named after: "New York".
pub fn city(zone: &str) -> String {
    zone.rsplit('/').next().unwrap_or(zone).replace('_', " ")
}

/// Zones to choose from, one for each part of the world's clocks.
const ZONES: [&str; 30] = [
    "Pacific/Honolulu",
    "America/Anchorage",
    "America/Los_Angeles",
    "America/Denver",
    "America/Chicago",
    "America/New_York",
    "America/Halifax",
    "America/Sao_Paulo",
    "Atlantic/Azores",
    "Europe/London",
    "Europe/Paris",
    "Europe/Berlin",
    "Africa/Lagos",
    "Europe/Athens",
    "Africa/Cairo",
    "Africa/Johannesburg",
    "Europe/Istanbul",
    "Africa/Nairobi",
    "Asia/Dubai",
    "Asia/Karachi",
    "Asia/Kolkata",
    "Asia/Dhaka",
    "Asia/Bangkok",
    "Asia/Singapore",
    "Asia/Shanghai",
    "Asia/Tokyo",
    "Australia/Adelaide",
    "Australia/Sydney",
    "Pacific/Auckland",
    "UTC",
];

/// The zones there's a choice of for an event at `at`, west to east, with
/// `others` among them: the reader's, and one it has already.
pub fn zones(others: &[Option<String>], at: DateTime) -> Vec<(String, SharedString)> {
    let mut names: Vec<String> = ZONES.iter().map(|name| (*name).to_owned()).collect();
    for name in others.iter().flatten() {
        if !names.contains(name) {
            names.push(name.clone());
        }
    }
    let mut zones: Vec<_> = names
        .into_iter()
        .filter_map(|name| {
            let there = at.to_zoned_datetime(TimeZone::get(&name).ok()?).ok()?;
            let words = match name.as_str() {
                "UTC" => name.clone(),
                _ => format!("{}, UTC{}", city(&name), there.strftime("%:z")),
            };
            Some((there.offset().seconds(), name, words.into()))
        })
        .collect();
    zones.sort();
    zones
        .into_iter()
        .map(|(_, name, words)| (name, words))
        .collect()
}

/// What an event with no zone has for one.
pub const ANYWHERE: &str = "Wherever you are";

#[cfg(test)]
pub mod tests {
    use super::*;
    use henday_core::{Details, EventId};

    /// An entry at `time`, of nothing in particular.
    pub fn entry(title: &str, time: EventTime) -> Entry {
        let (when, shown) = match time {
            EventTime::AllDay { first, last } => {
                (When::AllDay { first, last }, Shown::AllDay { first, last })
            }
            EventTime::Timed { start, end } => (
                When::Timed {
                    start,
                    end,
                    zone: None,
                },
                Shown::Timed { start, end },
            ),
        };
        Entry {
            locked: false,
            guests: Vec::new(),
            answer: None,
            id: 0,
            one: Occurrence {
                event: EventId(title.into()),
                at: when.start(),
                details: Details {
                    title: title.into(),
                    when,
                    place: String::new(),
                    notes: String::new(),
                    alert: None,
                    tentative: false,
                },
                shown,
            },
            repeat: None,
            calendar: 0,
            title: title.to_owned().into(),
            time,
            place: "".into(),
            notes: "".into(),
            alert: None,
        }
    }

    #[test]
    fn times_are_read_as_people_write_them() {
        let time = |hour, minute| Some(Time::constant(hour, minute, 0, 0));
        for text in ["9:30", "09:30", " 9.30 ", "0930", "930"] {
            assert_eq!(parse_time(text), time(9, 30), "{text}");
        }
        assert_eq!(parse_time("9"), time(9, 0));
        assert_eq!(parse_time("23"), time(23, 0));
        for text in ["9pm", "9 PM", "9:00 pm", "0900pm"] {
            assert_eq!(parse_time(text), time(21, 0), "{text}");
        }
        assert_eq!(parse_time("12 am"), time(0, 0));
        assert_eq!(parse_time("12:30pm"), time(12, 30));
        for text in [
            "", "24", "9:3", "9:60", "noon", "-9:30", "+9", "９:30", "pm", "0 am", "13 pm", "9 xm",
        ] {
            assert_eq!(parse_time(text), None, "{text}");
        }
    }

    #[test]
    fn a_hidden_group_is_neither_seen_nor_added_to_but_keeps_its_ticks() {
        let calendar = |account: Option<&str>, read_only, shown| Calendar {
            id: CalendarId::new(),
            name: "Family".into(),
            colour: Colour::Accent(0),
            shown,
            read_only,
            account: account.map(|id| henday_core::AccountId(id.into())),
            shared: false,
        };
        let mut settings = Settings::default();
        let of = |calendar: &Calendar, settings: &Settings| {
            let source = Source::of(calendar, settings);
            (
                source.group,
                source.shown,
                source.seen(),
                source.takes_events(),
            )
        };
        let (mine, theirs) = (
            calendar(None, false, true),
            calendar(Some("a"), false, true),
        );
        let (unticked, others) = (calendar(None, false, false), calendar(None, true, true));
        assert_eq!(of(&mine, &settings), (Group::Mine, true, true, true));
        assert_eq!(of(&theirs, &settings), (Group::ICloud, true, true, true));
        assert_eq!(
            of(&others, &settings),
            (Group::Subscribed, true, true, false)
        );
        settings.hide(Group::Mine, true);
        assert_eq!(of(&mine, &settings), (Group::Mine, true, false, false));
        assert_eq!(of(&unticked, &settings), (Group::Mine, false, false, false));
        assert_eq!(of(&theirs, &settings), (Group::ICloud, true, true, true));
    }

    #[test]
    fn an_agenda_has_each_event_once_and_whats_under_way_first() {
        let day = |day| Date::constant(2026, 12, day);
        let at = |on, hour| EventTime::Timed {
            start: day(on).at(hour, 0, 0, 0),
            end: day(on).at(hour + 1, 0, 0, 0),
        };
        let entries = [
            entry("Lunch", at(22, 13)),
            entry("Stand-up", at(22, 9)),
            entry(
                "Visit",
                EventTime::AllDay {
                    first: day(21),
                    last: day(23),
                },
            ),
            entry("Swim", at(24, 12)),
            entry("Late", at(25, 12)),
        ];
        let listed = agenda(entries.iter(), day(22), 3);
        let titles = |at: usize| {
            let titles = listed[at].1.iter().map(|entry| entry.title.to_string());
            titles.collect::<Vec<_>>()
        };
        // From the middle of the visit: it's on the first day listed. The
        // 23rd has nothing new, and isn't.
        assert_eq!(
            (listed.len(), listed[0].0, listed[1].0),
            (2, day(22), day(24))
        );
        assert_eq!(titles(0), ["Visit", "Stand-up", "Lunch"]);
        assert_eq!(titles(1), ["Swim"]);
    }

    #[test]
    fn a_search_lists_whats_next_and_then_the_latest_before() {
        let at = |year, day| EventTime::Timed {
            start: Date::constant(year, 12, day).at(9, 0, 0, 0),
            end: Date::constant(year, 12, day).at(10, 0, 0, 0),
        };
        let entries = [
            entry("Oldest", at(2019, 1)),
            entry("Yesterday", at(2026, 21)),
            entry("Next year", at(2027, 1)),
            entry("Today", at(2026, 22)),
        ];
        let (days, coming) = found(entries.iter(), Date::constant(2026, 12, 22));
        let titles: Vec<_> = days.iter().map(|(_, on)| on[0].title.to_string()).collect();
        assert_eq!(titles, ["Today", "Next year", "Yesterday", "Oldest"]);
        assert_eq!(coming, 2);
    }

    #[test]
    fn rules_and_alerts_have_words() {
        let friday = Date::constant(2026, 12, 25);
        let words = |rule| repeat_words(&Repeat::new(rule).unwrap(), friday);
        assert_eq!(words("FREQ=WEEKLY"), "Every week");
        assert_eq!(
            words("FREQ=DAILY;UNTIL=20270301"),
            "Every day until March 1, 2027"
        );
        assert_eq!(
            words("FREQ=WEEKLY;BYDAY=MO,WE,FR"),
            "Every Monday, Wednesday and Friday"
        );
        assert_eq!(words("FREQ=WEEKLY;BYDAY=TU;COUNT=4"), "Every Tuesday");
        assert_eq!(
            words("FREQ=MONTHLY;BYDAY=-1FR"),
            "Every month on the last Friday"
        );
        assert_eq!(
            words("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,FR;UNTIL=20270301"),
            "Every 2 weeks on Monday and Friday until March 1, 2027"
        );
        assert_eq!(
            words("FREQ=YEARLY;BYDAY=2SU;BYMONTH=3"),
            "Repeats by a rule of its own"
        );
        let alert = |minutes_before| alert_words(Some(Alert { minutes_before }));
        assert_eq!(alert(10), "10 minutes before");
        assert_eq!(alert(60), "1 hour before");
        assert_eq!(alert(2880), "2 days before");
    }

    #[test]
    fn zones_go_west_to_east_with_the_ones_in_use() {
        let at = Date::constant(2026, 7, 1).at(12, 0, 0, 0);
        let own = Some("Europe/Lisbon".to_owned());
        let zones = zones(&[own, Some("Nowhere/At_all".into()), None], at);
        let place = |city: &str| {
            let found = zones.iter().position(|(_, words)| words.starts_with(city));
            found.unwrap_or_else(|| panic!("{city}"))
        };
        assert!(place("Honolulu") < place("New York") && place("Lisbon") < place("Tokyo"));
        assert_eq!(zones[place("Lisbon")].1, "Lisbon, UTC+01:00");
        assert!(!zones.iter().any(|(name, _)| name.starts_with("Nowhere")));
    }
}
