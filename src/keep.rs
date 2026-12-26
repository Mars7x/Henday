//! Keeping the calendar on disk from a thread of its own, so the window never
//! waits for it. What can't be written is held and tried again.

use crate::settings::Settings;
use henday_core::{
    Account, Book, Calendar, CalendarId, Change, Colour, Progress, Store, StoreError, Unsent,
};
use std::collections::VecDeque;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How long before what couldn't be written is tried again.
const AGAIN: Duration = Duration::from_secs(5);

/// The longest a Henday that opens waits for one that's writing.
const PATIENCE: Duration = Duration::from_secs(10);

/// Held by whichever Henday is writing to the calendar or first reading it, so
/// that one opened again at once reads what the one just closed was still
/// writing. Without it, the old settings would be read, and written back.
struct Turn(Option<File>);

impl Turn {
    /// The file it's held by, beside the calendar. Without one, nothing waits.
    fn of(calendar: &Path) -> Turn {
        let made = || {
            if let Some(folder) = calendar.parent() {
                std::fs::create_dir_all(folder)?;
            }
            let file = calendar.with_extension("lock");
            File::options().create(true).append(true).open(file)
        };
        Turn(made().map_err(|error| log::warn!("No lock: {error}")).ok())
    }

    /// Waits for it, but not for ever.
    fn take(&self) {
        let began = Instant::now();
        while let Some(Err(std::fs::TryLockError::WouldBlock)) = self.0.as_ref().map(File::try_lock)
        {
            if began.elapsed() > PATIENCE {
                log::warn!("Another Henday has been writing for long");
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn give(&self) {
        if let Some(file) = &self.0 {
            let _ = file.unlock();
        }
    }
}

pub enum Task {
    Calendars(Vec<Calendar>),
    /// What changed, and all that's now to be sent.
    Events(Vec<Change>, Vec<Unsent>),
    /// What came from online: the accounts and calendars there are now, and
    /// what changed in one with how far that brings it.
    Synced {
        accounts: Vec<Account>,
        calendars: Vec<Calendar>,
        changes: Vec<Change>,
        unsent: Vec<Unsent>,
        progress: Option<Progress>,
    },
    Settings(Settings),
    /// Nothing more is coming: finish.
    Stop,
}

pub enum News {
    Loaded(Book, Vec<Progress>, Settings),
    /// It can't be opened, and nothing will be written to it.
    Failed(StoreError),
    /// Whether all that was changed has been written.
    Saved(bool),
}

pub struct Keeper {
    tasks: Sender<Task>,
    thread: JoinHandle<()>,
}

impl Keeper {
    /// Opens the calendar at `path`, telling `news` how that and everything
    /// after it goes.
    pub fn start(path: PathBuf, news: async_channel::Sender<News>) -> std::io::Result<Keeper> {
        let (tasks, waiting) = channel();
        let thread = std::thread::Builder::new()
            .name("keeper".into())
            .spawn(move || {
                let turn = Turn::of(&path);
                turn.take();
                let opened = open(&path);
                turn.give();
                match opened {
                    Ok((store, book, progress, settings)) => {
                        let _ = news.send_blocking(News::Loaded(book, progress, settings));
                        keep(store, waiting, &news, &turn);
                    }
                    Err(error) => {
                        log::error!("{}: {error:?}", path.display());
                        let _ = news.send_blocking(News::Failed(error));
                    }
                }
            })?;
        Ok(Keeper { tasks, thread })
    }

    pub fn tasks(&self) -> Sender<Task> {
        self.tasks.clone()
    }

    /// Waits for what's been changed to be written.
    pub fn finish(self) {
        let _ = self.tasks.send(Task::Stop);
        let _ = self.thread.join();
    }
}

fn open(path: &Path) -> Result<(Store, Book, Vec<Progress>, Settings), StoreError> {
    let mut store = Store::open(path)?;
    let mut book = store.load()?;
    if store.is_new() {
        book.calendars = first_calendars();
        store.keep_calendars(&book.calendars)?;
    }
    let progress = store.progress()?;
    let settings = Settings::read(store.settings()?.as_deref());
    Ok((store, book, progress, settings))
}

/// What there is to put events in, the first time.
fn first_calendars() -> Vec<Calendar> {
    let calendar = |name: &str, accent| Calendar {
        id: CalendarId::new(),
        name: name.into(),
        colour: Colour::Accent(accent),
        shown: true,
        read_only: false,
        account: None,
        shared: false,
    };
    vec![
        calendar("Home", 8),
        calendar("Work", 0),
        calendar("Family", 3),
    ]
}

fn keep(
    mut store: Store,
    waiting: Receiver<Task>,
    news: &async_channel::Sender<News>,
    turn: &Turn,
) {
    let mut held: VecDeque<Task> = VecDeque::new();
    let mut stopping = false;
    loop {
        // Something held is tried again in a while, if nothing comes first.
        let next = match held.is_empty() {
            true => waiting.recv().map_err(|_| RecvTimeoutError::Disconnected),
            false => waiting.recv_timeout(AGAIN),
        };
        match next {
            Ok(Task::Stop) | Err(RecvTimeoutError::Disconnected) => stopping = true,
            Ok(task) => held.push_back(task),
            Err(RecvTimeoutError::Timeout) => {}
        }
        if !held.is_empty() {
            turn.take();
        }
        // In order: a later change may be to what an earlier one made.
        while let Some(task) = held.front() {
            let kept = match task {
                Task::Calendars(calendars) => store.keep_calendars(calendars),
                Task::Events(changes, unsent) => store.keep(changes, unsent),
                Task::Synced {
                    accounts,
                    calendars,
                    changes,
                    unsent,
                    progress,
                } => store.keep_synced(accounts, calendars, changes, unsent, progress.as_ref()),
                Task::Settings(settings) => serde_json::to_string(settings)
                    .map_err(StoreError::from)
                    .and_then(|settings| store.keep_settings(&settings)),
                Task::Stop => Ok(()),
            };
            if let Err(error) = kept {
                log::error!("Couldn’t save: {error:?}");
                break;
            }
            held.pop_front();
            // All that's waiting is written before another Henday reads any.
            while let Ok(task) = waiting.try_recv() {
                match task {
                    Task::Stop => stopping = true,
                    task => held.push_back(task),
                }
            }
        }
        turn.give();
        let _ = news.try_send(News::Saved(held.is_empty()));
        if stopping {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(news: &async_channel::Receiver<News>) -> News {
        news.recv_blocking().expect("news")
    }

    #[test]
    fn changes_are_written_by_the_time_it_finishes() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("calendar.db");
        let (send, news) = async_channel::unbounded();
        let keeper = Keeper::start(path.clone(), send).unwrap();
        let News::Loaded(mut book, _, mut settings) = told(&news) else {
            panic!("it opens");
        };
        assert_eq!(book.calendars.len(), 3);
        book.calendars[1].shown = false;
        keeper
            .tasks()
            .send(Task::Calendars(book.calendars.clone()))
            .unwrap();
        assert_eq!(settings, Settings::default());
        settings.length = 30;
        keeper
            .tasks()
            .send(Task::Settings(settings.clone()))
            .unwrap();
        keeper.finish();
        let store = Store::open(&path).unwrap();
        assert_eq!(store.load().unwrap(), book);
        let kept = store.settings().unwrap();
        assert_eq!(Settings::read(kept.as_deref()), settings);
    }

    #[test]
    fn one_opened_again_waits_for_the_last_to_finish_writing() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("calendar.db");
        let settings = |length| Settings {
            length,
            ..Settings::default()
        };
        let mut last = Store::open(&path).unwrap();
        let writing = Turn::of(&path);
        writing.take();
        let (send, news) = async_channel::unbounded();
        let keeper = Keeper::start(path.clone(), send).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert!(news.is_empty(), "it waits");
        let written = serde_json::to_string(&settings(30)).unwrap();
        last.keep_settings(&written).unwrap();
        writing.give();
        let News::Loaded(_, _, read) = told(&news) else {
            panic!("it opens");
        };
        assert_eq!(read, settings(30));

        // And what it writes itself, it writes in its turn.
        writing.take();
        keeper.tasks().send(Task::Settings(settings(45))).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(last.settings().unwrap(), Some(written));
        writing.give();
        keeper.finish();
        let kept = last.settings().unwrap();
        assert_eq!(Settings::read(kept.as_deref()), settings(45));
        assert!(
            writing.0.as_ref().unwrap().try_lock().is_ok(),
            "it's given back"
        );
    }

    #[test]
    fn a_file_thats_no_calendar_is_said_and_left_as_it_was() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("calendar.db");
        let words = "Somebody's notes. ".repeat(100);
        std::fs::write(&path, &words).unwrap();
        let (send, news) = async_channel::unbounded();
        let keeper = Keeper::start(path.clone(), send).unwrap();
        assert!(matches!(told(&news), News::Failed(_)));
        let _ = keeper.tasks().send(Task::Calendars(Vec::new()));
        keeper.finish();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), words);
    }
}
