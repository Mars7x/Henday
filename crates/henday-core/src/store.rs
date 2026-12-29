//! Calendars and events kept on disk, in SQLite. It blocks: call it off the
//! thread that draws.
//!
//! An event is one row, whole, as JSON: it's only ever read and written so,
//! and being asked for by day is the memory's work ([`Book`]).

use crate::{Account, Book, Calendar, CalendarId, Change, Unsent};
use rusqlite::Transaction;
use rusqlite::{Connection, params};
use std::path::{Path, PathBuf};

/// The shape of the tables, raised with every change to them.
const VERSION: i32 = 4;

/// How far a calendar has got with where it comes from: a provider's own
/// words for it, which nothing here reads.
pub type Progress = (CalendarId, String);

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("Close the other Henday window and try again")]
    InUse,
    #[error("Couldn’t lock the calendar for editing")]
    Lock(#[source] std::io::Error),
    #[error("Couldn’t make the folder {folder}")]
    Folder {
        folder: PathBuf,
        source: std::io::Error,
    },
    #[error("The calendar’s file can’t be used")]
    Database(#[from] rusqlite::Error),
    #[error("Something in the calendar’s file can’t be read")]
    Unreadable(#[from] serde_json::Error),
    #[error("The calendar’s file is from a newer version of the app")]
    Newer,
}

pub struct Store {
    database: Connection,
    new: bool,
}

impl Store {
    /// The store at `path`, made if there's none.
    pub fn open(path: &Path) -> Result<Store, StoreError> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|source| StoreError::Folder {
                folder: folder.to_owned(),
                source,
            })?;
            // Events, guests and notes are nobody else's on this computer.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let own = std::fs::Permissions::from_mode(0o700);
                // A folder that can't be closed is still one to keep them in.
                let _ = std::fs::set_permissions(folder, own);
            }
        }
        let database = Connection::open(path)?;
        // Written through before a change counts as kept.
        database.pragma_update(None, "journal_mode", "WAL")?;
        database.pragma_update(None, "synchronous", "FULL")?;
        database.busy_timeout(std::time::Duration::from_secs(5))?;
        let mut store = Store {
            database,
            new: false,
        };
        store.prepare()?;
        Ok(store)
    }

    fn prepare(&mut self) -> Result<(), StoreError> {
        let version: i32 = self
            .database
            .pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version > VERSION {
            return Err(StoreError::Newer);
        }
        self.new = version == 0;
        // Each version from the one before: all of a step, or none of it.
        let steps = [
            "CREATE TABLE calendar (
                 id TEXT PRIMARY KEY, place INTEGER NOT NULL, data TEXT NOT NULL
             ) STRICT;
             CREATE TABLE event (id TEXT PRIMARY KEY, data TEXT NOT NULL) STRICT;",
            "CREATE TABLE account (id TEXT PRIMARY KEY, data TEXT NOT NULL) STRICT;
             CREATE TABLE progress (calendar TEXT PRIMARY KEY, data TEXT NOT NULL) STRICT;",
            "CREATE TABLE unsent (place INTEGER PRIMARY KEY, data TEXT NOT NULL) STRICT;",
            "CREATE TABLE settings (
                 id INTEGER PRIMARY KEY CHECK (id = 1), data TEXT NOT NULL
             ) STRICT;",
        ];
        for (step, to) in steps.iter().zip(1..).skip(version.max(0) as usize) {
            self.database.execute_batch(&format!(
                "BEGIN; {step} PRAGMA user_version = {to}; COMMIT;"
            ))?;
        }
        Ok(())
    }

    /// Whether nothing's ever been kept in it.
    pub fn is_new(&self) -> bool {
        self.new
    }

    pub fn load(&self) -> Result<Book, StoreError> {
        fn all<T: serde::de::DeserializeOwned>(
            database: &Connection,
            query: &str,
        ) -> Result<Vec<T>, StoreError> {
            let mut query = database.prepare(query)?;
            let rows = query.query_map([], |row| row.get::<_, String>(0))?;
            rows.map(|row| Ok(serde_json::from_str(&row?)?)).collect()
        }
        let unsent: Vec<Unsent> = all(&self.database, "SELECT data FROM unsent ORDER BY place")?;
        Ok(Book {
            edits: unsent.iter().map(|one| one.edit).max().unwrap_or(0),
            unsent,
            accounts: all(&self.database, "SELECT data FROM account ORDER BY rowid")?,
            calendars: all(&self.database, "SELECT data FROM calendar ORDER BY place")?,
            events: all(&self.database, "SELECT data FROM event ORDER BY rowid")?,
        })
    }

    /// How far each calendar from elsewhere had got.
    pub fn progress(&self) -> Result<Vec<Progress>, StoreError> {
        let mut query = self
            .database
            .prepare("SELECT calendar, data FROM progress")?;
        let rows = query.query_map([], |row| Ok((CalendarId(row.get(0)?), row.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The app's settings, in its own words, if any were ever kept.
    pub fn settings(&self) -> Result<Option<String>, StoreError> {
        let mut query = self.database.prepare("SELECT data FROM settings")?;
        let mut rows = query.query_map([], |row| row.get(0))?;
        Ok(rows.next().transpose()?)
    }

    pub fn keep_settings(&mut self, settings: &str) -> Result<(), StoreError> {
        self.database.execute(
            "INSERT OR REPLACE INTO settings (id, data) VALUES (1, ?1)",
            params![settings],
        )?;
        Ok(())
    }

    /// Keeps the calendars as they are now, in this order.
    pub fn keep_calendars(&mut self, calendars: &[Calendar]) -> Result<(), StoreError> {
        let write = self.database.transaction()?;
        put_calendars(&write, calendars)?;
        Ok(write.commit()?)
    }

    /// Keeps what changed, and what's now to be sent: all of it, or none if
    /// any of it fails.
    pub fn keep(&mut self, changes: &[Change], unsent: &[Unsent]) -> Result<(), StoreError> {
        let write = self.database.transaction()?;
        put_events(&write, changes)?;
        put_unsent(&write, unsent)?;
        Ok(write.commit()?)
    }

    /// Keeps the accounts and calendars there are now, and with them what
    /// changed in one and how far that got, which go together: kept apart, a
    /// change could be thought to be here that never was.
    pub fn keep_synced(
        &mut self,
        accounts: &[Account],
        calendars: &[Calendar],
        changes: &[Change],
        unsent: &[Unsent],
        progress: Option<&Progress>,
    ) -> Result<(), StoreError> {
        let write = self.database.transaction()?;
        write.execute("DELETE FROM account", [])?;
        for account in accounts {
            write.execute(
                "INSERT INTO account (id, data) VALUES (?1, ?2)",
                params![account.id.0, serde_json::to_string(account)?],
            )?;
        }
        put_calendars(&write, calendars)?;
        put_events(&write, changes)?;
        put_unsent(&write, unsent)?;
        if let Some((calendar, data)) = progress {
            write.execute(
                "INSERT OR REPLACE INTO progress (calendar, data) VALUES (?1, ?2)",
                params![calendar.0, data],
            )?;
        }
        write.execute(
            "DELETE FROM progress WHERE calendar NOT IN (SELECT id FROM calendar)",
            [],
        )?;
        Ok(write.commit()?)
    }
}

fn put_calendars(write: &Transaction, calendars: &[Calendar]) -> Result<(), StoreError> {
    write.execute("DELETE FROM calendar", [])?;
    for (place, calendar) in calendars.iter().enumerate() {
        write.execute(
            "INSERT INTO calendar (id, place, data) VALUES (?1, ?2, ?3)",
            params![
                calendar.id.0,
                place as i64,
                serde_json::to_string(calendar)?
            ],
        )?;
    }
    Ok(())
}

fn put_unsent(write: &Transaction, unsent: &[Unsent]) -> Result<(), StoreError> {
    write.execute("DELETE FROM unsent", [])?;
    for one in unsent {
        write.execute(
            "INSERT INTO unsent (data) VALUES (?1)",
            params![serde_json::to_string(one)?],
        )?;
    }
    Ok(())
}

fn put_events(write: &Transaction, changes: &[Change]) -> Result<(), StoreError> {
    for change in changes {
        match change {
            Change::Put(event) => write.execute(
                "INSERT INTO event (id, data) VALUES (?1, ?2)
                 ON CONFLICT (id) DO UPDATE SET data = excluded.data",
                params![event.id.0, serde_json::to_string(event)?],
            )?,
            Change::Remove(id) => {
                write.execute("DELETE FROM event WHERE id = ?1", params![id.0])?
            }
        };
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AccountId, Alert, CalendarId, Colour, Details, Exception, Often, Repeat, When};
    use jiff::civil::Date;

    fn full() -> (Book, Vec<Change>) {
        let home = CalendarId("home".into());
        let mut book = Book::default();
        book.calendars.push(Calendar {
            id: home.clone(),
            name: "Home".into(),
            colour: Colour::Custom(0x123456),
            shown: false,
            read_only: false,
            account: None,
            shared: false,
        });
        let day = Date::constant(2026, 12, 21);
        let details = Details {
            title: "Café “x”".into(),
            when: When::Timed {
                start: day.at(9, 0, 0, 0),
                end: day.at(10, 0, 0, 0),
                zone: Some("Europe/London".into()),
            },
            place: "Here".into(),
            notes: "Two\nlines".into(),
            alert: Some(Alert { minutes_before: 10 }),
            tentative: true,
        };
        let repeat = Repeat::often(Often::Weekly, Some(Date::constant(2027, 3, 1)));
        let (_, mut changes) = book.add(&home, details, Some(repeat)).unwrap();
        let Change::Put(event) = &mut changes[0] else {
            unreachable!()
        };
        event.exceptions.push(Exception {
            at: day.at(9, 0, 0, 0),
            instead: None,
        });
        book.events[0] = event.clone();
        (book, changes)
    }

    #[test]
    fn whats_kept_is_there_next_time() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("new/calendar.db");
        let (book, changes) = full();
        let mut store = Store::open(&path).unwrap();
        assert_eq!(store.load().unwrap(), Book::default());
        store.keep_calendars(&book.calendars).unwrap();
        store.keep(&changes, &[]).unwrap();
        assert_eq!(store.settings().unwrap(), None);
        store.keep_settings("first").unwrap();
        store.keep_settings("second").unwrap();
        drop(store);
        let mut store = Store::open(&path).unwrap();
        assert_eq!(store.load().unwrap(), book);
        assert_eq!(store.settings().unwrap().as_deref(), Some("second"));
        store
            .keep(&[Change::Remove(book.events[0].id.clone())], &[])
            .unwrap();
        assert!(store.load().unwrap().events.is_empty());
    }

    #[test]
    fn what_it_cant_read_is_said_and_left_alone() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("calendar.db");
        let store = Store::open(&path).unwrap();
        store
            .database
            .execute("INSERT INTO event (id, data) VALUES ('x', '{}')", [])
            .unwrap();
        assert!(matches!(store.load(), Err(StoreError::Unreadable(_))));
        store
            .database
            .pragma_update(None, "user_version", 99)
            .unwrap();
        drop(store);
        assert!(matches!(Store::open(&path), Err(StoreError::Newer)));
        let other = folder.path().join("other.db");
        std::fs::write(
            &other,
            "This is no database, and it's longer than its header.".repeat(20),
        )
        .unwrap();
        assert!(matches!(Store::open(&other), Err(StoreError::Database(_))));
        assert!(
            std::fs::read(&other)
                .unwrap()
                .starts_with(b"This is no database")
        );
    }

    #[test]
    fn one_from_before_accounts_is_brought_up_to_date() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("calendar.db");
        let (book, changes) = full();
        let mut store = Store::open(&path).unwrap();
        store.keep_calendars(&book.calendars).unwrap();
        store.keep(&changes, &[]).unwrap();
        // As the first version left it.
        let old = "DROP TABLE account; DROP TABLE progress; DROP TABLE unsent; DROP TABLE settings;
             PRAGMA user_version = 1;";
        store.database.execute_batch(old).unwrap();
        drop(store);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.load().unwrap(), book);
        assert!(store.progress().unwrap().is_empty());
    }

    #[test]
    fn how_far_a_calendar_got_goes_with_it() {
        let folder = tempfile::tempdir().unwrap();
        let mut store = Store::open(&folder.path().join("calendar.db")).unwrap();
        let (mut book, changes) = full();
        book.accounts.push(Account {
            id: AccountId("one".into()),
            user: "someone".into(),
        });
        let far = (book.calendars[0].id.clone(), "so far".to_owned());
        store
            .keep_synced(&book.accounts, &book.calendars, &changes, &[], Some(&far))
            .unwrap();
        assert_eq!(store.load().unwrap(), book);
        assert_eq!(store.progress().unwrap(), [far]);
        let gone = [Change::Remove(book.events[0].id.clone())];
        store.keep_synced(&[], &[], &gone, &[], None).unwrap();
        assert_eq!(store.load().unwrap(), Book::default());
        assert!(store.progress().unwrap().is_empty());
    }
}
