//! Events out of iCalendar (RFC 5545): one file is one event, with any of its
//! series that were changed.

use crate::guests::guests;
use calcard::Entry;
use calcard::common::PartialDateTime;
use calcard::common::timezone::Tz;
use calcard::icalendar::{
    ICalendar, ICalendarAction, ICalendarComponent, ICalendarComponentType, ICalendarEntry,
    ICalendarProperty, ICalendarStatus, ICalendarValue,
};
use henday_core::{Alert, CalendarId, Details, Event, EventId, Exception, Repeat, When};
use jiff::ToSpan;
use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;

/// When an alert for a whole day counts from: nine in the morning.
const MORNING: i64 = 9 * 60;

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Unreadable {
    #[error("it isn’t iCalendar")]
    Format,
    #[error("it has no start")]
    NoStart,
}

/// A time as it's written.
#[derive(Clone, Debug, PartialEq)]
enum At {
    Day(Date),
    Time(DateTime, Option<String>),
}

impl At {
    /// It by the clock in `zone`: as it is, where either has none.
    fn by(&self, zone: Option<&str>) -> DateTime {
        match self {
            At::Day(day) => day.at(0, 0, 0, 0),
            At::Time(time, own) => match (own.as_deref(), zone) {
                (Some(own), Some(zone)) if own != zone => moved(*time, own, zone).unwrap_or(*time),
                _ => *time,
            },
        }
    }
}

/// `time` in one zone, by the clock in another.
fn moved(time: DateTime, from: &str, to: &str) -> Option<DateTime> {
    let there = time.to_zoned_datetime(TimeZone::get(from).ok()?).ok()?;
    Some(there.with_time_zone(TimeZone::get(to).ok()?).datetime())
}

/// The events in `text`, given to `calendar` and called by `id`. That's one,
/// unless it's only some of somebody else's series, which are each their own.
pub fn read(text: &str, id: &str, calendar: &CalendarId) -> Result<Vec<Event>, Unreadable> {
    read_for(&[], text, id, calendar)
}

/// The same, to somebody with any of the addresses `mine`: they can answer
/// for themselves, and once is enough where it's several events.
pub(crate) fn read_for(
    mine: &[String],
    text: &str,
    id: &str,
    calendar: &CalendarId,
) -> Result<Vec<Event>, Unreadable> {
    let mut events = read_events(text, id, calendar)?;
    if events.iter().any(|event| event.locked) {
        let guests = guests(text, mine);
        for (at, event) in events.iter_mut().enumerate() {
            event.guests.clone_from(&guests);
            for guest in &mut event.guests {
                guest.me &= at == 0;
            }
        }
    }
    Ok(events)
}

fn read_events(text: &str, id: &str, calendar: &CalendarId) -> Result<Vec<Event>, Unreadable> {
    let Ok(Entry::ICalendar(file)) = ICalendar::parse(text).map(Entry::ICalendar) else {
        return Err(Unreadable::Format);
    };
    let reader = Reader { file: &file };
    let events = || {
        file.components
            .iter()
            .filter(|part| part.component_type == ICalendarComponentType::VEvent)
    };
    let cancelled = |part: &ICalendarComponent| part.status() == Some(&ICalendarStatus::Cancelled);
    let event = |id: String, details: Details| Event {
        id: EventId(id),
        calendar: calendar.clone(),
        details,
        repeat: None,
        exceptions: Vec::new(),
        // Changed, those asked to it would be written to.
        locked: events().any(|part| part.has_property(&ICalendarProperty::Attendee)),
        guests: Vec::new(),
    };
    let whole = events().find(|part| !part.has_property(&ICalendarProperty::RecurrenceId));
    let ones = events().filter(|part| part.has_property(&ICalendarProperty::RecurrenceId));

    let Some(whole) = whole else {
        // Asked to only some of a series: there's no rule to hang them on.
        let mut found = Vec::new();
        for (at, part) in ones.enumerate().filter(|(_, part)| !cancelled(part)) {
            let one = event(format!("{id}#{at}"), reader.details(part)?);
            found.push(Event {
                locked: true,
                ..one
            });
        }
        return Ok(found);
    };
    if cancelled(whole) {
        return Ok(Vec::new());
    }
    let details = reader.details(whole)?;
    let zone = match &details.when {
        When::Timed { zone, .. } => zone.clone(),
        When::AllDay { .. } => None,
    };
    let zone = zone.as_deref();
    let mut main = event(id.to_owned(), details);
    main.repeat = reader.repeat(whole, &main.details.when);
    // Changed, a rule that can't be followed would be broken.
    main.locked |= main.repeat.is_none() && whole.has_property(&ICalendarProperty::Rrule);
    if main.repeat.is_some() {
        for left_out in whole.properties(&ICalendarProperty::Exdate) {
            let times = reader.times(left_out);
            main.exceptions.extend(times.iter().map(|at| Exception {
                at: at.by(zone),
                instead: None,
            }));
        }
        for part in ones {
            let Some(at) = reader.time(part, &ICalendarProperty::RecurrenceId) else {
                continue;
            };
            let instead = match cancelled(part) {
                true => None,
                false => Some(reader.details(part)?),
            };
            let at = at.by(zone);
            main.exceptions.retain(|other| other.at != at);
            main.exceptions.push(Exception { at, instead });
        }
    }
    // Days added to a series are few, and as well off as events themselves.
    let start = main.details.when.start();
    let more = whole
        .properties(&ICalendarProperty::Rdate)
        .flat_map(|more| reader.times(more))
        .map(|at| at.by(zone))
        .filter(|at| *at != start)
        .map(|at| event(format!("{id}#{at}"), starting(&main.details, at)));
    let mut found: Vec<Event> = more.collect();
    main.exceptions.sort_by_key(|one| one.at);
    found.insert(0, main);
    let many = found.len() > 1;
    found.iter_mut().for_each(|one| one.locked |= many);
    Ok(found)
}

/// `details` as they are, but from `at`.
fn starting(details: &Details, at: DateTime) -> Details {
    let when = match &details.when {
        When::AllDay { first, last } => When::AllDay {
            first: at.date(),
            last: at.date().saturating_add(first.duration_until(*last)),
        },
        When::Timed { start, end, zone } => When::Timed {
            start: at,
            end: at.saturating_add(start.duration_until(*end)),
            zone: zone.clone(),
        },
    };
    Details {
        when,
        ..details.clone()
    }
}

struct Reader<'a> {
    file: &'a ICalendar,
}

impl Reader<'_> {
    /// The zone a time's written in, by a name the system has. A name it
    /// hasn't (Outlook's, or an app's own) is looked for in the file, which
    /// says what it means; failing that it's by the reader's clock.
    fn zone(&self, entry: &ICalendarEntry) -> Option<String> {
        let name = entry.tz_id()?;
        if TimeZone::get(name).is_ok() {
            return Some(name.to_owned());
        }
        let zone = self.file.build_tz_resolver().resolve(name);
        let zone = zone.filter(|zone| !matches!(zone, Tz::Floating))?;
        zone.name().map(|name| name.into_owned())
    }

    fn times(&self, entry: &ICalendarEntry) -> Vec<At> {
        let zone = self.zone(entry);
        let times = entry.values.iter().filter_map(|value| match value {
            ICalendarValue::PartialDateTime(time) => at(time, zone.clone()),
            _ => None,
        });
        times.collect()
    }

    fn time(&self, part: &ICalendarComponent, name: &ICalendarProperty) -> Option<At> {
        self.times(part.property(name)?).into_iter().next()
    }

    fn when(&self, part: &ICalendarComponent) -> Result<When, Unreadable> {
        let start = self.time(part, &ICalendarProperty::Dtstart);
        let start = start.ok_or(Unreadable::NoStart)?;
        let end = self.time(part, &ICalendarProperty::Dtend);
        let long = part.property(&ICalendarProperty::Duration);
        // No event is longer than this, and a span can't be told of much more.
        const LONGEST: i64 = 100 * 366 * 86_400;
        let long = long.and_then(|long| match long.values.first() {
            Some(ICalendarValue::Duration(long)) => Some(long.as_seconds().clamp(0, LONGEST)),
            _ => None,
        });
        Ok(match start {
            At::Day(first) => {
                // Written as the day after the last, or not at all for one.
                let after = match end {
                    Some(end) => end.by(None).date(),
                    None => first.saturating_add((long.unwrap_or(0) / 86_400).days()),
                };
                let last = after.saturating_sub(1.day()).max(first);
                When::AllDay { first, last }
            }
            At::Time(start, zone) => {
                let end = match end {
                    Some(end) => end.by(zone.as_deref()),
                    None => start.saturating_add(long.unwrap_or(0).seconds()),
                };
                // The clocks may go back during it.
                let end = end.max(start);
                When::Timed { start, end, zone }
            }
        })
    }

    fn details(&self, part: &ICalendarComponent) -> Result<Details, Unreadable> {
        let text = |name: &ICalendarProperty| {
            let entry = part.property(name);
            let text = entry.and_then(|entry| entry.values.first()?.as_text());
            text.unwrap_or_default().trim().to_owned()
        };
        let title = match text(&ICalendarProperty::Summary) {
            title if title.is_empty() => "No title".to_owned(),
            title => title,
        };
        let when = self.when(part)?;
        let all_day = matches!(when, When::AllDay { .. });
        Ok(Details {
            title,
            place: text(&ICalendarProperty::Location),
            notes: text(&ICalendarProperty::Description),
            alert: self.alert(part, all_day),
            tentative: part.status() == Some(&ICalendarStatus::Tentative),
            when,
        })
    }

    /// The first alert before it starts; there's a place for one here.
    fn alert(&self, part: &ICalendarComponent, all_day: bool) -> Option<Alert> {
        let alarms = part
            .component_ids
            .iter()
            .filter_map(|id| self.file.component_by_id(*id))
            .filter(|part| part.component_type == ICalendarComponentType::VAlarm);
        let before = alarms.filter_map(|alarm| {
            let action = alarm.property(&ICalendarProperty::Action);
            match action.and_then(|action| action.values.first()) {
                Some(ICalendarValue::Action(ICalendarAction::Display | ICalendarAction::Audio)) => {
                }
                _ => return None,
            }
            // At a time of its own, or after it's begun, isn't one of ours.
            match alarm
                .property(&ICalendarProperty::Trigger)?
                .values
                .first()?
            {
                ICalendarValue::Duration(from) => {
                    let before = -from.as_seconds() / 60 + if all_day { MORNING } else { 0 };
                    u32::try_from(before).ok()
                }
                _ => None,
            }
        });
        let minutes_before = before.min()?;
        Some(Alert { minutes_before })
    }

    /// When it ends is said by the day: the last it can be on, in place of a
    /// time that day which for one that's on it once a day comes to the same.
    fn repeat(&self, part: &ICalendarComponent, when: &When) -> Option<Repeat> {
        let rule = part.property(&ICalendarProperty::Rrule)?;
        let Some(ICalendarValue::RecurrenceRule(rule)) = rule.values.first() else {
            return None;
        };
        // Shown the first time rather than not at all.
        let rule = Repeat::new(&rule.to_string())
            .inspect_err(|error| log::warn!("{error}"))
            .ok()?;
        let often = ["HOURLY", "MINUTELY", "SECONDLY", "BYHOUR", "BYMINUTE"];
        if often.iter().any(|part| rule.rule().contains(part)) {
            return Some(rule);
        }
        let Some(until) = rule.until().and_then(|until| by_clock(until, when)) else {
            return Some(rule);
        };
        let day = match until.time() < when.start().time() {
            true => until.date().saturating_sub(1.day()),
            false => until.date(),
        };
        Some(rule.ending(&day.strftime("%Y%m%d").to_string()))
    }
}

/// A rule's `UNTIL` that's a time, by the clock `when` goes by.
fn by_clock(until: &str, when: &When) -> Option<DateTime> {
    let time = |text| DateTime::strptime("%Y%m%dT%H%M%S", text).ok();
    match (until.strip_suffix('Z'), when) {
        (
            Some(utc),
            When::Timed {
                zone: Some(zone), ..
            },
        ) => moved(time(utc)?, "UTC", zone),
        (Some(utc), _) => time(utc),
        (None, _) => time(until),
    }
}

/// Which of a series each event in `text` is, by the series' own clock: none
/// for the series itself.
pub(crate) fn which(text: &str) -> Vec<Option<DateTime>> {
    let Ok(file) = ICalendar::parse(text) else {
        return Vec::new();
    };
    let reader = Reader { file: &file };
    let events: Vec<_> = file
        .components
        .iter()
        .filter(|part| part.component_type == ICalendarComponentType::VEvent)
        .collect();
    let whole = events
        .iter()
        .find(|part| !part.has_property(&ICalendarProperty::RecurrenceId));
    let zone = whole.and_then(|whole| match reader.when(whole) {
        Ok(When::Timed { zone, .. }) => zone,
        _ => None,
    });
    let which = |part: &&ICalendarComponent| {
        let at = reader.time(part, &ICalendarProperty::RecurrenceId)?;
        Some(at.by(zone.as_deref()))
    };
    events.iter().map(which).collect()
}

fn at(time: &PartialDateTime, zone: Option<String>) -> Option<At> {
    let day = Date::new(
        i16::try_from(time.year?).ok()?,
        i8::try_from(time.month?).ok()?,
        i8::try_from(time.day?).ok()?,
    );
    let day = day.ok()?;
    let Some(hour) = time.hour else {
        return Some(At::Day(day));
    };
    let part = |part: Option<u8>| part.unwrap_or(0) as i8;
    // Sixty seconds past is written for a leap second.
    let (hour, minute, second) = (hour as i8, part(time.minute), part(time.second).min(59));
    let time_of_day = jiff::civil::Time::new(hour, minute, second, 0).ok()?;
    let utc = time.tz_hour.is_some();
    let zone = if utc { Some("UTC".to_owned()) } else { zone };
    Some(At::Time(day.to_datetime(time_of_day), zone))
}

#[cfg(test)]
mod tests {
    use super::*;
    use henday_core::{Shown, occurrences};

    fn file(events: &str) -> String {
        format!("BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:-//Test//EN\n{events}END:VCALENDAR\n")
            .replace('\n', "\r\n")
    }

    fn all(events: &str) -> Vec<Event> {
        read(&file(events), "id", &CalendarId("home".into())).expect("it's read")
    }

    fn one(events: &str) -> Event {
        let mut all = all(events);
        assert_eq!(all.len(), 1);
        all.remove(0)
    }

    fn date(year: i16, month: i8, day: i8) -> Date {
        Date::constant(year, month, day)
    }

    /// When it happens in a month, by a clock in London.
    fn starts(event: &Event, year: i16, month: i8) -> Vec<String> {
        let first = date(year, month, 1);
        let here = TimeZone::get("Europe/London").unwrap();
        occurrences(event, first, first.last_of_month(), &here)
            .into_iter()
            .map(|one| match one.shown {
                Shown::AllDay { first, .. } => first.strftime("%-d").to_string(),
                Shown::Timed { start, .. } => start.strftime("%-d %H:%M").to_string(),
            })
            .collect()
    }

    #[test]
    fn an_event_as_apple_writes_one() {
        let event = one("BEGIN:VEVENT\nUID:1\nDTSTAMP:20261201T000000Z\n\
             DTSTART;TZID=America/New_York:20261222T093000\n\
             DTEND;TZID=America/New_York:20261222T113000\n\
             SUMMARY:Design critique\\, part 2\nLOCATION:Studio\\n1 High Street\n\
             DESCRIPTION:Bring the flows.\\nSam \n first.\nSTATUS:TENTATIVE\n\
             BEGIN:VALARM\nACTION:DISPLAY\nTRIGGER:-PT10M\nEND:VALARM\n\
             BEGIN:VALARM\nACTION:NONE\nTRIGGER;VALUE=DATE-TIME:19760401T005545Z\nEND:VALARM\n\
             END:VEVENT\n");
        let day = date(2026, 12, 22);
        let zone = Some("America/New_York".to_owned());
        let (start, end) = (day.at(9, 30, 0, 0), day.at(11, 30, 0, 0));
        let expected = Details {
            title: "Design critique, part 2".into(),
            when: When::Timed { start, end, zone },
            place: "Studio\n1 High Street".into(),
            notes: "Bring the flows.\nSam first.".into(),
            alert: Some(Alert { minutes_before: 10 }),
            tentative: true,
        };
        assert_eq!(event.details, expected);
        assert_eq!(event.repeat, None);
    }

    #[test]
    fn whole_days_end_the_day_before_its_written() {
        let days = |lines: &str| one(&format!("BEGIN:VEVENT\nUID:1\n{lines}END:VEVENT\n")).details;
        let whole = |first, last| When::AllDay {
            first: date(2026, 12, first),
            last: date(2026, 12, last),
        };
        let start = "DTSTART;VALUE=DATE:20261224\n";
        assert_eq!(days(start).when, whole(24, 24));
        let trip = days(&format!("{start}DTEND;VALUE=DATE:20261227\n"));
        assert_eq!(trip.when, whole(24, 26));
        assert_eq!(days(&format!("{start}DURATION:P2D\n")).when, whole(24, 25));
        // Longer than a span can be told of, it's still read.
        let endless = days(&format!("{start}DURATION:P4000000W\n"));
        assert!(matches!(endless.when, When::AllDay { first, .. } if first == date(2026, 12, 24)));
        // Nine the day before, as Apple says it: a day before nine that day.
        let alarm = "BEGIN:VALARM\nACTION:AUDIO\nTRIGGER:-PT15H\nEND:VALARM\n";
        let day = days(&format!("{start}{alarm}"));
        assert_eq!(
            day.alert,
            Some(Alert {
                minutes_before: 24 * 60
            })
        );
        assert_eq!(day.title, "No title");
    }

    #[test]
    fn a_series_with_one_moved_one_left_out_and_one_called_off() {
        let event = one(
            "BEGIN:VEVENT\nUID:1\nDTSTART;TZID=Europe/London:20261005T090000\n\
             DURATION:PT30M\nRRULE:FREQ=WEEKLY;UNTIL=20261102T090000Z\nSUMMARY:Stand-up\n\
             EXDATE;TZID=Europe/London:20261012T090000\nEND:VEVENT\n\
             BEGIN:VEVENT\nUID:1\nRECURRENCE-ID:20261019T080000Z\n\
             DTSTART;TZID=Europe/London:20261020T100000\nDTEND;TZID=Europe/London:20261020T103000\n\
             SUMMARY:Stand-up\\, a day late\nEND:VEVENT\n\
             BEGIN:VEVENT\nUID:1\nRECURRENCE-ID;TZID=Europe/London:20261026T090000\n\
             DTSTART;TZID=Europe/London:20261026T090000\nSTATUS:CANCELLED\nEND:VEVENT\n",
        );
        assert_eq!(starts(&event, 2026, 10), ["5 09:00", "20 10:00"]);
        // Nine there still, once the clocks have gone back.
        assert_eq!(starts(&event, 2026, 11), ["2 09:00"]);
    }

    #[test]
    fn zones_by_other_names_are_looked_up_in_the_file() {
        let event = one("BEGIN:VTIMEZONE\nTZID:Office\nX-LIC-LOCATION:Asia/Tokyo\n\
             BEGIN:STANDARD\nDTSTART:19700101T000000\nTZOFFSETFROM:+0900\nTZOFFSETTO:+0900\n\
             END:STANDARD\nEND:VTIMEZONE\n\
             BEGIN:VEVENT\nUID:1\nDTSTART;TZID=Office:20261222T180000\n\
             DTEND:20261222T100000Z\nEND:VEVENT\n");
        let day = date(2026, 12, 22);
        let zone = Some("Asia/Tokyo".to_owned());
        let (start, end) = (day.at(18, 0, 0, 0), day.at(19, 0, 0, 0));
        assert_eq!(event.details.when, When::Timed { start, end, zone });
        // One nothing knows is that time wherever it's read.
        let lost = one("BEGIN:VEVENT\nUID:1\nDTSTART;TZID=Nowhere:20261222T180000\nEND:VEVENT\n");
        assert!(matches!(lost.details.when, When::Timed { zone: None, .. }));
    }

    #[test]
    fn some_of_somebodys_series_are_events_themselves() {
        let events = all("BEGIN:VEVENT\nUID:1\nRECURRENCE-ID:20261207T100000Z\n\
             DTSTART:20261207T100000Z\nDTEND:20261207T110000Z\nSUMMARY:Guest\nEND:VEVENT\n\
             BEGIN:VEVENT\nUID:1\nRECURRENCE-ID:20261214T100000Z\n\
             DTSTART:20261214T100000Z\nDTEND:20261214T110000Z\nSUMMARY:Guest\nEND:VEVENT\n");
        assert_eq!(events.len(), 2);
        assert_ne!(events[0].id, events[1].id);
        assert!(events.iter().all(|event| event.repeat.is_none()));
    }

    #[test]
    fn days_added_to_a_series_are_there_too() {
        let events = all("BEGIN:VEVENT\nUID:1\nDTSTART;VALUE=DATE:20261201\n\
             DTEND;VALUE=DATE:20261203\nRDATE;VALUE=DATE:20261210,20261220\nEND:VEVENT\n");
        let days = events.iter().flat_map(|event| starts(event, 2026, 12));
        assert_eq!(days.collect::<Vec<_>>(), ["1", "10", "20"]);
    }

    #[test]
    fn whats_no_event_is_said_and_whats_called_off_is_gone() {
        let calendar = CalendarId("home".into());
        assert_eq!(read("Dear diary", "id", &calendar), Err(Unreadable::Format));
        let lost = file("BEGIN:VEVENT\nUID:1\nSUMMARY:Some time\nEND:VEVENT\n");
        assert_eq!(read(&lost, "id", &calendar), Err(Unreadable::NoStart));
        let off = "BEGIN:VEVENT\nUID:1\nDTSTART:20261207T100000Z\nSTATUS:CANCELLED\nEND:VEVENT\n";
        assert!(all(off).is_empty());
    }
}
