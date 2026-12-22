//! Calendars and the events in them.

use crate::Repeat;
use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

macro_rules! id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl $name {
            /// One no other has.
            pub fn new() -> Self {
                $name(uuid::Uuid::new_v4().to_string())
            }
        }

        impl Default for $name {
            fn default() -> Self {
                $name::new()
            }
        }
    };
}
id!(
    /// Tells a calendar from any other, wherever it came from.
    CalendarId
);
id!(
    /// Tells an event from any other, wherever it came from.
    EventId
);
id!(
    /// Tells an account from any other.
    AccountId
);

/// Somewhere online that calendars come from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub id: AccountId,
    /// What it's signed in to as. Never its password, which isn't kept here.
    pub user: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Colour {
    /// One of the desktop's accents, by its place among them.
    Accent(usize),
    /// Any other, as `0xrrggbb`.
    Custom(u32),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Calendar {
    pub id: CalendarId,
    pub name: String,
    pub colour: Colour,
    pub shown: bool,
    /// Whether its events are somebody else's to change.
    pub read_only: bool,
    /// Where it comes from; none for one that's only here.
    #[serde(default)]
    pub account: Option<AccountId>,
    /// Whether it's another person's, who shares it: theirs to name and
    /// delete.
    #[serde(default)]
    pub shared: bool,
}

/// When an event is, as it was written: a time belongs to a zone, and only
/// becomes the reader's own when it's shown.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum When {
    /// Whole days, the last one included. They're the same dates everywhere.
    AllDay { first: Date, last: Date },
    Timed {
        start: DateTime,
        end: DateTime,
        /// The zone's name (`Europe/London`). None is that time wherever the
        /// reader is.
        zone: Option<String>,
    },
}

impl When {
    /// When it starts, by its own clock: midnight for whole days.
    pub fn start(&self) -> DateTime {
        match self {
            When::AllDay { first, .. } => first.to_datetime(Time::midnight()),
            When::Timed { start, .. } => *start,
        }
    }

    /// The zone its times are in, for a reader in `here`. One the system
    /// doesn't know is taken as the reader's: the time as written is the best
    /// guess there is.
    pub fn zone(&self, here: &TimeZone) -> TimeZone {
        match self {
            When::Timed {
                zone: Some(name), ..
            } => TimeZone::get(name).unwrap_or_else(|_| here.clone()),
            _ => here.clone(),
        }
    }
}

/// How long before an event to say so.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alert {
    pub minutes_before: u32,
}

/// What an event says. Each of a series can say something else.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Details {
    pub title: String,
    pub when: When,
    #[serde(default)]
    pub place: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub alert: Option<Alert>,
    #[serde(default)]
    pub tentative: bool,
}

/// What somebody asked to an event says to that.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
    /// Nothing yet.
    None,
    Going,
    Maybe,
    NotGoing,
}

/// Somebody asked to an event, or who asked them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Guest {
    /// Their name, or if that isn't said their address.
    pub name: String,
    pub address: String,
    pub answer: Answer,
    pub organiser: bool,
    /// Whether it's the reader.
    pub me: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub id: EventId,
    pub calendar: CalendarId,
    /// Of the first, where it repeats.
    pub details: Details,
    #[serde(default)]
    pub repeat: Option<Repeat>,
    /// Those of a series that aren't as the rule has them.
    #[serde(default)]
    /// In the order of their times.
    pub exceptions: Vec<Exception>,
    /// Whether there's more to it than can be changed here: it has guests,
    /// who'd be written to, or it's only some of a series.
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub guests: Vec<Guest>,
}

impl Event {
    /// What the reader's said to it, if somebody else asked them.
    pub fn my_answer(&self) -> Option<Answer> {
        let mut guests = self.guests.iter();
        let me = guests.find(|guest| guest.me && !guest.organiser);
        me.map(|me| me.answer)
    }

    pub fn set_my_answer(&mut self, answer: Answer) {
        let mut guests = self.guests.iter_mut();
        if let Some(me) = guests.find(|guest| guest.me && !guest.organiser) {
            me.answer = answer;
        }
    }
}

/// One of a series that was changed, or left out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exception {
    /// When the rule has it start, by the series' own clock: iCalendar's
    /// `RECURRENCE-ID`, or an `EXDATE`.
    pub at: DateTime,
    /// What it is instead; none if there isn't one.
    pub instead: Option<Details>,
}
