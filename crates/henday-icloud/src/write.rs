//! Events into iCalendar. A file that's there already is changed line by
//! line, and only in what was changed: whatever else it says, much of which
//! isn't known here, stays as it was written.

use crate::read::{read, which};
use crate::zone;
use calcard::{common::IanaParse, icalendar::ICalendarDuration};
use henday_core::{Alert, Details, Event, Exception, Repeat, When};
use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};

/// When an alert for a whole day counts from, as in reading: nine that day.
const MORNING: i64 = 9 * 60;
/// How long a line may be, in bytes.
const LINE: usize = 75;

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("it can’t be written as iCalendar")]
pub struct Unwritable;

/// A part of a file, from its `BEGIN` to its `END`.
#[derive(Clone, Debug, Default)]
pub(crate) struct Part {
    pub name: String,
    pub holds: Vec<Held>,
}

#[derive(Clone, Debug)]
pub(crate) enum Held {
    /// A line, unfolded.
    Line(String),
    Part(Part),
}

/// A line's property.
fn property(line: &str) -> &str {
    line.split([';', ':']).next().unwrap_or(line)
}

/// A line's value.
pub(crate) fn value(line: &str) -> &str {
    let mut quoted = false;
    let colon = line.find(|c| {
        quoted ^= c == '"';
        c == ':' && !quoted
    });
    colon.map_or("", |at| &line[at + 1..])
}

/// How deep parts may be nested: a calendar, an event and its alarm are three.
const DEEPEST: usize = 16;

impl Part {
    /// The calendar in `text`.
    pub fn parse(text: &str) -> Result<Part, Unwritable> {
        let mut all = Part::parse_all(text)?;
        all.truncate(1);
        all.pop().ok_or(Unwritable)
    }

    /// Every calendar in `text`, which is one or more.
    ///
    /// # Errors
    ///
    /// When it isn't calendars, or its parts are nested deeper than any
    /// calendar's are.
    pub fn parse_all(text: &str) -> Result<Vec<Part>, Unwritable> {
        let mut lines: Vec<String> = Vec::new();
        for line in text.split('\n') {
            let line = line.strip_suffix('\r').unwrap_or(line);
            match (line.strip_prefix([' ', '\t']), lines.last_mut()) {
                (Some(more), Some(last)) => last.push_str(more),
                _ => lines.push(line.to_owned()),
            }
        }
        let mut open = vec![Part::default()];
        for line in lines.into_iter().filter(|line| !line.is_empty()) {
            let named = |word: &str| {
                let is_it = property(&line).eq_ignore_ascii_case(word);
                is_it.then(|| value(&line).trim().to_uppercase())
            };
            if let Some(name) = named("BEGIN") {
                // Parts are written, copied and dropped one inside another,
                // so a file nested without end would run the stack out.
                if open.len() > DEEPEST {
                    return Err(Unwritable);
                }
                let holds = Vec::new();
                open.push(Part { name, holds });
            } else if let Some(name) = named("END") {
                let part = open.pop().filter(|part| part.name == name);
                let part = part.ok_or(Unwritable)?;
                open.last_mut()
                    .ok_or(Unwritable)?
                    .holds
                    .push(Held::Part(part));
            } else {
                open.last_mut()
                    .ok_or(Unwritable)?
                    .holds
                    .push(Held::Line(line));
            }
        }
        let [file] = &mut open[..] else {
            return Err(Unwritable);
        };
        let calendars = file.holds.drain(..).filter_map(|held| match held {
            Held::Part(part) if part.name == "VCALENDAR" => Some(part),
            _ => None,
        });
        let calendars: Vec<_> = calendars.collect();
        match calendars.is_empty() {
            true => Err(Unwritable),
            false => Ok(calendars),
        }
    }

    pub fn parts(&self) -> impl Iterator<Item = &Part> {
        self.holds.iter().filter_map(|held| match held {
            Held::Part(part) => Some(part),
            Held::Line(_) => None,
        })
    }

    pub fn parts_mut(&mut self) -> impl Iterator<Item = &mut Part> {
        self.holds.iter_mut().filter_map(|held| match held {
            Held::Part(part) => Some(part),
            Held::Line(_) => None,
        })
    }

    /// Its lines that say `name`.
    pub fn lines(&self, name: &str) -> impl Iterator<Item = &str> {
        self.holds.iter().filter_map(move |held| match held {
            Held::Line(line) if property(line).eq_ignore_ascii_case(name) => Some(line.as_str()),
            _ => None,
        })
    }

    pub fn lines_mut(&mut self, name: &str) -> impl Iterator<Item = &mut String> {
        self.holds.iter_mut().filter_map(move |held| match held {
            Held::Line(line) if property(line).eq_ignore_ascii_case(name) => Some(line),
            _ => None,
        })
    }

    pub fn text(&self) -> String {
        let mut text = String::new();
        self.write(&mut text);
        text
    }

    fn write(&self, to: &mut String) {
        fold(&format!("BEGIN:{}", self.name), to);
        for held in &self.holds {
            match held {
                Held::Line(line) => fold(line, to),
                Held::Part(part) => part.write(to),
            }
        }
        fold(&format!("END:{}", self.name), to);
    }

    pub fn new(name: &str, lines: &[&str]) -> Part {
        Part {
            name: name.to_owned(),
            holds: lines
                .iter()
                .map(|line| Held::Line((*line).to_owned()))
                .collect(),
        }
    }

    pub fn line(&self, name: &str) -> Option<&str> {
        self.lines(name).next()
    }

    pub fn drop(&mut self, name: &str) {
        self.holds.retain(
            |held| !matches!(held, Held::Line(line) if property(line).eq_ignore_ascii_case(name)),
        );
    }

    /// Puts `line` where its property was, or after the others.
    fn set(&mut self, line: String) {
        let name = property(&line).to_owned();
        let is_it = |held: &Held| matches!(held, Held::Line(line) if property(line).eq_ignore_ascii_case(&name));
        let at = self.holds.iter().position(is_it);
        self.drop(&name);
        self.insert(at, line);
    }

    /// Adds `line`: at `at`, or before the parts it has.
    fn insert(&mut self, at: Option<usize>, line: String) {
        let parts = |held: &Held| matches!(held, Held::Part(_));
        let at = at.or_else(|| self.holds.iter().position(parts));
        let at = at.unwrap_or(self.holds.len());
        self.holds.insert(at, Held::Line(line));
    }

    /// Sets text, or takes it away if there's none.
    fn set_text(&mut self, name: &str, text: &str) {
        match text.is_empty() {
            true => self.drop(name),
            false => self.set(format!("{name}:{}", escaped(text))),
        }
    }

    /// Makes an event that says `was` say `now`.
    fn details(&mut self, was: Option<&Details>, now: &Details) {
        let new = |same: fn(&Details, &Details) -> bool| was.is_none_or(|was| !same(was, now));
        if new(|was, now| was.title == now.title) {
            self.set_text("SUMMARY", &now.title);
        }
        if new(|was, now| was.when == now.when) {
            self.when(&now.when);
        }
        if new(|was, now| was.place == now.place) {
            self.set_text("LOCATION", &now.place);
            // Where the old one is on a map.
            self.drop("X-APPLE-STRUCTURED-LOCATION");
        }
        if new(|was, now| was.notes == now.notes) {
            self.set_text("DESCRIPTION", &now.notes);
            self.drop("X-ALT-DESC");
        }
        if new(|was, now| was.tentative == now.tentative) {
            let status = if now.tentative {
                "TENTATIVE"
            } else {
                "CONFIRMED"
            };
            self.set(format!("STATUS:{status}"));
        }
        // An alert's counted from elsewhere for a whole day.
        if new(|was, now| was.alert == now.alert && all_day(&was.when) == all_day(&now.when)) {
            self.alert(was, now);
        }
    }

    fn when(&mut self, when: &When) {
        let (start, end) = match when {
            // Written as the day after the last.
            When::AllDay { first, last } => (
                first.to_datetime(Time::midnight()),
                last.saturating_add(1.day()).to_datetime(Time::midnight()),
            ),
            When::Timed { start, end, .. } => (*start, *end),
        };
        self.set(format!("DTSTART{}", time(start, when)));
        self.drop("DURATION");
        self.set(format!("DTEND{}", time(end, when)));
    }

    /// Use the same rule as the reader: the shortest lead time, measured
    /// from the old start. An absolute alarm isn't one the editor shows.
    fn alarms(&self, day: bool) -> impl Iterator<Item = (usize, u32)> {
        self.holds
            .iter()
            .enumerate()
            .filter_map(move |(index, held)| {
                let Held::Part(part) = held else { return None };
                if part.name != "VALARM" {
                    return None;
                }
                let action = value(part.line("ACTION")?);
                if !action.eq_ignore_ascii_case("DISPLAY") && !action.eq_ignore_ascii_case("AUDIO")
                {
                    return None;
                }
                let from = ICalendarDuration::parse(value(part.line("TRIGGER")?).as_bytes())?;
                let before = -from.as_seconds() / 60 + if day { MORNING } else { 0 };
                Some((index, u32::try_from(before).ok()?))
            })
    }

    /// Edit only the alarm the reader saw, preserving the others verbatim.
    fn alert(&mut self, was: Option<&Details>, now: &Details) {
        let at = was.and_then(|old| {
            let shown = old.alert?;
            self.alarms(all_day(&old.when))
                .find(|(_, minutes)| *minutes == shown.minutes_before)
                .map(|(index, _)| index)
        });
        let Some(alert) = now.alert else {
            if let Some(at) = at {
                self.holds.remove(at);
            }
            return;
        };
        let from = if all_day(&now.when) { MORNING } else { 0 } - i64::from(alert.minutes_before);
        let sign = if from < 0 { "-" } else { "" };
        let trigger = format!("TRIGGER:{sign}PT{}M", from.abs());
        if let Some(at) = at
            && let Held::Part(part) = &mut self.holds[at]
        {
            part.set(trigger);
        } else {
            let alarm = ["ACTION:DISPLAY", "DESCRIPTION:Reminder", &trigger];
            self.holds.push(Held::Part(Part::new("VALARM", &alarm)));
        }
    }

    /// Removing or moving the closest alarm can reveal another one.
    fn expected_alert(&self, details: &mut Details) {
        if let Some(minutes_before) = self.alarms(all_day(&details.when)).map(|(_, m)| m).min() {
            details.alert = Some(Alert { minutes_before });
        }
    }

    /// Has it repeat, and leave out those `event` does.
    fn repeat(&mut self, was: Option<&Event>, event: &Event) {
        if was.is_none_or(|was| was.repeat != event.repeat) {
            self.drop("RRULE");
            if let Some(rule) = &event.repeat {
                let rule = ending(rule, &event.details.when);
                self.insert(None, format!("RRULE:{}", rule.rule()));
            }
        }
        let out = |event: &Event| {
            let out = event.exceptions.iter().filter(|one| one.instead.is_none());
            let mut out: Vec<_> = out.map(|one| one.at).collect();
            out.sort();
            (out, zone_of(&event.details.when).map(str::to_owned))
        };
        let (now, _) = out(event);
        if was.map_or(!now.is_empty(), |was| out(was) != out(event)) {
            self.drop("EXDATE");
            for at in now {
                self.insert(None, format!("EXDATE{}", time(at, &event.details.when)));
            }
        }
    }

    /// Marks it as changed `at`, so others know which is the later.
    fn stamp(&mut self, at: Timestamp) {
        let at = at.strftime("%Y%m%dT%H%M%SZ");
        self.set(format!("DTSTAMP:{at}"));
        self.set(format!("LAST-MODIFIED:{at}"));
        let count = self.line("SEQUENCE").map(|line| value(line).trim());
        let count = count.and_then(|count| count.parse::<u32>().ok());
        self.set(format!(
            "SEQUENCE:{}",
            count.map_or(0, |count| count.saturating_add(1))
        ));
    }
}

fn all_day(when: &When) -> bool {
    matches!(when, When::AllDay { .. })
}

fn zone_of(when: &When) -> Option<&str> {
    match when {
        When::Timed { zone, .. } => zone.as_deref(),
        When::AllDay { .. } => None,
    }
}

pub(crate) fn is_utc(zone: &str) -> bool {
    matches!(zone, "UTC" | "Etc/UTC")
}

/// `at` as `when` has its times: what follows the property's name.
fn time(at: DateTime, when: &When) -> String {
    if all_day(when) {
        return format!(";VALUE=DATE:{}", at.strftime("%Y%m%d"));
    }
    let time = at.strftime("%Y%m%dT%H%M%S");
    match zone_of(when) {
        Some(zone) if is_utc(zone) => format!(":{time}Z"),
        Some(zone) => format!(";TZID={zone}:{time}"),
        None => format!(":{time}"),
    }
}

/// `rule` with its end as RFC 5545 has it: a day for whole days, and in UTC
/// for times in a zone.
fn ending(rule: &Repeat, when: &When) -> Repeat {
    let Some(until) = rule.until() else {
        return rule.clone();
    };
    let day = until.get(..8).unwrap_or(until);
    if all_day(when) {
        return rule.ending(day);
    }
    let time = match until.contains('T') {
        true => DateTime::strptime("%Y%m%dT%H%M%S", until).ok(),
        false => Date::strptime("%Y%m%d", day)
            .ok()
            .map(|day| day.at(23, 59, 59, 0)),
    };
    // In UTC already.
    let Some(time) = time.filter(|_| !until.ends_with('Z')) else {
        return rule.clone();
    };
    let zone = zone_of(when).and_then(|zone| TimeZone::get(zone).ok());
    let utc = zone.and_then(|zone| time.to_zoned_datetime(zone).ok());
    match utc {
        Some(utc) => rule.ending(&utc.timestamp().strftime("%Y%m%dT%H%M%SZ").to_string()),
        None => rule.ending(&time.strftime("%Y%m%dT%H%M%S").to_string()),
    }
}

pub(crate) fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' | ',' | ';' => out.extend(['\\', c]),
            '\n' => out.push_str("\\n"),
            c if c.is_control() && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

/// Adds `line`, over as many as it takes.
fn fold(line: &str, to: &mut String) {
    let mut room = LINE;
    for c in line.chars() {
        if c.len_utf8() > room {
            to.push_str("\r\n ");
            room = LINE - 1;
        }
        room -= c.len_utf8();
        to.push(c);
    }
    to.push_str("\r\n");
}

/// A file with nothing in it yet.
pub(crate) fn empty() -> Part {
    let lines = [
        "VERSION:2.0",
        "PRODID:-//Mars7x//Henday//EN",
        "CALSCALE:GREGORIAN",
    ];
    Part::new("VCALENDAR", &lines)
}

/// A new file for `event`, called `uid`, or `like` another that says what
/// `was`.
pub fn create(
    event: &Event,
    uid: &str,
    like: Option<(&str, &Event)>,
    at: Timestamp,
) -> Result<String, Unwritable> {
    let created = format!("CREATED:{}", at.strftime("%Y%m%dT%H%M%SZ"));
    let uid = format!("UID:{uid}");
    let Some((text, was)) = like else {
        let mut file = empty();
        let new = Part::new("VEVENT", &[&uid, &created]);
        file.holds.push(Held::Part(new));
        return finish(file, &[None], None, event, at);
    };
    let mut file = Part::parse(text)?;
    for held in &mut file.holds {
        if let Held::Part(part) = held
            && part.name == "VEVENT"
        {
            part.set(uid.clone());
            part.set(created.clone());
        }
    }
    finish(file, &which(text), Some(was), event, at)
}

/// The file `text`, which says `was`, saying `now`.
pub fn change(text: &str, was: &Event, now: &Event, at: Timestamp) -> Result<String, Unwritable> {
    finish(Part::parse(text)?, &which(text), Some(was), now, at)
}

/// `file` saying `now`; its events are `which` of their series.
fn finish(
    mut file: Part,
    which: &[Option<DateTime>],
    was: Option<&Event>,
    now: &Event,
    at: Timestamp,
) -> Result<String, Unwritable> {
    let place = file
        .holds
        .iter()
        .position(|held| matches!(held, Held::Part(part) if part.name == "VEVENT"));
    let place = place.ok_or(Unwritable)?;
    let mut events = Vec::new();
    file.holds.retain(|held| match held {
        Held::Part(part) if part.name == "VEVENT" => {
            events.push(part.clone());
            false
        }
        _ => true,
    });
    if events.len() != which.len() {
        return Err(Unwritable);
    }
    let mut ones: Vec<(DateTime, Part)> = Vec::new();
    let mut whole = None;
    for (which, part) in which.iter().zip(events) {
        match which {
            Some(at) => ones.push((*at, part)),
            None => whole = Some(part),
        }
    }
    let mut whole = whole.ok_or(Unwritable)?;
    let mut written = Vec::new();
    let mut expected = now.clone();
    whole.details(was.map(|was| &was.details), &now.details);
    whole.repeat(was, now);
    whole.expected_alert(&mut expected.details);
    let moved = was.is_none_or(|was| zone_of(&was.details.when) != zone_of(&now.details.when))
        || was.is_some_and(|was| all_day(&was.details.when) != all_day(&now.details.when));
    for (one, check) in now.exceptions.iter().zip(&mut expected.exceptions) {
        if let Some(part) = exception(one, &whole, &mut ones, was, now, moved, at) {
            if let Some(details) = &mut check.instead {
                part.expected_alert(details);
            }
            written.push(part);
        }
    }
    whole.stamp(at);
    written.insert(0, whole);

    let mut zones: Vec<&str> = Vec::new();
    let others = now.exceptions.iter().filter_map(|one| one.instead.as_ref());
    for details in others.chain([&now.details]) {
        let zone = zone_of(&details.when).filter(|zone| !is_utc(zone));
        zones.extend(zone.filter(|zone| !zones.contains(zone)));
    }
    let known = |file: &Part, zone: &str| {
        file.holds.iter().any(|held| {
            matches!(held, Held::Part(part) if part.name == "VTIMEZONE"
                && part.line("TZID").is_some_and(|line| value(line) == zone))
        })
    };
    let mut parts: Vec<Held> = Vec::new();
    for zone in zones {
        if !known(&file, zone) {
            let text = zone::describe(zone, now.details.when.start()).ok_or(Unwritable)?;
            // Parsed as if it were a calendar, for its one part.
            let holder = Part::parse(&format!("BEGIN:VCALENDAR\n{text}END:VCALENDAR\n"))?;
            parts.extend(holder.holds);
        }
    }
    parts.extend(written.into_iter().map(Held::Part));
    file.holds.splice(place..place, parts);
    let text = file.text();
    // Never send what wouldn't come back as it's meant.
    match read(&text, &now.id.0, &now.calendar).as_deref() {
        Ok([back]) if says(back) == says(&expected) => Ok(text),
        _ => Err(Unwritable),
    }
}

/// The part for one of a series that's changed, if it has one.
fn exception(
    one: &Exception,
    whole: &Part,
    ones: &mut Vec<(DateTime, Part)>,
    was: Option<&Event>,
    now: &Event,
    moved: bool,
    stamp: Timestamp,
) -> Option<Part> {
    let mut take = |at: DateTime| {
        let place = ones.iter().position(|(other, _)| *other == at)?;
        Some(ones.remove(place).1)
    };
    let mut before = was.into_iter().flat_map(|was| &was.exceptions);
    let Some(details) = &one.instead else {
        // One that says it's called off can go on saying it.
        let same = before.any(|other| other == one) && !moved;
        return same.then(|| take(one.at)).flatten();
    };
    // It's the one it was, or that has moved with its series.
    let before: Vec<_> = before.collect();
    let old = before
        .iter()
        .find(|other| other.at == one.at)
        .or_else(|| before.iter().find(|other| other.instead == one.instead));
    let old = old.and_then(|old| Some((old.at, old.instead.as_ref()?)));
    let id = format!("RECURRENCE-ID{}", time(one.at, &now.details.when));
    if let Some((at, said)) = old
        && let Some(mut part) = take(at)
    {
        let same = said == details;
        part.details(Some(said), details);
        if moved || at != one.at {
            part.set(id);
        }
        if !same || moved || at != one.at {
            part.stamp(stamp);
        }
        return Some(part);
    }
    let mut part = whole.clone();
    for name in ["RRULE", "EXDATE", "RDATE"] {
        part.drop(name);
    }
    part.set(id);
    part.details(Some(&now.details), details);
    part.stamp(stamp);
    Some(part)
}

/// What an event says, however it's put.
fn says(event: &Event) -> (Details, bool, Vec<(DateTime, Option<Details>)>) {
    let plain = |details: &Details| {
        let mut details = details.clone();
        for text in [&mut details.title, &mut details.place, &mut details.notes] {
            *text = text.replace('\r', "").trim().to_owned();
        }
        if let When::Timed {
            zone: Some(zone), ..
        } = &mut details.when
            && is_utc(zone)
        {
            *zone = "UTC".into();
        }
        details
    };
    let ones = event.exceptions.iter();
    let mut ones: Vec<_> = ones
        .map(|one| (one.at, one.instead.as_ref().map(plain)))
        .collect();
    ones.sort_by_key(|(at, _)| *at);
    (plain(&event.details), event.repeat.is_some(), ones)
}

#[cfg(test)]
mod tests {
    use super::*;
    use henday_core::CalendarId;

    #[test]
    fn a_file_nested_without_end_is_refused() {
        let deep = 200_000;
        let text = format!(
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\n{}{}END:VEVENT\nEND:VCALENDAR\n",
            "BEGIN:A\n".repeat(deep),
            "END:A\n".repeat(deep)
        );
        assert!(Part::parse_all(&text).is_err());
    }

    const NOW: &str = "2026-12-21T12:00:00Z";

    /// As Apple writes one, with much that isn't known here.
    const MEETING: &str = "BEGIN:VCALENDAR
VERSION:2.0
PRODID:-//Apple Inc.//iOS 26//EN
X-WR-CALNAME:Work
BEGIN:VTIMEZONE
TZID:Europe/London
BEGIN:STANDARD
DTSTART:19961027T020000
TZOFFSETFROM:+0100
TZOFFSETTO:+0000
RRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU
END:STANDARD
END:VTIMEZONE
BEGIN:VEVENT
UID:ABC
SEQUENCE:3
DTSTAMP:20261201T000000Z
SUMMARY;LANGUAGE=en:Stand-up
LOCATION:Room 1
X-APPLE-STRUCTURED-LOCATION;VALUE=URI;X-TITLE=\"Room: 1\":geo:51.5,-0.1
URL;VALUE=URI:https://example.com/a,b
DTSTART;TZID=Europe/London:20261005T090000
DTEND;TZID=Europe/London:20261005T093000
RRULE:FREQ=WEEKLY;UNTIL=20261228T090000Z
EXDATE;TZID=Europe/London:20261012T090000
BEGIN:VALARM
X-WR-ALARMUID:1
ACTION:DISPLAY
TRIGGER:-PT15M
END:VALARM
BEGIN:VALARM
ACTION:DISPLAY
TRIGGER;VALUE=DATE-TIME:20261005T060000Z
END:VALARM
END:VEVENT
BEGIN:VEVENT
UID:ABC
RECURRENCE-ID;TZID=Europe/London:20261019T090000
DTSTAMP:20261201T000000Z
SUMMARY:Stand-up
X-MINE:kept
DTSTART;TZID=Europe/London:20261019T110000
DTEND;TZID=Europe/London:20261019T113000
END:VEVENT
END:VCALENDAR
";

    fn event(text: &str) -> Event {
        let mut events = read(text, "id", &CalendarId("home".into())).unwrap();
        assert_eq!(events.len(), 1);
        events.remove(0)
    }

    /// `text` with its event changed: the lines gone, and those that came.
    fn changed(text: &str, how: impl Fn(&mut Event)) -> (Vec<String>, Vec<String>) {
        let was = event(text);
        let mut now = was.clone();
        how(&mut now);
        let after = change(text, &was, &now, NOW.parse().unwrap()).unwrap();
        now.exceptions.sort_by_key(|one| one.at);
        assert_eq!(event(&after), now, "{after}");
        assert!(after.split("\r\n").all(|line| line.len() <= LINE));
        let lines = |text: &str| -> Vec<String> {
            let text = text.replace("\r\n", "\n").replace("\n ", "");
            let same = ["DTSTAMP", "SEQUENCE", "LAST-MOD"];
            let lines = text.lines().map(str::to_owned);
            lines
                .filter(|line| !same.iter().any(|name| line.starts_with(name)))
                .collect()
        };
        let (mut gone, mut came) = (lines(text), Vec::new());
        for line in lines(&after) {
            match gone.iter().position(|other| *other == line) {
                Some(at) => drop(gone.remove(at)),
                None => came.push(line),
            }
        }
        (gone, came)
    }

    #[test]
    fn editing_the_closest_alarm_leaves_the_others_alone() {
        let extra = "BEGIN:VALARM\nACTION:AUDIO\nTRIGGER:-PT1H\nEND:VALARM\n";
        let text = MEETING.replacen("BEGIN:VALARM", &format!("{extra}BEGIN:VALARM"), 1);
        let was = event(&text);
        assert_eq!(was.details.alert.unwrap().minutes_before, 15);
        for minutes in [None, Some(30), Some(90)] {
            let mut now = was.clone();
            now.details.alert = minutes.map(|minutes_before| Alert { minutes_before });
            let after = change(&text, &was, &now, NOW.parse().unwrap()).unwrap();
            assert!(after.replace("\r\n", "\n").contains(extra));
            assert!(!after.contains("TRIGGER:-PT15M"));
            if let Some(minutes) = minutes {
                assert!(after.contains(&format!("TRIGGER:-PT{minutes}M")));
            }
            assert_eq!(
                event(&after).details.alert.unwrap().minutes_before,
                minutes.unwrap_or(60).min(60)
            );
        }
    }

    #[test]
    fn nothing_but_whats_changed_is_touched() {
        let (gone, came) = changed(MEETING, |event| event.details.title = "Café, daily".into());
        assert_eq!(gone, ["SUMMARY;LANGUAGE=en:Stand-up"]);
        assert_eq!(came, ["SUMMARY:Café\\, daily"]);
        let (gone, came) = changed(MEETING, |event| event.details.place = String::new());
        assert_eq!((gone.len(), came.len()), (2, 0));
        // An alarm at a time of its own isn't the one that's changed.
        let (gone, came) = changed(MEETING, |event| event.details.alert = None);
        assert_eq!((gone.len(), came.len()), (5, 0));
        assert!(gone.contains(&"TRIGGER:-PT15M".to_owned()));
        let long = "é".repeat(200) + "\n;\\ end";
        let (_, came) = changed(MEETING, |event| event.details.notes = long.clone());
        assert_eq!(came.len(), 1);
    }

    #[test]
    fn one_of_a_series_is_left_out_moved_or_put_back() {
        let at = |month, day| Date::constant(2026, month, day).at(9, 0, 0, 0);
        let (gone, came) = changed(MEETING, |event| {
            event.exceptions.push(Exception {
                at: at(11, 2),
                instead: None,
            });
        });
        assert!(gone.is_empty());
        assert_eq!(came, ["EXDATE;TZID=Europe/London:20261102T090000"]);
        // One changed alone starts from what they all say.
        let (gone, came) = changed(MEETING, |event| {
            let mut details = event.details.clone();
            details.place = "Room 2".into();
            details.when = When::Timed {
                start: at(11, 9),
                end: Date::constant(2026, 11, 9).at(9, 30, 0, 0),
                zone: Some("Europe/London".into()),
            };
            event.exceptions.push(Exception {
                at: at(11, 9),
                instead: Some(details),
            });
        });
        assert!(gone.is_empty());
        assert!(came.contains(&"RECURRENCE-ID;TZID=Europe/London:20261109T090000".into()));
        assert!(came.contains(&"LOCATION:Room 2".into()));
        assert!(!came.iter().any(|line| line.starts_with("RRULE")));
        // And changed again, only that.
        let (gone, came) = changed(MEETING, |event| {
            let one = event
                .exceptions
                .iter_mut()
                .find_map(|one| one.instead.as_mut());
            one.unwrap().notes = "Late".into();
        });
        assert_eq!(
            (gone.len(), &came[..]),
            (0, &["DESCRIPTION:Late".to_owned()][..])
        );
        let (gone, _) = changed(MEETING, |event| event.exceptions.clear());
        assert!(gone.contains(&"X-MINE:kept".to_owned()));
    }

    #[test]
    fn times_in_another_zone_or_none_say_so() {
        let (_, came) = changed(MEETING, |event| {
            let day = Date::constant(2026, 12, 7);
            event.repeat = None;
            event.exceptions.clear();
            event.details.when = When::Timed {
                start: day.at(9, 0, 0, 0),
                end: day.at(10, 0, 0, 0),
                zone: Some("America/New_York".into()),
            };
        });
        let start = "DTSTART;TZID=America/New_York:20261207T090000".to_owned();
        assert!(came.contains(&start) && came.contains(&"TZID:America/New_York".to_owned()));
        let days = |event: &mut Event| {
            event.repeat = Some(Repeat::new("FREQ=DAILY;UNTIL=20270103").unwrap());
            event.exceptions.clear();
            event.details.alert = Some(Alert { minutes_before: 0 });
            event.details.when = When::AllDay {
                first: Date::constant(2026, 12, 30),
                last: Date::constant(2026, 12, 31),
            };
        };
        let (_, came) = changed(MEETING, days);
        for line in [
            "DTSTART;VALUE=DATE:20261230",
            "DTEND;VALUE=DATE:20270101",
            "RRULE:FREQ=DAILY;UNTIL=20270103",
            "TRIGGER:PT540M",
        ] {
            assert!(came.contains(&line.to_owned()), "{line}: {came:?}");
        }
    }

    #[test]
    fn a_new_one_is_whole() {
        let mut new = event(MEETING);
        new.exceptions.clear();
        let text = create(&new, "NEW", None, NOW.parse().unwrap()).unwrap();
        assert_eq!(event(&text), new);
        for line in [
            "UID:NEW",
            "DTSTAMP:20261221T120000Z",
            "VERSION:2.0",
            "SEQUENCE:0",
        ] {
            assert!(text.contains(&format!("\r\n{line}\r\n")), "{line}: {text}");
        }
        // Like another, it's all of that but its name.
        let was = event(MEETING);
        let text = create(&was, "NEW", Some((MEETING, &was)), NOW.parse().unwrap()).unwrap();
        assert!(!text.contains("UID:ABC") && text.contains("X-MINE:kept"));
        assert_eq!(event(&text), was);
    }

    #[test]
    fn what_isnt_a_calendar_isnt_written_to() {
        let was = event(MEETING);
        for text in [
            "",
            "BEGIN:VCALENDAR\nEND:VCALENDAR\n",
            "BEGIN:VEVENT\nEND:VEVENT\n",
        ] {
            let refused = change(text, &was, &was, NOW.parse().unwrap());
            assert_eq!(refused, Err(Unwritable), "{text}");
        }
        let guests = MEETING.replacen("URL;", "ATTENDEE:mailto:a@example.com\nURL;", 1);
        assert!(event(&guests).locked && !was.locked);
    }

    #[test]
    fn zones_are_told_as_they_are() {
        let from = Date::constant(2026, 12, 21).at(9, 0, 0, 0);
        let told = |zone: &str| zone::describe(zone, from).unwrap();
        let london = told("Europe/London");
        assert_eq!(london.matches("BEGIN:STANDARD").count(), 1);
        assert!(london.contains("RRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU"));
        assert!(london.contains("TZOFFSETFROM:+0100\nTZOFFSETTO:+0000\nTZNAME:GMT"));
        let new_york = told("America/New_York");
        assert!(
            new_york.contains("BYMONTH=3;BYDAY=2SU") && new_york.contains("BYMONTH=11;BYDAY=1SU")
        );
        assert!(told("Asia/Tokyo").contains("TZOFFSETTO:+0900"));
        assert!(told("Asia/Kolkata").contains("TZOFFSETTO:+0530"));
        // By the moon there and then, so by no rule: each is written out.
        let then = Date::constant(2015, 1, 1).at(9, 0, 0, 0);
        let morocco = zone::describe("Africa/Casablanca", then).unwrap();
        assert!(morocco.matches("BEGIN:").count() > 20);
        assert_eq!(zone::describe("Nowhere", from), None);
    }
}
