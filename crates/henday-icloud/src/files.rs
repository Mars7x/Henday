//! Whole calendars as one file (`.ics`), to and from other apps.

use crate::read::read;
use crate::write::{self, Held, Part, Unwritable, value};
use crate::{Unreadable, zone};
use henday_core::{CalendarId, Event, When};
use jiff::Timestamp;
use std::collections::{BTreeMap, HashMap};

/// The events in the file `text`. Guests are left out: they're not asked by
/// whoever only has the file.
pub fn import(text: &str) -> Result<Vec<Event>, Unreadable> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    // A series and those of it that were changed go together, by their UID.
    let (mut zones, mut order) = (Vec::new(), Vec::<Part>::new());
    let mut places: HashMap<String, usize> = HashMap::new();
    let mut calendars = Part::parse_all(text).map_err(|Unwritable| Unreadable::Format)?;
    for part in calendars
        .iter_mut()
        .flat_map(|calendar| calendar.holds.drain(..))
    {
        let Held::Part(mut part) = part else {
            continue;
        };
        match part.name.as_str() {
            "VTIMEZONE" => zones.push(part),
            "VEVENT" => {
                part.drop("ATTENDEE");
                part.drop("ORGANIZER");
                let uid = part.line("UID").map(|line| value(line).to_owned());
                let new = || order.len();
                let at = match uid {
                    Some(uid) => *places.entry(uid).or_insert_with(new),
                    None => new(),
                };
                if at == order.len() {
                    order.push(Part::new("VCALENDAR", &["VERSION:2.0"]));
                }
                order[at].holds.push(Held::Part(part));
            }
            _ => {}
        }
    }
    let nowhere = CalendarId(String::new());
    let mut found = Vec::new();
    for mut one in order {
        let text = one.text();
        // Only the zones it's in: there may be many of both.
        let named = zones.iter().filter(|zone| {
            let name = zone.line("TZID").map(value);
            name.is_some_and(|name| text.replace("\r\n ", "").contains(name))
        });
        let named: Vec<_> = named.cloned().map(Held::Part).collect();
        one.holds.splice(1..1, named);
        match read(&one.text(), "", &nowhere) {
            Ok(events) => found.extend(events),
            // One bad event is no reason to go without the others.
            Err(why) => log::warn!("An event was left out: {why}"),
        }
    }
    Ok(found)
}

/// A file of `events`, called `name`, and how many there was no writing.
pub fn export<'a>(name: &str, events: impl Iterator<Item = &'a Event>) -> (String, usize) {
    let at = Timestamp::now();
    let (mut parts, mut left_out) = (Vec::new(), 0);
    // Each zone from the first there's need of it.
    let mut zones = BTreeMap::new();
    for event in events {
        let id = event.id.0.rsplit('/').next().unwrap_or_default();
        let uid = id.replace(".ics", "").replace('#', "-");
        let file = write::create(event, &uid, None, at).and_then(|text| Part::parse(&text));
        let Ok(file) = file else {
            left_out += 1;
            continue;
        };
        parts.extend(
            file.holds
                .into_iter()
                .filter(|held| matches!(held, Held::Part(part) if part.name == "VEVENT")),
        );
        let others = event
            .exceptions
            .iter()
            .filter_map(|one| one.instead.as_ref());
        for details in others.chain([&event.details]) {
            if let When::Timed {
                start,
                zone: Some(zone),
                ..
            } = &details.when
                && !write::is_utc(zone)
            {
                let first = zones.entry(zone.clone()).or_insert(*start);
                *first = (*first).min(*start);
            }
        }
    }
    let mut file = write::empty();
    file.holds
        .push(Held::Line(format!("X-WR-CALNAME:{}", write::escaped(name))));
    for (zone, first) in &zones {
        let text = zone::describe(zone, *first).unwrap_or_default();
        let holder = Part::parse(&format!("BEGIN:VCALENDAR\n{text}END:VCALENDAR\n"));
        file.holds
            .extend(holder.into_iter().flat_map(|holder| holder.holds));
    }
    file.holds.extend(parts);
    (file.text(), left_out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "\u{feff}BEGIN:VCALENDAR\nVERSION:2.0\nMETHOD:REQUEST\n\
        BEGIN:VTIMEZONE\nTZID:Lisbon time\nBEGIN:STANDARD\nDTSTART:19700101T000000\n\
        TZOFFSETFROM:+0000\nTZOFFSETTO:+0000\nEND:STANDARD\nEND:VTIMEZONE\n\
        BEGIN:VEVENT\nUID:a\nSUMMARY:Class\nDTSTART;TZID=Europe/Lisbon:20270111T082000\n\
        DTEND;TZID=Europe/Lisbon:20270111T110500\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE\n\
        EXDATE;TZID=Europe/Lisbon:20270113T082000\nATTENDEE:mailto:sam@example.com\nEND:VEVENT\n\
        BEGIN:VEVENT\nUID:b\nSUMMARY:Hotel\\, Mira\nDTSTART;VALUE=DATE:20270111\n\
        DTEND;VALUE=DATE:20270115\nEND:VEVENT\n\
        BEGIN:VEVENT\nUID:c\nSUMMARY:No start\nEND:VEVENT\n\
        BEGIN:VTODO\nUID:d\nEND:VTODO\n\
        BEGIN:VEVENT\nUID:a\nRECURRENCE-ID;TZID=Europe/Lisbon:20270118T082000\nSUMMARY:Exam\n\
        DTSTART;TZID=Europe/Lisbon:20270118T100000\nDTEND;TZID=Europe/Lisbon:20270118T120000\n\
        END:VEVENT\nEND:VCALENDAR\n";

    #[test]
    fn a_file_of_several_is_read_and_comes_back_the_same_once_written() {
        let events = import(FILE).unwrap();
        let titles: Vec<_> = events.iter().map(|one| &*one.details.title).collect();
        assert_eq!(titles, ["Class", "Hotel, Mira"]);
        assert_eq!(events[0].exceptions.len(), 2);
        assert!(!events[0].locked && events[0].guests.is_empty());

        let named = events.iter().cloned().zip(["x/one.ics", "x/two.ics"]);
        let named: Vec<_> = named
            .map(|(event, id)| Event {
                id: henday_core::EventId(id.into()),
                ..event
            })
            .collect();
        let (text, left_out) = export("Trips, 2027", named.iter());
        assert_eq!(left_out, 0);
        assert!(text.contains("X-WR-CALNAME:Trips\\, 2027\r\n"));
        assert_eq!(text.matches("BEGIN:VTIMEZONE").count(), 1);
        assert!(text.contains("UID:one\r\n"));
        assert_eq!(import(&text).unwrap(), events);
    }

    #[test]
    fn what_isnt_a_calendar_is_said_and_an_empty_one_is_empty() {
        for text in [
            "",
            "hello",
            "BEGIN:VCARD\nEND:VCARD\n",
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\n",
        ] {
            assert_eq!(import(text), Err(Unreadable::Format), "{text}");
        }
        assert_eq!(import("BEGIN:VCALENDAR\nEND:VCALENDAR\n"), Ok(Vec::new()));
        let (text, _) = export("Nothing", [].into_iter());
        assert_eq!(import(&text), Ok(Vec::new()));
    }
}
