//! Saying that an event is coming, as a notification: from the desktop only while the app
//! is open. iOS is given the next ones ahead, and shows them with the app closed too.

use crate::entries::Entry;
#[cfg(target_os = "ios")]
use jiff::tz::TimeZone;
use skaera::widgets::calendar::DateTime;
use skaera::widgets::{CalendarClock, EventTime};

/// What's said of an event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reminder {
    pub id: String,
    pub title: String,
    pub words: String,
    /// When it's to be said. Only iOS is told ahead.
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    pub at: DateTime,
}

/// Those that fall after `since`, up to `now`.
pub fn due<'a>(
    entries: impl Iterator<Item = &'a Entry>,
    clock: CalendarClock,
    since: DateTime,
    now: DateTime,
) -> Vec<Reminder> {
    let due = entries.filter_map(|entry| {
        let before = jiff::Span::new().minutes(entry.alert?.minutes_before);
        let (starts, when) = match entry.time {
            EventTime::Timed { start, .. } => (start, format!("At {}", clock.words(start.time()))),
            // Whole days count from the morning, not from midnight.
            EventTime::AllDay { first, .. } => (
                first.at(9, 0, 0, 0),
                first.strftime("All day %A, %B %-d").to_string(),
            ),
        };
        let at = starts.saturating_sub(before);
        (at > since && at <= now).then(|| Reminder {
            id: format!("event-{}", entry.id),
            at,
            title: entry.title.to_string(),
            words: match entry.place.is_empty() {
                true => when,
                false => format!("{when}, {}", entry.place),
            },
        })
    });
    due.collect()
}

/// Shows them. A desktop that can't is no reason to stop.
#[cfg(target_os = "linux")]
pub async fn show(reminders: Vec<Reminder>) {
    for Reminder {
        id, title, words, ..
    } in &reminders
    {
        if let Err(error) = skaera::portal::notify(id, title, words).await {
            log::warn!("Couldn’t show a reminder: {error}");
        }
    }
}

/// Has iOS show them as they come, in place of all it was given before.
#[cfg(target_os = "ios")]
pub fn set_ahead(mut reminders: Vec<Reminder>, zone: &TimeZone) {
    use jiff::Timestamp;
    use skaera::ios::notices::{self, Notice};
    use std::cell::RefCell;
    use std::time::Duration;

    /// As many as iOS keeps.
    const MOST: usize = 64;
    thread_local! {
        /// What it has, and by the clocks of where. Not known as the app opens: it may
        /// still have some from the last time.
        static SET: RefCell<Option<(TimeZone, Vec<Reminder>)>> = const { RefCell::new(None) };
    }
    reminders.sort_by(|a, b| a.at.cmp(&b.at));
    reminders.truncate(MOST);
    let set = Some((zone.clone(), reminders));
    if SET.with_borrow(|before| *before == set) {
        return;
    }
    let reminders = set.iter().flat_map(|(_, reminders)| reminders);
    // Asked the first time there's one to show, and not as the app is first opened.
    if reminders.clone().next().is_some() {
        notices::ask();
    }
    notices::take_back_all();
    let now = Timestamp::now();
    for Reminder {
        id,
        title,
        words,
        at,
    } in reminders
    {
        // As time passes, and not by the clock, which may be put forward before then.
        let Ok(at) = zone.to_timestamp(*at) else {
            continue;
        };
        let after = Duration::try_from(at.duration_since(now)).unwrap_or(Duration::ZERO);
        notices::show(&Notice {
            id: id.clone(),
            title: title.clone(),
            body: words.clone(),
            after,
        });
    }
    SET.set(set);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entries::tests::entry;
    use henday_core::Alert;
    use skaera::widgets::calendar::Date;

    #[test]
    fn each_is_said_once_as_its_time_comes() {
        let day = Date::constant(2026, 12, 21);
        let start = day.at(10, 0, 0, 0);
        let mut one = entry("Dentist", EventTime::Timed { start, end: start });
        one.alert = Some(Alert { minutes_before: 10 });
        one.place = "High Street".into();
        let mut quiet = one.clone();
        quiet.alert = None;
        let mut days = entry(
            "Leave",
            EventTime::AllDay {
                first: day,
                last: day,
            },
        );
        days.alert = Some(Alert { minutes_before: 0 });
        let all = [one, quiet, days];
        let at = |hour, minute| day.at(hour, minute, 0, 0);
        let said = |since, now| {
            let due = due(all.iter(), CalendarClock::default(), since, now);
            due.into_iter()
                .map(|reminder| reminder.words)
                .collect::<Vec<_>>()
        };
        assert_eq!(said(at(9, 49), at(9, 50)), ["At 10:00, High Street"]);
        assert!(said(at(9, 50), at(9, 51)).is_empty());
        assert_eq!(said(at(8, 59), at(9, 0)), ["All day Monday, December 21"]);
    }
}
