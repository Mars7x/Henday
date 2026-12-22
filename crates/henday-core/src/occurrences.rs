//! When events happen, for a reader in one place: series worked out, and
//! times brought to the reader's zone.

use crate::{Details, Event, EventId, When};
use jiff::ToSpan;
use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;

/// When one is, by the reader's clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    AllDay { first: Date, last: Date },
    Timed { start: DateTime, end: DateTime },
}

impl Shown {
    /// The days it's on. One ending at midnight isn't on the day after.
    pub fn days(&self) -> (Date, Date) {
        match *self {
            Shown::AllDay { first, last } => (first, last.max(first)),
            Shown::Timed { start, end } if end > start && end.time() == Time::midnight() => {
                (start.date(), end.date().saturating_sub(1.day()))
            }
            Shown::Timed { start, end } => (start.date(), end.date().max(start.date())),
        }
    }
}

/// An event happening once: all of one that doesn't repeat, or one of a
/// series.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Occurrence {
    pub event: EventId,
    /// Which of the series: when its rule has it start, by its own clock.
    pub at: DateTime,
    /// As it is this time, its times still in its own zone.
    pub details: Details,
    pub shown: Shown,
}

/// Each time `event` is on a day from `from` to `to`, both included, for a
/// reader in `here`. In order of when the rule has them.
pub fn occurrences(event: &Event, from: Date, to: Date, here: &TimeZone) -> Vec<Occurrence> {
    let first = &event.details.when;
    let zone = first.zone(here);
    let starts = match &event.repeat {
        None => vec![first.start()],
        Some(repeat) => {
            // Any that could reach these days: as long as it lasts before
            // them, and a day either way for the zones.
            let (start, end) = shown(first, here).days();
            let lasts = start.until(end).map_or(0, |span| span.get_days());
            let from = from.saturating_sub((lasts + 2).days()).at(0, 0, 0, 0);
            let to = to.saturating_add(2.days()).at(0, 0, 0, 0);
            repeat.between(first.start(), &zone, from, to)
        }
    };
    let excepted = |at: &DateTime| event.exceptions.iter().any(|other| other.at == *at);
    let ruled = starts.into_iter().filter(|at| !excepted(at)).map(|at| {
        let mut details = event.details.clone();
        details.when = moved(first, at, here);
        (at, details)
    });
    // One that was moved may be far from where the rule had it.
    let changed = event.exceptions.iter();
    let changed = changed.filter_map(|other| Some((other.at, other.instead.clone()?)));
    let mut all: Vec<Occurrence> = ruled
        .chain(changed)
        .map(|(at, details)| Occurrence {
            event: event.id.clone(),
            at,
            shown: shown(&details.when, here),
            details,
        })
        .filter(|one| {
            let (first, last) = one.shown.days();
            first <= to && last >= from
        })
        .collect();
    all.sort_by_key(|one| one.at);
    all
}

/// `when` brought to the reader's clock.
pub(crate) fn shown(when: &When, here: &TimeZone) -> Shown {
    match when {
        When::AllDay { first, last } => Shown::AllDay {
            first: *first,
            last: (*last).max(*first),
        },
        When::Timed { start, end, .. } => {
            let zone = when.zone(here);
            // A time the clocks skip is taken as long after they changed as
            // it would have been, as RFC 5545 has it.
            let local = |at: DateTime| match at.to_zoned_datetime(zone.clone()) {
                Ok(at) => at.with_time_zone(here.clone()).datetime(),
                Err(_) => at,
            };
            let start = local(*start);
            Shown::Timed {
                start,
                end: local(*end).max(start),
            }
        }
    }
}

/// `when` starting at `at` instead, and lasting as long: as many whole days,
/// or as much time as really passes, though the clocks change in it.
pub(crate) fn moved(when: &When, at: DateTime, here: &TimeZone) -> When {
    match when {
        When::AllDay { first, last } => {
            let lasts = first.until(*last).unwrap_or_default();
            When::AllDay {
                first: at.date(),
                last: at.date().saturating_add(lasts),
            }
        }
        When::Timed { start, end, zone } => {
            let clock = when.zone(here);
            let real = || {
                let (from, to) = (
                    start.to_zoned_datetime(clock.clone()),
                    end.to_zoned_datetime(clock.clone()),
                );
                let lasts = from.ok()?.duration_until(&to.ok()?);
                let ends = at
                    .to_zoned_datetime(clock.clone())
                    .ok()?
                    .checked_add(lasts)
                    .ok()?;
                Some(ends.datetime())
            };
            let same = || at.saturating_add(start.duration_until(*end));
            When::Timed {
                start: at,
                end: real().unwrap_or_else(same),
                zone: zone.clone(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CalendarId, Exception, Often, Repeat};

    fn date(year: i16, month: i8, day: i8) -> Date {
        Date::constant(year, month, day)
    }

    fn zone(name: &str) -> TimeZone {
        TimeZone::get(name).expect(name)
    }

    fn event(when: When, rule: Option<&str>) -> Event {
        Event {
            id: EventId("one".into()),
            calendar: CalendarId("home".into()),
            details: Details {
                title: "One".into(),
                when,
                place: String::new(),
                notes: String::new(),
                alert: None,
                tentative: false,
            },
            repeat: rule.map(|rule| Repeat::new(rule).expect(rule)),
            exceptions: Vec::new(),
            locked: false,
            guests: Vec::new(),
        }
    }

    fn timed(start: DateTime, end: DateTime, zone: &str) -> When {
        let zone = (!zone.is_empty()).then(|| zone.to_owned());
        When::Timed { start, end, zone }
    }

    fn starts(event: &Event, from: Date, to: Date, here: &TimeZone) -> Vec<String> {
        let all = occurrences(event, from, to, here).into_iter();
        let start = |shown| match shown {
            Shown::Timed { start, .. } => start.strftime("%-d %b %H:%M").to_string(),
            Shown::AllDay { first, .. } => first.strftime("%-d %b").to_string(),
        };
        all.map(|one| start(one.shown)).collect()
    }

    /// London's clocks go forward on 28 March 2027, and New York's went on
    /// the 14th: a London nine o'clock stays nine there, and is five hours
    /// earlier in New York but for the fortnight between.
    #[test]
    fn a_series_keeps_its_own_clocks_time_across_changes() {
        let nine = date(2027, 3, 8).at(9, 0, 0, 0);
        let ten = date(2027, 3, 8).at(10, 0, 0, 0);
        let weekly = event(timed(nine, ten, "Europe/London"), Some("FREQ=WEEKLY"));
        let (from, to) = (date(2027, 3, 1), date(2027, 4, 6));
        assert_eq!(
            starts(&weekly, from, to, &zone("Europe/London")),
            [
                "8 Mar 09:00",
                "15 Mar 09:00",
                "22 Mar 09:00",
                "29 Mar 09:00",
                "5 Apr 09:00"
            ]
        );
        assert_eq!(
            starts(&weekly, from, to, &zone("America/New_York")),
            [
                "8 Mar 04:00",
                "15 Mar 05:00",
                "22 Mar 05:00",
                "29 Mar 04:00",
                "5 Apr 04:00"
            ]
        );
    }

    #[test]
    fn a_night_the_clocks_change_in_lasts_as_long_as_the_others() {
        let start = date(2027, 3, 26).at(23, 0, 0, 0);
        let end = date(2027, 3, 27).at(7, 0, 0, 0);
        let shift = event(timed(start, end, "Europe/London"), Some("FREQ=DAILY"));
        let here = zone("Europe/London");
        let nights = occurrences(&shift, date(2027, 3, 27), date(2027, 3, 27), &here);
        // Friday's, and Saturday's that ends eight real hours on: at eight.
        let Shown::Timed { end, .. } = nights[1].shown else {
            panic!("{nights:?}");
        };
        assert_eq!(nights.len(), 2);
        assert_eq!(end, date(2027, 3, 28).at(8, 0, 0, 0));
    }

    #[test]
    fn a_time_the_clocks_skip_is_as_long_after_the_change() {
        let start = date(2027, 3, 27).at(1, 30, 0, 0);
        let end = date(2027, 3, 27).at(2, 0, 0, 0);
        let daily = event(timed(start, end, "Europe/London"), Some("FREQ=DAILY"));
        let here = zone("Europe/London");
        assert_eq!(
            starts(&daily, date(2027, 3, 27), date(2027, 3, 29), &here),
            ["27 Mar 01:30", "28 Mar 02:30", "29 Mar 01:30"]
        );
    }

    #[test]
    fn whole_days_are_the_same_dates_everywhere_and_floating_times_too() {
        let (first, last) = (date(2026, 12, 24), date(2026, 12, 26));
        let days = event(When::AllDay { first, last }, None);
        let call = event(timed(first.at(9, 0, 0, 0), first.at(10, 0, 0, 0), ""), None);
        for here in ["Pacific/Auckland", "Pacific/Honolulu"] {
            let here = zone(here);
            assert_eq!(starts(&days, first, last, &here), ["24 Dec"]);
            assert_eq!(starts(&call, first, last, &here), ["24 Dec 09:00"]);
            // From the middle of it, and not from the day after.
            assert_eq!(starts(&days, last, last, &here).len(), 1);
            assert!(starts(&days, date(2026, 12, 27), date(2026, 12, 28), &here).is_empty());
        }
    }

    #[test]
    fn a_zone_can_put_it_on_another_day() {
        let start = date(2026, 12, 21).at(20, 0, 0, 0);
        let end = date(2026, 12, 21).at(21, 0, 0, 0);
        let weekly = event(timed(start, end, "America/New_York"), Some("FREQ=WEEKLY"));
        let here = zone("Asia/Tokyo");
        let tuesday = date(2026, 12, 29);
        assert_eq!(starts(&weekly, tuesday, tuesday, &here), ["29 Dec 10:00"]);
        assert!(starts(&weekly, date(2026, 12, 28), date(2026, 12, 28), &here).is_empty());
    }

    #[test]
    fn rules_end_when_they_say() {
        let here = zone("Europe/London");
        let nine = |day| date(2026, 7, day).at(9, 0, 0, 0);
        let count = |rule: &str| {
            let when = timed(nine(1), date(2026, 7, 1).at(10, 0, 0, 0), "Europe/London");
            starts(
                &event(when, Some(rule)),
                date(2026, 7, 1),
                date(2026, 8, 1),
                &here,
            )
            .len()
        };
        assert_eq!(count("FREQ=DAILY;COUNT=3"), 3);
        // The day it ends counts, and so does the very moment. British
        // Summer Time makes nine o'clock eight in UTC.
        assert_eq!(count("FREQ=DAILY;UNTIL=20260703"), 3);
        assert_eq!(count("FREQ=DAILY;UNTIL=20260703T080000Z"), 3);
        assert_eq!(count("FREQ=DAILY;UNTIL=20260703T075959Z"), 2);
        assert_eq!(count("FREQ=DAILY;UNTIL=20260703T090000"), 3);
    }

    #[test]
    fn months_without_the_day_are_left_out() {
        let first = date(2027, 1, 31);
        let when = When::AllDay { first, last: first };
        let monthly = event(when, Some(Repeat::often(Often::Monthly, None).rule()));
        let here = TimeZone::UTC;
        assert_eq!(
            starts(&monthly, first, date(2027, 6, 1), &here),
            ["31 Jan", "31 Mar", "31 May"]
        );
        let last_friday = event(
            When::AllDay {
                first: date(2027, 1, 29),
                last: date(2027, 1, 29),
            },
            Some("FREQ=MONTHLY;BYDAY=-1FR"),
        );
        assert_eq!(
            starts(&last_friday, first, date(2027, 4, 1), &here),
            ["26 Feb", "26 Mar"]
        );
    }

    #[test]
    fn exceptions_are_moved_or_missing_and_seen_where_they_went() {
        let first = date(2026, 12, 1);
        let mut daily = event(
            When::AllDay { first, last: first },
            Some("FREQ=DAILY;COUNT=5"),
        );
        let midnight = |day| date(2026, 12, day).at(0, 0, 0, 0);
        let mut elsewhere = daily.details.clone();
        let day = date(2026, 12, 20);
        elsewhere.when = When::AllDay {
            first: day,
            last: day,
        };
        daily.exceptions = vec![
            Exception {
                at: midnight(2),
                instead: None,
            },
            Exception {
                at: midnight(3),
                instead: Some(elsewhere),
            },
        ];
        let here = TimeZone::UTC;
        assert_eq!(
            starts(&daily, first, date(2026, 12, 31), &here),
            ["1 Dec", "20 Dec", "4 Dec", "5 Dec"]
        );
        let moved = occurrences(&daily, day, day, &here);
        assert_eq!(moved.len(), 1);
        assert_eq!(moved[0].at, midnight(3));
        assert!(starts(&daily, date(2026, 12, 2), date(2026, 12, 3), &here).is_empty());
    }

    #[test]
    fn a_series_long_begun_is_still_found() {
        let first = date(1990, 1, 1);
        let daily = event(When::AllDay { first, last: first }, Some("FREQ=DAILY"));
        let day = date(2026, 12, 21);
        assert_eq!(starts(&daily, day, day, &TimeZone::UTC), ["21 Dec"]);
    }

    #[test]
    fn one_until_midnight_isnt_on_the_day_after() {
        let day = date(2026, 12, 31);
        let timed = |end| Shown::Timed {
            start: day.at(20, 0, 0, 0),
            end,
        };
        let midnight = date(2027, 1, 1).at(0, 0, 0, 0);
        assert_eq!(timed(midnight).days(), (day, day));
        assert_eq!(
            timed(midnight.saturating_add(1.minute())).days(),
            (day, date(2027, 1, 1))
        );
        // One with no length is where it is.
        let instant = Shown::Timed {
            start: midnight,
            end: midnight,
        };
        assert_eq!(instant.days(), (date(2027, 1, 1), date(2027, 1, 1)));
    }
}
