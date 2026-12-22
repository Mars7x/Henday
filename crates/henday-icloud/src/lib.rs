//! iCloud's calendars over CalDAV (RFC 4791), the way Apple has other apps
//! reach them: at `caldav.icloud.com`, signed in to with an app-specific
//! password.
//!
//! [`Client`] asks for the calendars, and for what's changed in one since
//! last time ([`Progress`]); [`read`] makes this app's events of the files it
//! sends. [`Client::send`] sends a change made here, by changing only those
//! lines of a file that it's about. It blocks: give it a thread.
//!
//! [`import`] and [`export`] are for files of many events, from and for any
//! app.

mod client;
mod files;
mod guests;
mod read;
mod send;
mod write;
mod zone;

pub use client::{Client, Error, Found, Password, Progress};
pub use files::{export, import};
pub use read::{Unreadable, read};
