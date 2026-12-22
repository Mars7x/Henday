//! Sending changes made here. What's there now is always asked for first, the
//! change is made to that, and it's only taken if nobody was quicker. Any of
//! it can be done twice: an answer that was lost does no harm.

use crate::client::{Client, Error};
use crate::{guests, write};
use henday_core::{AccountId, Event, EventId, Sent, Unsent, merge};
use http::Uri;
use jiff::Timestamp;
use libdav::caldav::GetCalendarResources;
use libdav::dav::{Delete, PutResource};

/// How many times it's tried when somebody's quicker.
const TRIES: usize = 4;
const KIND: &str = "text/calendar; charset=utf-8";

/// A file there, and the event it says.
struct There {
    text: String,
    tag: String,
    event: Event,
}

impl Client {
    /// Sends `one` of `account`'s, whose events' ids are its own and then
    /// their paths. An error is for trying again; else it's settled.
    pub fn send(&self, account: &AccountId, one: &Unsent) -> Result<Sent, Error> {
        let path = |id: &EventId| {
            let path = id.0.strip_prefix(&account.0).map(str::to_owned);
            path.ok_or_else(|| Error::Unexpected(format!("{} is another account’s", id.0)))
        };
        let at = path(&one.id)?;
        let home = self.home()?;
        match (&one.base, &one.now) {
            (Some(base), Some(now)) => self.update(&home, &at, base, now),
            (Some(base), None) => self.delete(&home, &at, base),
            (None, Some(now)) => {
                let from = match &one.from {
                    Some(from) => Some((from, path(&from.id)?)),
                    None => None,
                };
                let mut now = now.clone();
                let mut like = None;
                if let Some(id) = &one.like {
                    like = self.there(&home, &path(id)?, id, &now)?;
                }
                if let (Some((from, at)), None) = (&from, &like) {
                    like = self.there(&home, at, &from.id, from)?;
                }
                // Changed there since it was moved from it.
                if let (Some((from, _)), Some(like)) = (&from, &like)
                    && from.id == like.event.id
                {
                    let there = like.event.clone();
                    let (id, calendar) = (now.id.clone(), now.calendar.clone());
                    now = Event {
                        id,
                        calendar,
                        ..merge(from, &now, &there)
                    };
                }
                let sent = self.create(&home, &at, &now, like.as_ref())?;
                if let (Sent::Done(_), Some((from, at))) = (&sent, &from) {
                    self.take_away(&home, at, from)?;
                }
                Ok(sent)
            }
            (None, None) => Ok(Sent::Done(None)),
        }
    }

    /// The file at `path` now, if there is one, read as `id` in the calendar
    /// `like` is in.
    fn there(
        &self,
        home: &Uri,
        path: &str,
        id: &EventId,
        like: &Event,
    ) -> Result<Option<There>, Error> {
        let folder = path.rfind('/').map_or(path, |end| &path[..=end]);
        let ask = GetCalendarResources::new(folder).with_hrefs([path]);
        let answer = match self.ask(home, &ask) {
            Ok((answer, _)) => answer,
            // The calendar itself has gone.
            Err(Error::Refused(404 | 410)) => return Ok(None),
            Err(error) => return Err(error),
        };
        let file = answer.resources.into_iter().find(|file| file.href == path);
        let Some(content) = file.and_then(|file| file.content.ok()) else {
            return Ok(None);
        };
        let events = self.read(&content.data, &id.0, &like.calendar);
        let event = events.ok().and_then(|events| events.into_iter().next());
        let event = event.ok_or_else(|| Error::Unexpected(format!("{path} isn’t an event")))?;
        Ok(Some(There {
            text: content.data,
            tag: content.etag,
            event,
        }))
    }

    fn update(&self, home: &Uri, path: &str, base: &Event, now: &Event) -> Result<Sent, Error> {
        for _ in 0..TRIES {
            let Some(there) = self.there(home, path, &now.id, now)? else {
                return Ok(Sent::Lost(None));
            };
            let merged = merge(base, now, &there.event);
            if merged == there.event {
                return Ok(Sent::Done(Some(merged)));
            }
            let text = match self.written(&there, &merged) {
                Ok(text) => text,
                Err(error) => {
                    log::warn!("A change wasn’t sent: {error}");
                    return Ok(Sent::Refused(Some(there.event)));
                }
            };
            let put = PutResource::new(path).update(&*text, KIND, &*there.tag);
            match self.ask(home, &put) {
                Ok(_) => return Ok(Sent::Done(Some(self.said(&text, merged)))),
                Err(Error::Refused(412)) => {}
                Err(error) => return refused(error, Some(there.event)),
            }
        }
        // It'll be quieter later.
        Err(Error::Refused(412))
    }

    /// The file that's there, saying `now`.
    fn written(&self, there: &There, now: &Event) -> Result<String, write::Unwritable> {
        if !there.event.locked {
            return write::change(&there.text, &there.event, now, Timestamp::now());
        }
        // Of one with guests only the reader's own answer is theirs to change.
        let mut answered = there.event.clone();
        match now.my_answer() {
            Some(answer) => {
                answered.set_my_answer(answer);
                match answered == *now {
                    true => guests::answer(&there.text, &self.mine(), answer),
                    false => Err(write::Unwritable),
                }
            }
            None => Err(write::Unwritable),
        }
    }

    /// `event` as it'll be read from `text` next time.
    fn said(&self, text: &str, event: Event) -> Event {
        let read = self.read(text, &event.id.0, &event.calendar);
        let read = read.ok().and_then(|events| events.into_iter().next());
        read.unwrap_or(event)
    }

    fn create(
        &self,
        home: &Uri,
        path: &str,
        now: &Event,
        like: Option<&There>,
    ) -> Result<Sent, Error> {
        let name = path.rsplit('/').next().unwrap_or(path);
        let uid = name.strip_suffix(".ics").unwrap_or(name);
        let at = Timestamp::now();
        let like = like.filter(|like| !like.event.locked);
        let like = like.map(|like| (like.text.as_str(), &like.event));
        // What can't be made out of the other is made anew.
        let text = write::create(now, uid, like, at).or_else(|_| write::create(now, uid, None, at));
        let text = match text {
            Ok(text) => text,
            Err(error) => {
                log::warn!("An event wasn’t sent: {error}");
                return Ok(Sent::Refused(None));
            }
        };
        let put = PutResource::new(path).create(&*text, KIND);
        match self.ask(home, &put) {
            Ok(_) => Ok(Sent::Done(Some(self.said(&text, now.clone())))),
            // It got there before, and only the answer didn't.
            Err(Error::Refused(412)) => match self.there(home, path, &now.id, now)? {
                Some(there) => self.update(home, path, &there.event, now),
                None => Err(Error::Refused(412)),
            },
            Err(error) => refused(error, None),
        }
    }

    fn delete(&self, home: &Uri, path: &str, base: &Event) -> Result<Sent, Error> {
        for _ in 0..TRIES {
            let Some(there) = self.there(home, path, &base.id, base)? else {
                return Ok(Sent::Done(None));
            };
            // Somebody's said something of it since that hasn't been seen.
            if there.event != *base {
                return Ok(Sent::Lost(Some(there.event)));
            }
            match self.ask(home, &Delete::new(path).with_etag(&*there.tag)) {
                Ok(_) | Err(Error::Refused(404 | 410)) => return Ok(Sent::Done(None)),
                Err(Error::Refused(412)) => {}
                Err(error) => return refused(error, Some(there.event)),
            }
        }
        Err(Error::Refused(412))
    }

    /// Takes away one that's been moved, whatever it says by now.
    fn take_away(&self, home: &Uri, path: &str, from: &Event) -> Result<(), Error> {
        for _ in 0..TRIES {
            let Some(there) = self.there(home, path, &from.id, from)? else {
                return Ok(());
            };
            match self.ask(home, &Delete::new(path).with_etag(&*there.tag)) {
                Ok(_) | Err(Error::Refused(404 | 410)) => return Ok(()),
                Err(Error::Refused(412)) => {}
                Err(error) => return Err(error),
            }
        }
        Err(Error::Refused(412))
    }
}

/// Whether an answer of no is for good, with `there` staying as it is, or
/// for trying again.
fn refused(error: Error, there: Option<Event>) -> Result<Sent, Error> {
    match error {
        // Too slow, too early, or too often.
        Error::Refused(408 | 423 | 425 | 429) => Err(error),
        Error::Refused(status @ 400..500) => {
            log::warn!("iCloud wouldn’t take a change ({status})");
            Ok(Sent::Refused(there))
        }
        error => Err(error),
    }
}
