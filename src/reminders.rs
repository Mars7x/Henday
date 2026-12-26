//! Saying that an event is coming, as a notification from the desktop: only
//! while the app is open.

use crate::entries::Entry;
use skaera::widgets::calendar::DateTime;
use skaera::widgets::{CalendarClock, EventTime};

/// What's said of an event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reminder {
    pub id: String,
    pub title: String,
    pub words: String,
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
pub async fn show(reminders: Vec<Reminder>) {
    use ashpd::desktop::notification::{Notification, NotificationProxy};
    let shown = async {
        let portal = NotificationProxy::new().await?;
        for reminder in &reminders {
            let words = Notification::new(&reminder.title).body(reminder.words.as_str());
            portal.add_notification(&reminder.id, words).await?;
        }
        ashpd::Result::Ok(())
    };
    if let Err(error) = shown.await {
        log::warn!("Couldn’t show a reminder: {error}");
    }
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
