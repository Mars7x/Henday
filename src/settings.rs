//! What's chosen in Settings, and the words for it.

use crate::diary::{Unfinished, View};
use crate::entries::Group;
use henday_core::{Alert, CalendarId};
use serde::{Deserialize, Serialize};
use skaera::widgets::CalendarClock;
use skaera::widgets::calendar::Weekday;

/// Kept as JSON. One that's missing there is as it is here by default, so
/// more can be added without a new version of the file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub opens_on: View,
    pub week_starts: WeekStarts,
    pub twelve_hours: bool,
    /// Where new events go; none, or one that's gone, is the first there is.
    pub calendar: Option<CalendarId>,
    /// How long new events are, in minutes.
    pub length: u32,
    pub alert: Option<Alert>,
    /// The groups of calendars that aren't shown at all.
    pub hidden: Vec<Group>,
    /// Not chosen, but kept with them: the event that was being written when
    /// Henday closed.
    pub unfinished: Option<Box<Unfinished>>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            opens_on: View::Week,
            week_starts: WeekStarts::Monday,
            twelve_hours: false,
            calendar: None,
            length: 60,
            alert: None,
            hidden: Vec::new(),
            unfinished: None,
        }
    }
}

impl Settings {
    /// As they were kept. Ones that can't be read are no reason to keep the
    /// calendar from opening.
    pub fn read(kept: Option<&str>) -> Settings {
        let read = kept.map(serde_json::from_str).transpose();
        read.unwrap_or_else(|error| {
            log::warn!("The settings can’t be read: {error}");
            None
        })
        .unwrap_or_default()
    }

    pub fn clock(&self) -> CalendarClock {
        match self.twelve_hours {
            true => CalendarClock::Twelve,
            false => CalendarClock::TwentyFour,
        }
    }

    pub fn hides(&self, group: Group) -> bool {
        self.hidden.contains(&group)
    }

    pub fn hide(&mut self, group: Group, hide: bool) {
        self.hidden.retain(|one| *one != group);
        if hide {
            self.hidden.push(group);
        }
    }
}

/// The days a week starts on somewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WeekStarts {
    Monday,
    Saturday,
    Sunday,
}

impl WeekStarts {
    pub const ALL: [WeekStarts; 3] = [WeekStarts::Monday, WeekStarts::Saturday, WeekStarts::Sunday];

    pub fn day(self) -> Weekday {
        match self {
            WeekStarts::Monday => Weekday::Monday,
            WeekStarts::Saturday => Weekday::Saturday,
            WeekStarts::Sunday => Weekday::Sunday,
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            WeekStarts::Monday => "Monday",
            WeekStarts::Saturday => "Saturday",
            WeekStarts::Sunday => "Sunday",
        }
    }
}

/// How long there's a choice of new events being.
pub const LENGTHS: [u32; 6] = [15, 30, 45, 60, 90, 120];

pub fn length_words(minutes: u32) -> String {
    let many = |many: u32, unit: &str| match many {
        1 => format!("1 {unit}"),
        many => format!("{many} {unit}s"),
    };
    match (minutes / 60, minutes % 60) {
        (0, minutes) => many(minutes, "minute"),
        (hours, 0) => many(hours, "hour"),
        (hours, minutes) => format!("{} {}", many(hours, "hour"), many(minutes, "minute")),
    }
}

/// "Home, Work and Family", or the first few of more.
pub fn names(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [a, b, c, more @ ..] if more.len() > 1 => {
            format!("{a}, {b}, {c} and {} more", more.len())
        }
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_kept_is_read_and_whats_missing_is_as_usual() {
        let mut settings = Settings {
            opens_on: View::Agenda,
            week_starts: WeekStarts::Sunday,
            twelve_hours: true,
            calendar: Some(CalendarId("home".into())),
            length: 30,
            alert: Some(Alert { minutes_before: 10 }),
            hidden: Vec::new(),
            unfinished: None,
        };
        settings.hide(Group::ICloud, true);
        settings.hide(Group::ICloud, true);
        assert_eq!(settings.hidden, [Group::ICloud]);
        let kept = serde_json::to_string(&settings).unwrap();
        assert_eq!(Settings::read(Some(&kept)), settings);
        settings.hide(Group::ICloud, false);
        assert!(!settings.hides(Group::ICloud));
        let some = Settings::read(Some(r#"{"length": 15, "from later": 1}"#));
        let usual = Settings::default();
        assert_eq!(
            some,
            Settings {
                length: 15,
                ..usual
            }
        );
        for none in [None, Some("nonsense"), Some(r#"{"length": "long"}"#)] {
            assert_eq!(Settings::read(none), Settings::default());
        }
    }

    #[test]
    fn lengths_and_lists_have_words() {
        let words = LENGTHS.map(length_words);
        assert_eq!(words[..2], ["15 minutes", "30 minutes"]);
        assert_eq!(words[3..], ["1 hour", "1 hour 30 minutes", "2 hours"]);
        assert_eq!(names(&["Home"]), "Home");
        assert_eq!(names(&["Home", "Work"]), "Home and Work");
        assert_eq!(names(&["a", "b", "c", "d"]), "a, b, c and d");
        assert_eq!(names(&["a", "b", "c", "d", "e"]), "a, b, c and 2 more");
    }
}
