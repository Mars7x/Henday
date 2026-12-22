//! What a calendar is, with no window and no provider: events and when they
//! happen ([`event`], [`repeat`], [`occurrences`]), changing them ([`Book`]),
//! and keeping them on disk ([`Store`]).

mod book;
mod event;
mod occurrences;
mod repeat;
mod store;
mod unsent;

pub use book::{Book, Change, EditError, Listed, Scope};
pub use event::{
    Account, AccountId, Alert, Answer, Calendar, CalendarId, Colour, Details, Event, EventId,
    Exception, Guest, When,
};
pub use occurrences::{Occurrence, Shown, occurrences};
pub use repeat::{Custom, MonthDay, Often, Repeat, RepeatError, Unit, nth};
pub use store::{Progress, Store, StoreError};
pub use unsent::{Sent, Unsent, merge};
