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

/// Keep the lock from the initial read through the last write. Each window
/// has its own copy of the calendars and the queue of changes to send.
fn claim(calendar: &Path, patience: Duration) -> Result<File, StoreError> {
    if let Some(folder) = calendar.parent() {
        std::fs::create_dir_all(folder).map_err(StoreError::Lock)?;
    }
    let file = File::options()
        .create(true)
        .append(true)
        .open(calendar.with_extension("lock"))
        .map_err(StoreError::Lock)?;
    let began = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(std::fs::TryLockError::Error(error)) => return Err(StoreError::Lock(error)),
            Err(std::fs::TryLockError::WouldBlock) if began.elapsed() >= patience => {
                return Err(StoreError::InUse);
            }
            // A window just closed may still be saving.
            Err(std::fs::TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(10)),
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
    /// Tell the window if all changes up to this point reached disk.
    Check(async_channel::Sender<bool>),
    /// Nothing more is coming: finish.
    Stop,
}

pub enum News {
    #[cfg(target_os = "linux")]
    Open(PathBuf),
    Loaded(Book, Vec<Progress>, Settings),
    /// It can't be opened, and nothing will be written to it.
    Failed(StoreError),
    /// Whether all that was changed has been written.
    Saved(bool),
}

/// Only the owner of the database lock listens for import previews.
#[cfg(target_os = "linux")]
mod handoff {
    use super::*;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::net::UnixDatagram;

    pub(super) struct Inbox {
        path: PathBuf,
        wake: UnixDatagram,
    }

    impl Drop for Inbox {
        fn drop(&mut self) {
            let _ = self.wake.send(&[]);
            let _ = std::fs::remove_file(&self.path);
        }
    }

    pub(super) fn listen(
        calendar: &Path,
        news: async_channel::Sender<News>,
    ) -> std::io::Result<Inbox> {
        let path = calendar.with_extension("sock");
        // A socket can be left behind after an unexpected exit.
        use std::os::unix::fs::FileTypeExt;
        if std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_socket()) {
            std::fs::remove_file(&path)?;
        }
        let socket = UnixDatagram::bind(&path)?;
        let wake = UnixDatagram::unbound()?;
        wake.connect(&path)?;
        wake.set_nonblocking(true)?;
        let inbox = Inbox { path, wake };
        std::thread::Builder::new()
            .name("calendar files".into())
            .spawn(move || {
                let mut bytes = [0; 4097];
                while let Ok(n) = socket.recv(&mut bytes) {
                    if n == 0 || news.is_closed() {
                        break;
                    }
                    let path = Path::new(std::ffi::OsStr::from_bytes(&bytes[..n]));
                    if n < bytes.len()
                        && path.is_absolute()
                        && path
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("ics"))
                        && news.send_blocking(News::Open(path.to_owned())).is_err()
                    {
                        break;
                    }
                }
            })?;
        Ok(inbox)
    }

    pub fn forward(calendar: &Path, file: &Path) -> bool {
        let Ok(path) = std::path::absolute(file) else {
            return false;
        };
        let bytes = path.as_os_str().as_bytes();
        let send = || -> std::io::Result<usize> {
            let socket = UnixDatagram::unbound()?;
            socket.set_nonblocking(true)?;
            socket.send_to(bytes, calendar.with_extension("sock"))
        };
        bytes.len() <= 4096 && send().is_ok_and(|n| n == bytes.len())
    }
}

#[cfg(target_os = "linux")]
pub use handoff::forward;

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
                let opened = claim(&path, Duration::from_secs(2))
                    .and_then(|lock| open(&path).map(|data| (lock, data)));
                match opened {
                    Ok((_lock, (store, book, progress, settings))) => {
                        #[cfg(target_os = "linux")]
                        let _inbox = handoff::listen(&path, news.clone()).map_err(|error| {
                            log::warn!("Couldn’t listen for calendar files: {error}");
                        });
                        let _ = news.send_blocking(News::Loaded(book, progress, settings));
                        keep(store, waiting, &news);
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

fn keep(mut store: Store, waiting: Receiver<Task>, news: &async_channel::Sender<News>) {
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
                Task::Check(reply) => {
                    let _ = reply.try_send(true);
                    Ok(())
                }
                Task::Stop => Ok(()),
            };
            if let Err(error) = kept {
                log::error!("Couldn’t save: {error:?}");
                // A failed close request must not close the window unexpectedly
                // later. Only the writes stay in the queue for the next try.
                held.retain(|task| match task {
                    Task::Check(reply) => {
                        let _ = reply.try_send(false);
                        false
                    }
                    _ => true,
                });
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

    #[cfg(target_os = "linux")]
    #[test]
    fn a_second_launch_passes_the_file_to_the_window_holding_the_lock() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("calendar.db");
        let file = folder.path().join("Calendar file.ICS");
        let (send, news) = async_channel::unbounded();
        let keeper = Keeper::start(path.clone(), send).unwrap();
        assert!(matches!(told(&news), News::Loaded(..)));
        assert!(forward(&path, &file));
        assert!(matches!(told(&news), News::Open(other) if other == file));
        keeper.finish();
        assert!(!forward(&path, &file));
    }

    #[test]
    fn close_checks_follow_the_writes_and_report_a_failed_transaction() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("calendar.db");
        let (send, news) = async_channel::unbounded();
        let keeper = Keeper::start(path.clone(), send).unwrap();
        let News::Loaded(mut book, _, _) = told(&news) else {
            panic!("it opens")
        };
        for ok in [true, false] {
            if !ok {
                // Two calendars with the same primary key cannot be written.
                book.calendars.push(book.calendars[0].clone());
            }
            keeper
                .tasks()
                .send(Task::Calendars(book.calendars.clone()))
                .unwrap();
            let (send, reply) = async_channel::bounded(1);
            keeper.tasks().send(Task::Check(send)).unwrap();
            assert_eq!(reply.recv_blocking(), Ok(ok));
        }
        keeper.finish();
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
        let writing = claim(&path, Duration::ZERO).unwrap();
        let (send, news) = async_channel::unbounded();
        let keeper = Keeper::start(path.clone(), send).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert!(news.is_empty(), "it waits");
        let written = serde_json::to_string(&settings(30)).unwrap();
        last.keep_settings(&written).unwrap();
        drop(writing);
        let News::Loaded(_, _, read) = told(&news) else {
            panic!("it opens");
        };
        assert_eq!(read, settings(30));

        assert!(matches!(
            claim(&path, Duration::ZERO),
            Err(StoreError::InUse)
        ));
        keeper.tasks().send(Task::Settings(settings(45))).unwrap();
        assert!(matches!(told(&news), News::Saved(true)));
        assert!(matches!(
            claim(&path, Duration::ZERO),
            Err(StoreError::InUse)
        ));
        keeper.finish();
        let _next = claim(&path, Duration::ZERO).unwrap();
        let kept = last.settings().unwrap();
        assert_eq!(Settings::read(kept.as_deref()), settings(45));
    }

    #[test]
    fn a_missing_lock_never_allows_an_unprotected_write() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("calendar.db");
        std::fs::create_dir(path.with_extension("lock")).unwrap();
        let (send, news) = async_channel::unbounded();
        let keeper = Keeper::start(path.clone(), send).unwrap();
        assert!(matches!(told(&news), News::Failed(StoreError::Lock(_))));
        keeper.finish();
        assert!(!path.exists());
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
