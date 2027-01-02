//! The window: a sidebar with a small month over the calendars, beside a
//! month, a week or an agenda (`MonthView`, `WeekView`, rows), and a foot to
//! go through them.
//!
//! Click an event to see it, change it or delete it; click an empty time to
//! add one (or, from the keyboard, Enter on its day). The sidebar is a flap,
//! put away and brought back from the header; the end of a calendar's row in it opens
//! its colour.
//!
//! Everything goes on without end: swipe sideways through the weeks, or up
//! and down through the months. At a phone's width the week is two days'
//! hours under a strip of their week, a tap on a day of the month opens it
//! there, and calendars and events open as sheets.
//!
//! This part is what the window knows and what changes it. What it looks
//! like is in `page` and, for all that opens over it, `cards`. The calendars
//! themselves, and those from online, are in `accounts`, being asked to
//! events in `invitations`, files to and from other apps in `files`, and
//! what's chosen for all of it is in `settings`.

mod accounts;
mod cards;
mod draft;
mod editor;
mod files;
mod invitations;
mod page;
mod settings;

use self::settings::{Page, Setting};
use crate::entries::{Entry, Group, Source};
use crate::keep::{News, Task};
use crate::online::{Ask, Heard};
use crate::reminders::{self, Reminder};
use crate::sample;
use crate::settings::Settings;
use draft::Draft;
pub use draft::Unfinished;
use henday_core::{
    Book, CalendarId, Change, Details, Event, EventId, Occurrence, Scope, StoreError,
};
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};
use skaera::widgets::calendar::{Date, DateTime, Time, Weekday};
use skaera::widgets::menu::MENU_CONTEXT;
use skaera::widgets::motion::Presence;
use skaera::widgets::navigation::{breakpoints, is_back_key, is_forward_key};
use skaera::widgets::toast::ToastId;
use skaera::widgets::{
    CalendarCursor, CalendarEvent, CalendarOpened, CalendarPlace, CalendarWheels, MonthView,
    PagerState, ScrollBar, TextInput, TextInputEvent, TimeWheelState, Toast, Toasts, WeekView,
    focus::Ring, input::search,
};
use skaera::{
    App, Bounds, Context, Entity, FocusHandle, Focusable, Hsla, KeyDownEvent, Pixels, ScrollHandle,
    Window, prelude::*, px,
};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::time::Duration;

/// How often the clock is looked at.
const TICK: Duration = Duration::from_secs(10);
/// How far either side of what's shown series are worked out, in days, and
/// how near the end of that they're worked out further.
const REACH: i32 = 400;
const NEAR: i32 = 100;
/// How many days ahead iOS is given reminders for: more than it has room for, mostly.
#[cfg(target_os = "ios")]
const REMINDED: i32 = 60;
/// How long ago a reminder may have been due and still be shown, so that a
/// computer that slept for a week doesn't show the week's at once.
#[cfg(target_os = "linux")]
const MISSED: i64 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum View {
    Month,
    Week,
    Agenda,
}

/// The highest a window is that has little room for more than its page.
const LOW: f32 = 480.;

const VIEWS: [(View, &str); 3] = [
    (View::Month, "view-month"),
    (View::Week, "view-week"),
    (View::Agenda, "view-agenda"),
];

impl View {
    fn name(self, phone: bool) -> &'static str {
        match self {
            View::Month => "Month",
            // Two days of it.
            View::Week if phone => "Days",
            View::Week => "Week",
            View::Agenda => "Agenda",
        }
    }
}

/// Where the calendars and events come from.
pub enum From {
    /// Made up, and kept nowhere.
    Sample,
    /// The disk: told of what changes, and telling how that goes.
    Kept {
        tasks: Sender<Task>,
        news: async_channel::Receiver<News>,
        /// And what's online, the same way.
        asks: Sender<Ask>,
        heard: async_channel::Receiver<Heard>,
    },
}

/// How what's kept is doing.
enum Kept {
    Sample,
    Opening,
    Saved,
    /// Something's not written yet: it's being tried again.
    Unsaved,
    Failed(StoreError),
}

/// How the window lays out, by its width.
#[derive(Clone, Copy, PartialEq)]
enum Room {
    /// One thing at a time, the calendars a sheet.
    Phone,
    /// The sidebar put away until it's asked for, so a week has the width.
    Narrow,
    Wide,
}

impl Room {
    fn of(width: f32) -> Room {
        // A week needs seven columns and a time gutter. Keep its layout
        // separate from the toolkit's navigation and dialog thresholds.
        const WEEK: f32 = 700.;
        const WITH_SIDEBAR: f32 = 940.;
        if width < WEEK { Room::Phone }
        else if width < WITH_SIDEBAR { Room::Narrow }
        else { Room::Wide }
    }
}

/// The card that's open over the page, beside what it's about.
#[derive(Clone, Copy, PartialEq)]
enum Card {
    Event(usize),
    /// The event being written.
    Draft,
}

/// The dialog that's open.
#[derive(Clone, Copy, PartialEq)]
enum Open {
    /// The event being written, where there's no room for a card.
    Draft,
    /// Which of a series what's been written changes.
    Scope,
    /// How much of a series to delete.
    Delete(usize),
    /// The calendars, where there's no sidebar for them.
    Calendars,
    /// An event, where there's no room for a card beside it.
    Event(usize),
    Shortcuts,
    About,
    NewCalendar,
    DeleteCalendar,
    Settings,
    Invitations,
    /// The events in a file, before they're added.
    Import,
    /// Signing in to an account calendars come from, and leaving it.
    SignIn,
    Disconnect,
}

/// What a swipe has moved.
#[derive(Clone, Copy, PartialEq)]
enum Swiped {
    Hours,
    Strip,
}

/// What a chooser's menu chooses.
#[derive(Clone, Copy, PartialEq)]
enum Choice {
    Calendar,
    Alert,
    Repeat,
    /// What a repeat put together by hand counts in, and the day of the
    /// month it's on.
    Unit,
    MonthDay,
    /// Where a file's events go.
    Into,
    Zone,
    Setting(Setting),
}

/// The day or time being picked.
#[derive(Clone, Copy, PartialEq)]
enum Picking {
    First,
    Last,
    Until,
    /// The time it starts, and the one it ends.
    From,
    To,
}

/// Something just done, not sent anywhere for as long as there's a toast to
/// undo it.
struct Undoable {
    toast: ToastId,
    what: Done,
}

enum Done {
    /// An event as it was before, and as it was left: deleted, one of a
    /// series gone, or an invitation declined.
    Changed(Box<(Event, Option<Event>)>),
    /// Events added out of a file.
    Added(HashSet<EventId>),
}

impl Undoable {
    fn is_about(&self, id: &EventId) -> bool {
        match &self.what {
            Done::Changed(event) => event.0.id == *id,
            Done::Added(ids) => ids.contains(id),
        }
    }
}

/// Something open or closed, and where it opens from: kept once closed, to
/// be drawn as it fades.
struct Shown<T> {
    what: Option<T>,
    from: Bounds<Pixels>,
    open: bool,
}

impl<T> Shown<T> {
    fn new() -> Self {
        Shown {
            what: None,
            from: Bounds::default(),
            open: false,
        }
    }

    fn show(&mut self, what: T, from: Bounds<Pixels>) {
        *self = Shown {
            what: Some(what),
            from,
            open: true,
        };
    }
}

/// The events and the calendars they're in, which say how they look.
type Listed = (Rc<Vec<Entry>>, Vec<Source>);

/// The events listed: the agenda, or what a search found.
pub(super) struct Listing {
    /// Each day's, by their places among the entries.
    pub days: Vec<(Date, Vec<usize>)>,
    pub count: usize,
    /// How many of the days are still to come: the others are under a heading.
    pub coming: usize,
}

/// What a listing goes by: the words, the day it's from, today and the events.
type ListingKey = (String, Date, Date, Listed);

/// Time zones by name, with what's said of each, and what they go by: those there are
/// besides the usual ones, and when.
type Zones = Rc<[(String, skaera::SharedString)]>;
type ZonesKey = ([Option<String>; 3], DateTime);

pub struct Diary {
    /// All there is. What's below it is made from it, by `list`.
    book: Book,
    kept: Kept,
    tasks: Option<Sender<Task>>,
    writes: Cell<u64>,
    closing: Option<u64>,
    asks: Option<Sender<Ask>>,
    online: accounts::Online,
    settings: Settings,
    settings_page: Page,
    settings_scroll: ScrollHandle,
    settings_bar: ScrollBar,
    /// The reader's zone.
    here: TimeZone,
    sources: Vec<Source>,
    /// The days series are worked out for.
    reach: (Date, Date),
    /// What each time an event happens is called, for as long as the window
    /// is open.
    numbers: HashMap<(EventId, DateTime), usize>,
    /// Every event, and series within reach. Shared with what was drawn from them, so changing one makes a new
    /// list, told apart at a glance.
    entries: Rc<Vec<Entry>>,
    /// Them as the views draw them, and what they were made from.
    events: RefCell<Option<(Listed, Rc<[CalendarEvent]>)>>,
    /// The same of those that are listed, which a search goes through every event for.
    listing: RefCell<Option<(ListingKey, Rc<Listing>)>>,
    /// The time zones there's a choice of, and what they were made from: each has its
    /// hours from UTC on a day looked up, too much to do again as its menu scrolls.
    zones: RefCell<Option<(ZonesKey, Zones)>>,
    /// How many of them are drawn: more as the list is scrolled to its end.
    listed: Cell<usize>,
    now: DateTime,
    /// Where the keyboard is in the events, and with it what's shown.
    cursor: CalendarCursor,
    view: View,
    /// Whether the sidebar is out, once that's been said: until then it's
    /// out where there's room.
    flap: Option<bool>,
    /// Whether the window is a phone's width, as last drawn.
    phone: bool,
    /// Whether it's no higher than a phone lying on its side.
    low: bool,
    /// The first of the two days a phone shows, and the first row of the
    /// months'.
    from: Date,
    top: Date,
    /// Whether the month has been drawn, and so where today is in it is known.
    fitted: bool,
    /// Where the swipes have got to: through weeks, a phone's strip of
    /// days, and a month's rows.
    hours: PagerState,
    strip: PagerState,
    rows: PagerState,
    /// The month the sidebar's days have got to, looking ahead of what the
    /// events show.
    browsing: Option<Date>,
    /// The day a month opened in the week, to go back to and on from again.
    opened: Option<Date>,
    card: Shown<Card>,
    /// The event being written: a new one, or a change to one. It's kept once
    /// it's left, to be drawn as it fades and to go back to.
    draft: Option<Draft>,
    /// The toast that goes back to it.
    left: Option<ToastId>,
    /// Keeps it on the disk, once the typing has paused.
    keeping: Option<skaera::Task<()>>,
    /// Where the button that adds one is drawn.
    plus: Rc<Cell<Bounds<Pixels>>>,
    open: Option<Open>,
    dialog: Presence<Open>,
    /// What iCloud had other ideas about, and what can be undone.
    toasts: Entity<Toasts>,
    done: Option<Undoable>,
    choosing: Shown<Choice>,
    /// Why what was written couldn't be kept.
    refused: Option<String>,
    /// The day being picked, and where its month has got to.
    picking: Option<Picking>,
    /// What had the keyboard as it opened.
    picked_from: Option<FocusHandle>,
    picked: Date,
    /// The calendar being made, as far as it's got.
    making: Option<accounts::Making>,
    /// A file to open once there's somewhere to put what's in it, and one
    /// that's open.
    files: std::collections::VecDeque<PathBuf>,
    reading_file: bool,
    importing: Option<files::Importing>,
    /// Those times an event the reader's been asked to and not answered next
    /// happens, by when.
    waiting: Vec<usize>,
    /// The name of the calendar being made, or of the one whose card is open,
    /// and the one that may be deleted.
    naming: Entity<TextInput>,
    deleting: Option<CalendarId>,
    /// The calendar whose card is open, the colour as the sliders
    /// have it, and whether they're out.
    colouring: Option<usize>,
    /// The calendar the pointer is on, whose colour shows.
    over_source: Option<usize>,
    colour: Hsla,
    mixing: bool,
    searching: bool,
    /// Whether the focus ring showed as the search opened.
    lit_before: bool,
    search: Entity<TextInput>,
    scroll: ScrollHandle,
    bar: ScrollBar,
    list_scroll: ScrollHandle,
    list_bar: ScrollBar,
    side_scroll: ScrollHandle,
    side_bar: ScrollBar,
    /// What the keyboard can be on: the whole window, the sidebar, a month
    /// or a week, the first of the events listed, and the small months.
    surface: FocusHandle,
    side: FocusHandle,
    page: FocusHandle,
    first: FocusHandle,
    days: FocusHandle,
    picker_days: FocusHandle,
    /// Whether a far-off month is being turned to.
    far: CalendarWheels,
    /// Where a time's wheels have got to.
    wheels: TimeWheelState,
    /// Whether the keyboard's on the screen. It comes up only when a field is tapped, and a
    /// time is turned to rather than typed.
    types_on_screen: bool,
    /// Whether a finger was used last: times are turned to on wheels rather than typed.
    touched: bool,
    ring: Ring,
}

/// Where the device is.
fn time_zone() -> TimeZone {
    // An app on iOS can't be sure of reading the file that says so elsewhere.
    #[cfg(target_os = "ios")]
    if let Ok(zone) = TimeZone::get(&skaera::ios::time_zone()) {
        return zone;
    }
    TimeZone::system()
}

/// The time by a clock in `zone`.
fn time_in(zone: &TimeZone) -> DateTime {
    jiff::Timestamp::now()
        .to_zoned_datetime(zone.clone())
        .datetime()
}

fn plus(date: Date, days: i32) -> Date {
    date.saturating_add(jiff::Span::new().days(days))
}

/// How many days on from `from` `to` is.
fn days_on(from: Date, to: Date) -> i32 {
    from.duration_until(to).as_hours() as i32 / 24
}

impl Diary {
    /// Opens on `view`, or without one on what's set, and then on the events
    /// in `file`.
    pub fn new(
        from: From,
        view: Option<View>,
        file: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| TextInput::new("", "Search events", cx));
        cx.subscribe_in(&search, window, |diary, field, event, window, cx| {
            match event {
                // Escape empties the search, then closes it.
                TextInputEvent::Cancelled if search::escape(field, cx) => {
                    diary.set_searching(false, window, cx);
                }
                // To the first it found.
                TextInputEvent::Submitted if diary.lists_any(cx) => {
                    window.focus(&diary.first);
                }
                _ => {}
            }
            cx.notify();
        })
        .detach();
        cx.observe(&search, |_, _, cx| cx.notify()).detach();
        // Its keyboard put away with nothing to find, on a phone.
        cx.on_blur(&search.focus_handle(cx), window, |diary, window, cx| {
            let empty = diary.search.read(cx).text().is_empty();
            if window.types_on_screen() && empty && diary.open.is_none() {
                diary.leave_search(window, cx);
                cx.notify();
            }
        })
        .detach();
        let close = Self::act(cx, Self::request_close);
        window.on_window_should_close(cx, move |window, cx| {
            close(window, cx);
            false
        });
        // However it's closed: by its keys, or with its window.
        cx.on_release(|diary, cx| diary.keep_draft(cx)).detach();
        cx.on_app_quit(|diary, cx| {
            diary.keep_draft(cx);
            async {}
        })
        .detach();
        let scroll = ScrollHandle::new();
        WeekView::scroll_to(&scroll, Time::constant(7, 0, 0, 0));
        let ring = Ring::default();
        ring.follow_focus(true);
        let here = time_zone();
        let naming = Self::naming_field(window, cx);
        let (kept, tasks, asks, now) = match from {
            From::Sample => (Kept::Sample, None, None, sample::NOW),
            From::Kept {
                tasks,
                news,
                asks,
                heard,
            } => {
                Self::hear(news, view.is_none(), window, cx);
                Self::hear_online(heard, window, cx);
                Self::watch_clock(window, cx);
                (Kept::Opening, Some(tasks), Some(asks), time_in(&here))
            }
        };
        let today = now.date();
        let toasts = cx.new(|_| Toasts::new(Duration::from_secs(8)));
        cx.observe(&toasts, |diary, toasts, cx| {
            let showing = toasts.read(cx).current().map(|(id, _)| id);
            let gone = |done: &mut Undoable| Some(done.toast) != showing;
            if diary.done.take_if(gone).is_some() {
                diary.send_changes();
            }
            // One that's not gone back to is let go of.
            if diary.left.take_if(|left| Some(*left) != showing).is_some() {
                diary.keep_draft(cx);
            }
        })
        .detach();
        let mut diary = Diary {
            book: Book::default(),
            kept,
            tasks,
            writes: Cell::new(0),
            closing: None,
            asks,
            online: accounts::Online::default(),
            settings: Settings::default(),
            settings_page: Page::General,
            settings_scroll: ScrollHandle::new(),
            settings_bar: ScrollBar::default(),
            here,
            sources: Vec::new(),
            reach: (today, today),
            numbers: HashMap::new(),
            entries: Rc::default(),
            events: RefCell::default(),
            listing: RefCell::default(),
            zones: RefCell::default(),
            listed: Cell::default(),
            now,
            cursor: CalendarCursor::day(today),
            view: view.unwrap_or(Settings::default().opens_on),
            flap: None,
            phone: false,
            low: false,
            from: today,
            top: today.first_of_month(),
            fitted: false,
            hours: PagerState::default(),
            strip: PagerState::default(),
            rows: PagerState::rows(),
            browsing: None,
            opened: None,
            card: Shown::new(),
            draft: None,
            left: None,
            keeping: None,
            plus: Rc::default(),
            open: None,
            dialog: Presence::default(),
            toasts,
            done: None,
            choosing: Shown::new(),
            refused: None,
            picking: None,
            picked_from: None,
            picked: today,
            naming,
            deleting: None,
            making: None,
            files: file.into_iter().collect(),
            reading_file: false,
            importing: None,
            waiting: Vec::new(),
            colouring: None,
            over_source: None,
            colour: Hsla::default(),
            mixing: false,
            searching: false,
            lit_before: false,
            search,
            scroll,
            bar: ScrollBar::default(),
            list_scroll: ScrollHandle::new(),
            list_bar: ScrollBar::default(),
            side_scroll: ScrollHandle::new(),
            side_bar: ScrollBar::default(),
            surface: cx.focus_handle(),
            side: cx.focus_handle(),
            page: cx.focus_handle(),
            first: cx.focus_handle().tab_stop(true),
            days: cx.focus_handle(),
            picker_days: cx.focus_handle(),
            far: CalendarWheels::default(),
            wheels: TimeWheelState::default(),
            types_on_screen: false,
            touched: false,
            ring,
        };
        if matches!(diary.kept, Kept::Sample) {
            diary.book = sample::book();
        }
        diary.list();
        if diary.can_set() {
            diary.open_waiting_file(window, cx);
        }
        diary.focus_events(window, cx);
        diary
    }

    /// Listens to how what's kept is doing, `opening` on the view that's set.
    fn hear(
        news: async_channel::Receiver<News>,
        opening: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |diary, cx| {
            while let Ok(news) = news.recv().await {
                let heard = diary.update_in(cx, |diary, window, cx| {
                    match news {
                        News::Loaded(book, progress, settings) => {
                            let accounts = book.accounts.clone();
                            diary.ask(Ask::Start {
                                accounts,
                                progress,
                                unsent: book.unsent.clone(),
                            });
                            diary.book = book;
                            diary.kept = Kept::Saved;
                            diary.settings = settings;
                            if opening {
                                diary.open_view(diary.settings.opens_on, diary.today());
                            }
                            diary.list();
                            diary.offer_unfinished(window, cx);
                            diary.open_waiting_file(window, cx);
                        }
                        #[cfg(target_os = "linux")]
                        News::Open(file) => {
                            // A new launch has asked this window to stay open.
                            diary.closing = None;
                            diary.files.push_back(file);
                            window.activate_window();
                        }
                        News::Saved(true) => diary.kept = Kept::Saved,
                        News::Saved(false) => diary.kept = Kept::Unsaved,
                        News::Failed(error) => diary.kept = Kept::Failed(error),
                    }
                    // Another view may be there now, or the first events.
                    if diary.page.is_focused(window) || diary.surface.is_focused(window) {
                        diary.focus_events(window, cx);
                    }
                    cx.notify();
                });
                if heard.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// Keeps up with the time, and says what's coming.
    fn watch_clock(window: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |diary, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let ticked = diary.update(cx, |diary, cx| {
                    // Taken somewhere else, or the clocks changed.
                    let here = time_zone();
                    let moved = here != diary.here;
                    if moved {
                        diary.here = here;
                        diary.list();
                    }
                    let (since, now) = (diary.now, time_in(&diary.here));
                    let minute = |at: DateTime| (at.date(), at.hour(), at.minute());
                    if minute(since) == minute(now) && !moved {
                        return;
                    }
                    diary.now = now;
                    diary.waiting = diary.waiting_now();
                    #[cfg(target_os = "linux")]
                    {
                        // Not all that were missed while asleep, at once.
                        let since =
                            since.max(now.saturating_sub(jiff::Span::new().minutes(MISSED)));
                        let due = diary.due(&diary.entries, since, now);
                        if !due.is_empty() && !moved {
                            cx.background_executor()
                                .spawn(reminders::show(due))
                                .detach();
                        }
                    }
                    // As some have been shown, there's room for others.
                    #[cfg(target_os = "ios")]
                    diary.set_reminders();
                    cx.notify();
                });
                if ticked.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// Lists the calendars and events again, from the book.
    fn list(&mut self) {
        let day = self.shown_day();
        self.reach = (plus(day, -REACH), plus(day, REACH));
        self.sources = self.sources_now();
        // One that happens once is always there, to be found by a search.
        let (from, to) = self.reach;
        let mut all = self
            .book
            .between(Date::MIN, Date::MAX, &self.here, |event| {
                event.repeat.is_none()
            });
        let series = self
            .book
            .between(from, to, &self.here, |event| event.repeat.is_some());
        all.extend(series);
        self.entries = Rc::new(self.entries_of(all));
        self.waiting = self.waiting_now();
        #[cfg(target_os = "ios")]
        self.set_reminders();
    }

    /// What's to be said of `entries` after `since`, up to `now`. Ticked or not, but
    /// nothing of a source that's hidden.
    fn due(&self, entries: &[Entry], since: DateTime, now: DateTime) -> Vec<Reminder> {
        let entries = entries.iter();
        let entries = entries.filter(|one| !self.sources[one.calendar].hidden && !one.declined());
        reminders::due(entries, self.settings.clock(), since, now)
    }

    /// Gives iOS the reminders of the weeks to come, wherever the page is.
    #[cfg(target_os = "ios")]
    fn set_reminders(&mut self) {
        // Neither those of a made-up December, nor none before the book is read.
        if matches!(self.kept, Kept::Sample | Kept::Opening) {
            return;
        }
        let (now, today) = (self.now, self.now.date());
        // An alert may be weeks before its event.
        let coming = self
            .book
            .between(today, plus(today, REMINDED), &self.here, |_| true);
        let coming = self.entries_of(coming);
        let until = plus(today, REMINDED).at(0, 0, 0, 0);
        reminders::set_ahead(self.due(&coming, now, until), &self.here);
    }

    /// Each time something happens, as it's drawn.
    fn entries_of(&mut self, all: Vec<Occurrence>) -> Vec<Entry> {
        let places: HashMap<_, _> = self
            .sources
            .iter()
            .enumerate()
            .map(|(at, source)| (&source.id, at))
            .collect();
        let events = self.book.events.iter().filter_map(|event| {
            // One whose calendar has gone can't be shown.
            Some((&event.id, (event, *places.get(&event.calendar)?)))
        });
        let events: HashMap<_, _> = events.collect();
        let entries = all.into_iter().filter_map(|one| {
            let &(event, calendar) = events.get(&one.event)?;
            let next = self.numbers.len();
            let id = *self
                .numbers
                .entry((one.event.clone(), one.at))
                .or_insert(next);
            Some(Entry::of(id, one, event, calendar))
        });
        entries.collect()
    }

    fn sources_now(&self) -> Vec<Source> {
        let calendars = self.book.calendars.iter();
        calendars
            .map(|calendar| Source::of(calendar, &self.settings))
            .collect()
    }

    /// The day weeks start on.
    fn starts(&self) -> Weekday {
        self.settings.week_starts.day()
    }

    /// The first day of `date`'s week.
    fn week_of(&self, date: Date) -> Date {
        WeekView::start(date, self.starts())
    }

    /// The day that's shown, or one of them.
    fn shown_day(&self) -> Date {
        match self.view {
            View::Month => self.top,
            View::Week if self.phone => self.from,
            _ => self.cursor.date,
        }
    }

    /// Works series out further, if what's shown is near the end of them.
    fn reach_on(&mut self) {
        let (day, (from, to)) = (self.shown_day(), self.reach);
        if day < plus(from, NEAR) || day > plus(to, -NEAR) {
            self.list();
        }
    }

    /// A previous "saved" may predate the very last edit. Ask the writer
    /// behind that edit and keep the window responsive while it answers.
    fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.kept, Kept::Saved | Kept::Unsaved) {
            window.remove_window();
            return;
        }
        if self.closing.is_some() {
            return;
        }
        self.keep_draft(cx);
        let (send, reply) = async_channel::bounded(1);
        self.send(Task::Check(send));
        let writes = self.writes.get();
        self.closing = Some(writes);
        cx.spawn_in(window, async move |diary, cx| {
            let saved = reply.recv().await == Ok(true);
            let _ = diary.update_in(cx, |diary, window, cx| {
                if diary.closing != Some(writes) {
                    return;
                }
                diary.closing = None;
                diary.keep_draft(cx);
                if !saved {
                    diary.kept = Kept::Unsaved;
                    let toast = Toast::new("Couldn’t save your changes")
                        .detail("Leave Henday open while it tries again")
                        .failed();
                    // Replacing Continue ordinarily discards the draft. Keep
                    // it available until the reader decides what to do.
                    if diary.left.is_some() {
                        let toast = toast.action("write-on", "Continue");
                        diary.left =
                            Some(diary.toasts.update(cx, |toasts, cx| toasts.push(toast, cx)));
                    } else {
                        diary.toasts.update(cx, |toasts, cx| toasts.push(toast, cx));
                    }
                    cx.notify();
                } else if diary.writes.get() == writes {
                    window.remove_window();
                } else {
                    // An edit or sync arrived while the first save was pending.
                    diary.request_close(window, cx);
                }
            });
        })
        .detach();
    }

    fn send(&self, task: Task) {
        if let Some(tasks) = &self.tasks {
            // Gone only if it couldn't be opened, which is said already.
            self.writes.set(self.writes.get().wrapping_add(1));
            let _ = tasks.send(task);
        }
    }

    /// Has what the reader changed kept, and sent where it's kept online.
    fn changed(&self, changes: Vec<Change>) {
        self.send(Task::Events(changes, self.book.unsent.clone()));
        self.send_changes();
    }

    /// Has all that's to be sent online sent, but for what was only just
    /// done and can be undone: undone before it's gone there, nothing of it is lost.
    fn send_changes(&self) {
        let unsent = self.book.unsent.iter();
        let unsent = unsent.filter(|one| {
            let done = self.done.as_ref();
            !done.is_some_and(|done| done.is_about(&one.id))
        });
        self.ask(Ask::Send(unsent.cloned().collect()));
    }

    /// Shows a calendar, or puts it away.
    fn show_source(&mut self, at: usize, shown: bool) {
        if self.book.calendars[at].shown != shown {
            self.book.calendars[at].shown = shown;
            self.calendars_changed();
        }
    }

    fn calendars_changed(&mut self) {
        self.sources = self.sources_now();
        self.send(Task::Calendars(self.book.calendars.clone()));
    }

    /// Lists everything again after calendars came or went, with what was
    /// about one of them still about the same one.
    fn relist(&mut self) {
        let was: Vec<_> = self.sources.iter().map(|one| one.id.clone()).collect();
        self.list();
        let now = |at: usize| {
            self.sources
                .iter()
                .position(|one| was.get(at) == Some(&one.id))
        };
        self.colouring = self.colouring.and_then(now);
        let own = self.sources.iter().position(Source::takes_events);
        // With nowhere left for it there's no adding it.
        self.importing = self.importing.take().and_then(|mut file| {
            file.into = now(file.into).or(own)?;
            Some(file)
        });
        self.draft = self.draft.take().and_then(|mut draft| {
            draft.calendar = now(draft.calendar).or(own)?;
            Some(draft)
        });
    }

    /// A handler that changes the diary.
    fn on<E: 'static, F: Fn(&mut Diary, &E) + 'static>(
        cx: &Context<Self>,
        change: F,
    ) -> impl Fn(&E, &mut Window, &mut App) + use<E, F> + 'static {
        let diary = cx.entity().downgrade();
        move |event, _, cx| {
            let _ = diary.update(cx, |diary, cx| {
                change(diary, event);
                cx.notify();
            });
        }
    }

    /// One that needs the window too, given nothing.
    fn act<F: Fn(&mut Diary, &mut Window, &mut Context<Diary>) + 'static>(
        cx: &Context<Self>,
        act: F,
    ) -> impl Fn(&mut Window, &mut App) + use<F> + 'static {
        let diary = cx.entity().downgrade();
        move |window, cx| {
            let _ = diary.update(cx, |diary, cx| {
                act(diary, window, cx);
                cx.notify();
            });
        }
    }

    fn today(&self) -> Date {
        self.now.date()
    }

    /// Moves the cursor, and what's shown to where it is, sliding there.
    fn move_to(&mut self, at: &CalendarCursor) {
        let from = match (self.from..=plus(self.from, 1)).contains(&at.date) {
            true => self.from,
            false => at.date,
        };
        self.place(at, from, self.top_for(at.date), None);
    }

    /// Puts the cursor `at` a day, with a phone's two days `from` another.
    /// What was `swiped` there is in its place already: the rest slides.
    fn place(&mut self, at: &CalendarCursor, from: Date, top: Date, swiped: Option<Swiped>) {
        let (old, old_from, old_top) = (self.cursor.date, self.from, self.top);
        self.cursor = at.clone();
        self.from = from;
        self.browsing = None;
        self.top = top;
        // Further off than a week it's a week they slide by: enough to say
        // which way.
        let hours = match self.phone {
            true => days_on(old_from, from).clamp(-7, 7),
            false => days_on(self.week_of(old), self.week_of(at.date)).signum(),
        };
        let strip = days_on(self.week_of(old_from), self.week_of(from)).signum();
        let rows = MonthView::rows_between(old_top, self.top, self.starts());
        if hours != 0 && swiped != Some(Swiped::Hours) {
            self.hours.slide_through(hours);
        }
        if strip != 0 && swiped != Some(Swiped::Strip) {
            self.strip.slide(strip);
        }
        if rows != 0 {
            self.rows.slide(rows);
        }
    }

    /// Goes on by a swipe over the hours: by weeks, or on a phone by days.
    fn turn_hours(&mut self, days: i32) {
        let (date, from) = (plus(self.cursor.date, days), plus(self.from, days));
        let from = if self.phone { from } else { date };
        let top = self.top_for(date);
        self.place(&CalendarCursor::day(date), from, top, Some(Swiped::Hours));
    }

    /// Goes on by a swipe over a phone's strip: a week.
    fn turn_strip(&mut self, by: i32) {
        let (date, from) = (plus(self.cursor.date, by * 7), plus(self.from, by * 7));
        let top = self.top_for(date);
        self.place(&CalendarCursor::day(date), from, top, Some(Swiped::Strip));
    }

    /// The first row a month shows with `date` in sight: the one it does
    /// already, or its month's.
    fn top_for(&self, date: Date) -> Date {
        match MonthView::in_sight(self.top, &self.rows, date, self.starts()) {
            true => self.top_with(self.top, date),
            false => self.top_with(date.first_of_month(), date),
        }
    }

    /// `top`, or as far on from it as has all of `date`'s week clear of the tabs.
    fn top_with(&self, top: Date, date: Date) -> Date {
        MonthView::first_with(top, &self.rows, date, self.starts())
    }

    /// To a day, and its month: chosen from outside what's shown.
    fn go_to(&mut self, date: Date) {
        let top = self.top_with(date.first_of_month(), date);
        let there = self.top == top;
        self.place(&CalendarCursor::day(date), date, top, None);
        if there {
            // It may have been left part way through a week.
            self.rows.slide(0);
        }
        self.list_scroll.set_offset(skaera::point(px(0.), px(0.)));
    }

    /// Whether the events are listed: the agenda, or what a search found.
    fn lists(&self, cx: &App) -> bool {
        self.view == View::Agenda || self.found(cx)
    }

    /// Whether what a search found is shown, in place of the view. A phone lists what's
    /// coming until there's something to find: its keyboard leaves no room for a month.
    fn found(&self, cx: &App) -> bool {
        self.searching && (self.phone || !self.search.read(cx).text().trim().is_empty())
    }

    /// Whether they are, and there are any.
    fn lists_any(&self, cx: &App) -> bool {
        let words = match self.found(cx) {
            true => self.search.read(cx).text().trim(),
            false => "",
        };
        self.lists(cx) && !self.listing(words).days.is_empty()
    }

    /// Has the keyboard on the events: the month or the week, or the first
    /// that's listed. With none there, on the window, for its keys to work.
    fn focus_events(&self, window: &mut Window, cx: &App) {
        window.focus(match self.lists(cx) {
            _ if matches!(self.kept, Kept::Failed(_)) => &self.surface,
            false => &self.page,
            true if self.lists_any(cx) => &self.first,
            true => &self.surface,
        });
    }

    /// Has the cursor off an event that's gone from sight: deleted, declined,
    /// moved, or in a calendar that's hidden.
    fn check_cursor(&mut self) {
        let CalendarPlace::Event(id) = &self.cursor.place else {
            return;
        };
        let there = self.shown().any(|entry| {
            let (first, last) = entry.days();
            id.parse() == Ok(entry.id) && (first..=last).contains(&self.cursor.date)
        });
        if !there {
            self.cursor.place = CalendarPlace::Day;
        }
    }

    fn show_view(&mut self, view: View) {
        self.opened = None;
        // From a month looked through without choosing a day, that month.
        let date = match self.view {
            View::Month
                if !MonthView::in_sight(self.top, &self.rows, self.cursor.date, self.starts()) =>
            {
                MonthView::month_from(self.top, self.starts()).first_of_month()
            }
            _ => self.cursor.date,
        };
        self.open_view(view, date);
    }

    /// Another view, chosen from the bar or by its key: what was found makes way for it.
    fn choose_view(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_search(window, cx);
        self.show_view(view);
    }

    /// Closes the search, if it's open.
    fn leave_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.searching {
            self.set_searching(false, window, cx);
        }
    }

    /// Another view, in its place at once: it fades in, so there's nothing to slide from.
    fn open_view(&mut self, view: View, date: Date) {
        self.view = view;
        self.go_to(date);
        for pager in [&self.hours, &self.strip, &self.rows] {
            pager.rest();
        }
    }

    /// Goes on or back by what's shown: a month, or a week's days.
    fn step(&mut self, by: i32) {
        let date = self.cursor.date;
        self.go_to(match self.view {
            View::Week => plus(date, by * 7),
            View::Month => MonthView::month_from(self.top, self.starts())
                .first_of_month()
                .saturating_add(jiff::Span::new().months(by)),
            View::Agenda => date
                .first_of_month()
                .saturating_add(jiff::Span::new().months(by)),
        });
    }

    /// The days a week view shows: a phone has the width for two.
    fn week(&self, room: Room) -> (Date, usize) {
        match room {
            Room::Phone => (self.from, 2),
            _ => (self.week_of(self.cursor.date), 7),
        }
    }

    fn flap_out(&self, room: Room) -> bool {
        self.flap.unwrap_or(room == Room::Wide)
    }

    fn entry(&self, id: usize) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    fn listed_from(&self) -> Listed {
        (self.entries.clone(), self.sources.clone())
    }

    /// The events shown, as the views draw them.
    fn events(&self) -> Rc<[CalendarEvent]> {
        let from = self.listed_from();
        let mut made = self.events.borrow_mut();
        if let Some((before, events)) = &*made
            && *before == from
        {
            return events.clone();
        }
        let (first, last) = self.reach;
        let events = self.shown().filter(|entry| {
            let days = entry.days();
            days.0 <= last && days.1 >= first
        });
        let events = events.map(|entry| entry.event(&self.sources)).collect();
        let (_, events) = made.insert((from, events));
        events.clone()
    }

    /// The events of the calendars that are seen, but for those the reader
    /// isn't going to.
    fn shown(&self) -> impl Iterator<Item = &Entry> {
        self.entries
            .iter()
            .filter(|entry| self.sources[entry.calendar].seen() && !entry.declined())
    }

    fn see(&mut self, id: usize, from: Bounds<Pixels>) {
        match self.phone {
            true => self.show_dialog(Open::Event(id)),
            false => self.card.show(Card::Event(id), from),
        }
    }

    /// Starts adding an event at `start`, in a card by `from`.
    fn add(
        &mut self,
        start: DateTime,
        from: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // With none to put it in there's nowhere to put it, so that's first:
        // making one, or having those that are hidden back.
        let Some(calendar) = self.new_in() else {
            if self.can_set() {
                match self.sources.iter().any(|source| source.writable) {
                    true => self.show_settings(Page::Sources),
                    false => self.new_calendar(Group::Mine, cx),
                }
                cx.notify();
            }
            return;
        };
        let draft = Draft::new(start, self.zone_here(), calendar, &self.settings, cx);
        self.write(draft, from, window, cx);
    }

    /// Opens what's to be written: in a card by `from`, or a phone's sheet.
    fn write(
        &mut self,
        draft: Draft,
        from: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.watch(&draft, window, cx);
        (self.refused, self.picking, self.picked_from) = (None, None, None);
        if let Some(left) = self.left.take() {
            self.toasts
                .update(cx, |toasts, cx| toasts.dismiss(left, cx));
        }
        if self.phone {
            self.show_dialog(Open::Draft);
        } else {
            // One that's open already won't look for its first field again.
            if self.card.open {
                window.focus(&draft.title.focus_handle(cx));
            }
            self.card.show(Card::Draft, from);
        }
        self.draft = Some(draft);
        cx.notify();
    }

    /// Goes back to what was being written, with all of it as it was left.
    fn write_on(&mut self) {
        if self.draft.is_none() {
            return;
        }
        if self.phone {
            self.show_dialog(Open::Draft);
        } else {
            self.close_dialog();
            self.card.what = Some(Card::Draft);
            self.card.open = true;
        }
    }

    /// Goes back to the one that was left, whose toast that puts away.
    fn go_on(&mut self, cx: &mut Context<Self>) {
        self.refused = None;
        if let Some(left) = self.left.take() {
            self.toasts
                .update(cx, |toasts, cx| toasts.dismiss(left, cx));
        }
        // From before Henday closed, there's nothing it was opened by.
        if self.card.from == Bounds::default() {
            self.card.from = self.plus.get();
        }
        self.write_on();
        cx.notify();
    }

    /// Whether the draft is open, or was just left and can be gone back to.
    fn is_writing(&self) -> bool {
        let card = self.card.open && self.card.what == Some(Card::Draft);
        card || matches!(self.open, Some(Open::Draft | Open::Scope)) || self.left.is_some()
    }

    /// Has the draft on the disk as it is now, or none there once it's been
    /// saved or let go of.
    fn keep_draft(&mut self, cx: &App) {
        if !self.can_set() {
            return;
        }
        let draft = self.draft.as_ref().filter(|_| self.is_writing());
        let unfinished = draft
            .filter(|draft| draft.is_changed(cx))
            .and_then(|draft| {
                // Known by its number even where it's too far off to be listed.
                let its = |id| self.numbers.iter().find(|(_, number)| **number == id);
                let event = draft.id.and_then(its).map(|(which, _)| which.clone());
                let calendar = self.sources.get(draft.calendar)?.id.clone();
                Some(Box::new(draft.unfinished(event, calendar, cx)))
            });
        self.set(|settings| settings.unfinished = unfinished);
    }

    /// The same once the typing has paused, for when Henday isn't closed but
    /// stopped: by the computer going off, say.
    fn keep_soon(&mut self, cx: &mut Context<Self>) {
        self.keeping = Some(cx.spawn(async move |diary, cx| {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let _ = diary.update(cx, |diary, cx| diary.keep_draft(cx));
        }));
    }

    /// Says what was being written when Henday closed, to go on with. It
    /// stays till that's answered.
    fn offer_unfinished(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(left) = self.settings.unfinished.clone() else {
            return;
        };
        let same = |source: &Source| source.id == left.calendar && source.writable;
        let Some(calendar) = self.sources.iter().position(same).or(self.new_in()) else {
            return;
        };
        let mut id = None;
        if let Some((event, at)) = &left.event {
            let is_it = |entry: &&Entry| entry.one.event == *event && entry.one.at == *at;
            if !self.entries.iter().any(|entry| is_it(&entry))
                && self.book.events.iter().any(|there| there.id == *event)
            {
                // One of a series that's further off than those listed.
                self.go_to(at.date());
                self.list();
            }
            id = self.entries.iter().find(is_it).map(|entry| entry.id);
        }
        // The event may have gone since. What was written still can be added.
        let entry = id.and_then(|id| self.entry(id));
        let draft = Draft::again(*left, entry, calendar, self.settings.clock(), cx);
        self.watch(&draft, window, cx);
        self.draft = Some(draft);
        self.say_left(true, cx);
    }

    /// Closed without being kept, it can be gone back to for a few seconds.
    fn leave_draft(&mut self, cx: &mut Context<Self>) {
        if self
            .draft
            .as_ref()
            .is_some_and(|draft| draft.is_changed(cx))
        {
            self.say_left(false, cx);
        }
        self.keep_draft(cx);
    }

    /// Says the draft came to nothing, with a way back to it: for a while, or
    /// till that's answered.
    fn say_left(&mut self, stays: bool, cx: &mut Context<Self>) {
        let Some(draft) = &self.draft else {
            return;
        };
        let title = match draft.id {
            Some(id) => {
                let was = self.entry(id).map(|entry| entry.title.clone());
                format!("“{}” wasn’t changed", was.unwrap_or_default())
            }
            None => format!("“{}” wasn’t added", draft.name(cx)),
        };
        let toast = Toast::new(title).action("write-on", "Continue");
        let toast = if stays { toast.stays() } else { toast };
        self.left = Some(self.toasts.update(cx, |toasts, cx| toasts.push(toast, cx)));
        cx.notify();
    }

    /// Adds one on the day the cursor is on, from the next full hour, or in
    /// the night from the morning.
    fn add_that_day(&mut self, from: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let (chosen, shown) = (self.cursor.date, self.month_shown());
        let date = match self.view {
            // Unless it's been scrolled away from.
            View::Month if (chosen.year(), chosen.month()) != (shown.year(), shown.month()) => {
                shown.first_of_month()
            }
            View::Week if self.phone && !(self.from..=plus(self.from, 1)).contains(&chosen) => {
                self.from
            }
            _ => chosen,
        };
        let hour = (self.now.hour() + 1).clamp(8, 23);
        self.show_hour(hour);
        self.add(date.at(hour, 0, 0, 0), from, window, cx);
    }

    /// Scrolls the day, if need be, for the hour from `hour` to be seen.
    fn show_hour(&self, hour: i8) {
        let seen = self.scroll.bounds().size.height;
        let all = seen + self.scroll.max_offset().height;
        if seen <= px(0.) {
            return;
        }
        let from = -self.scroll.offset().y / all * 24.;
        let to = from + seen / all * 24.;
        let hour_from = f32::from(hour);
        if hour_from < from || hour_from + 1. > to {
            WeekView::scroll_to(&self.scroll, Time::constant(hour - 1, 0, 0, 0));
        }
    }

    /// The same, from the button for it.
    fn add_one(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.add_that_day(self.plus.get(), window, cx);
    }

    /// Draws again as `draft` is typed, and saves it on Enter (Ctrl+Enter in
    /// its notes).
    fn watch(&self, draft: &Draft, window: &mut Window, cx: &mut Context<Self>) {
        let fields = [
            &draft.title,
            &draft.place,
            &draft.notes,
            &draft.from,
            &draft.to,
        ];
        for field in fields {
            cx.observe(field, |diary, _, cx| {
                diary.keep_soon(cx);
                cx.notify();
            })
            .detach();
            cx.subscribe_in(field, window, |diary, _, event, window, cx| {
                if *event == TextInputEvent::Submitted {
                    diary.save(window, cx);
                }
            })
            .detach();
        }
    }

    /// Changes an event, where its card is.
    fn edit(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.entry(id) else {
            return;
        };
        let draft = Draft::of(entry, self.zone_here(), self.settings.clock(), cx);
        self.write(draft, self.card.from, window, cx);
    }

    fn show_dialog(&mut self, open: Open) {
        self.card.open = false;
        self.open = Some(open);
    }

    /// The keyboard goes back to what opened it.
    fn close_dialog(&mut self) {
        self.open = None;
        self.choosing.open = false;
    }

    /// Keeps the draft, once it makes sense: asking first how much of a
    /// series it's for, if that isn't plain.
    fn save(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = &self.draft else {
            return;
        };
        if draft.when(cx).is_err() {
            return;
        }
        let (id, calendar, repeat) = (draft.id, draft.calendar, draft.repeat());
        let came = draft.came.is_some();
        let old = id.and_then(|id| self.entry(id));
        // Another rule or calendar can only be the later ones' too.
        let asks = old.is_some_and(|old| {
            let same = came || old.repeat == repeat;
            old.repeat.is_some() && same && old.calendar == calendar
        });
        match asks {
            true => self.show_dialog(Open::Scope),
            false => self.save_as(Scope::Later, cx),
        }
        cx.notify();
    }

    /// Keeps the draft for `scope` of a series, and goes to it.
    fn save_as(&mut self, scope: Scope, cx: &mut Context<Self>) {
        let Some(draft) = &self.draft else {
            return;
        };
        let Ok(when) = draft.when(cx) else {
            return;
        };
        let (id, at, repeat) = (draft.id, draft.calendar, draft.repeat());
        let (title, alert) = (draft.name(cx).to_string(), draft.alert);
        let place = draft.place.read(cx).text().trim().to_owned();
        let notes = draft.notes.read(cx).text().trim().to_owned();
        let start = when.start();
        let calendar = self.book.calendars[at].id.clone();
        let old = id.and_then(|id| self.entry(id));
        // One alone stays in its series, whatever day it's on.
        let repeat = match (scope, old.and_then(|old| old.repeat.clone())) {
            (Scope::This, Some(rule)) => Some(rule),
            _ => repeat,
        };
        let old = old.map(|entry| entry.one.clone());
        let kept = match &old {
            Some(one) => {
                let details = Details {
                    title,
                    when,
                    place,
                    notes,
                    alert,
                    ..one.details.clone()
                };
                self.book
                    .change(one, scope, &calendar, details, repeat, &self.here)
            }
            None => {
                let details = Details {
                    title,
                    when,
                    place,
                    notes,
                    alert,
                    tentative: false,
                };
                self.book.add(&calendar, details, repeat)
            }
        };
        let (event, changes) = match kept {
            Ok(kept) => kept,
            Err(error) => {
                self.refused = Some(error.to_string());
                self.write_on();
                cx.notify();
                return;
            }
        };
        self.changed(changes);
        // One in a calendar that's hidden would seem to be lost.
        self.show_source(at, true);
        self.list();
        // One changed alone is still where its rule had it.
        let entry = self.entries.iter().filter(|entry| entry.one.event == event);
        let entry = entry.min_by_key(|entry| {
            let same = old.as_ref().is_some_and(|one| one.at == entry.one.at);
            (entry.one.details.when.start() != start, !same)
        });
        if let Some((id, day)) = entry.map(|entry| (entry.id, entry.days().0)) {
            self.move_to(&CalendarCursor::event(day, id.to_string()));
        }
        self.card.open = false;
        self.close_dialog();
        self.keep_draft(cx);
        cx.notify();
    }

    /// Deletes an event, asking first how much of a series. There's no
    /// asking whether: it can be undone.
    fn ask_or_delete(&mut self, id: usize, cx: &mut Context<Self>) {
        match self.entry(id).is_some_and(|entry| entry.repeat.is_some()) {
            true => self.show_dialog(Open::Delete(id)),
            false => {
                self.delete(id, Scope::This, cx);
                self.card.open = false;
                self.close_dialog();
            }
        }
    }

    fn delete(&mut self, id: usize, scope: Scope, cx: &mut Context<Self>) {
        let Some(one) = self.entry(id).map(|entry| entry.one.clone()) else {
            return;
        };
        let Some(before) = self.book.event(&one.event).cloned() else {
            return;
        };
        match self.book.remove(&one, scope, &self.here) {
            Ok(changes) => {
                let after = self.book.event(&before.id).cloned();
                let title = format!("“{}” deleted", one.details.title);
                self.can_undo(title, Done::Changed(Box::new((before, after))), cx);
                self.changed(changes);
            }
            Err(error) => log::warn!("Couldn’t delete: {error}"),
        }
        self.list();
    }

    /// Says what was just done, to be undone for as long as that's there.
    /// Before it's sent.
    fn can_undo(&mut self, title: String, what: Done, cx: &mut Context<Self>) {
        let toast = Toast::new(title).action("undo", "Undo");
        let toast = self.toasts.update(cx, |toasts, cx| toasts.push(toast, cx));
        self.done = Some(Undoable { toast, what });
    }

    /// Has it be as it was before what was just done.
    fn undo(&mut self, cx: &mut Context<Self>) {
        let Some(done) = self.done.take() else {
            return;
        };
        let changes = match &done.what {
            Done::Changed(event) => self.book.undo(&event.0, event.1.as_ref()),
            Done::Added(ids) => {
                let ids: Vec<_> = ids.iter().cloned().collect();
                self.book.take_back(&ids)
            }
        };
        self.changed(changes);
        self.toasts
            .update(cx, |toasts, cx| toasts.dismiss(done.toast, cx));
        self.list();
        cx.notify();
    }

    /// The reader's zone by name, if it has one.
    fn zone_here(&self) -> Option<String> {
        self.here.iana_name().map(str::to_owned)
    }

    /// Opens an event, or on a day: from the month its week, from the week
    /// a new event.
    fn activate(&mut self, opened: &CalendarOpened, window: &mut Window, cx: &mut Context<Self>) {
        match &opened.at.place {
            CalendarPlace::Event(id) => {
                if let Ok(id) = id.parse() {
                    self.see(id, opened.bounds);
                }
            }
            // Enter on a day, or a screen reader's press; the pointer clicks
            // the time instead.
            _ if self.view == View::Week => {
                if !opened.clicked {
                    self.add_that_day(opened.bounds, window, cx);
                }
            }
            _ => {
                self.opened = Some(opened.at.date);
                self.open_view(View::Week, opened.at.date);
            }
        }
        cx.notify();
    }

    /// Whether something's open over the page, which has no keys of its own
    /// till that's closed.
    fn covered(&self, window: &Window) -> bool {
        let menu = |context: &skaera::KeyContext| context.contains(MENU_CONTEXT);
        self.open.is_some() || self.card.open || window.context_stack().iter().any(menu)
    }

    /// Has the keyboard on the view that was just gone to, unless what a
    /// search found is over it.
    fn focus_view(&self, window: &mut Window, cx: &App) {
        if !self.found(cx) {
            self.focus_events(window, cx);
        }
    }

    /// The keys that come before those of what the keyboard is on.
    fn first_keys(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        if keys.modifiers.modified() {
            return;
        }
        match keys.key.as_str() {
            // One step back, as its arrow: not out of Settings too.
            "escape" if self.open == Some(Open::SignIn) && self.online.turned => {
                self.show_sources(window, cx);
            }
            // Past the edges of a wide field, to the first it found.
            "down" if self.search.focus_handle(cx).is_focused(window) && self.lists_any(cx) => {
                window.focus(&self.first);
            }
            // As the buttons for it do. The sidebar has a page of its own,
            // and a month goes by a month already, on the same day of it.
            key @ ("pageup" | "pagedown")
                if !self.covered(window)
                    && !self.found(cx)
                    && !self.side.contains_focused(window, cx)
                    && !(self.view == View::Month && self.page.is_focused(window)) =>
            {
                self.step(if key == "pageup" { -1 } else { 1 });
                if self.view == View::Agenda {
                    self.focus_events(window, cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn keys(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        let modifiers = keys.modifiers;
        // From anywhere, a dialog or a field too. What's changed is written
        // before it's gone, and there's the one window to close.
        let control = modifiers.control && !modifiers.alt && !modifiers.shift;
        if control && matches!(keys.key.as_str(), "w" | "q") {
            cx.stop_propagation();
            self.request_close(window, cx);
            return;
        }
        if self.open == Some(Open::SignIn) && is_back_key(keys) {
            self.show_sources(window, cx);
            cx.stop_propagation();
            cx.notify();
            return;
        }
        // Declining in the list of invitations leaves it open.
        let answering = self.open == Some(Open::Invitations) && keys.key == "z";
        if self.covered(window) && !answering {
            return;
        }
        let escape = keys.key == "escape" && !modifiers.modified();
        if escape && self.searching {
            window.focus(&self.search.focus_handle(cx));
            cx.stop_propagation();
            return;
        }
        // Back to the month a day was opened from, and on to it again.
        let turned = match self.view {
            View::Week if escape || is_back_key(keys) => Some(View::Month),
            View::Month if is_forward_key(keys) => Some(View::Week),
            _ => None,
        };
        if let (Some(view), Some(date)) = (turned, self.opened) {
            self.open_view(view, date);
            self.focus_view(window, cx);
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if !modifiers.control || modifiers.alt {
            return;
        }
        match keys.key.as_str() {
            "n" if !modifiers.shift => {
                let writing = self.card.open && self.card.what == Some(Card::Draft);
                if !writing {
                    self.add_one(window, cx);
                }
            }
            "f" => self.find(window, cx),
            "b" => {
                let room = Room::of(breakpoints::available_width(window));
                self.flap = Some(!self.flap_out(room));
                // It goes with the keyboard in it.
                if self.side.contains_focused(window, cx) {
                    self.focus_events(window, cx);
                }
            }
            "t" => {
                self.go_to(self.today());
                self.focus_view(window, cx);
            }
            // One in a field is the field's own.
            "z" if !modifiers.shift && self.done.is_some() => self.undo(cx),
            "z" if !modifiers.shift && self.left.is_some() => self.go_on(cx),
            key @ ("1" | "2" | "3") => {
                let view = match key {
                    "1" => View::Month,
                    "2" => View::Week,
                    _ => View::Agenda,
                };
                self.choose_view(view, window, cx);
                self.focus_view(window, cx);
            }
            "," if self.can_set() => self.show_settings(Page::General),
            "?" | "/" => self.show_dialog(Open::Shortcuts),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Ctrl+F: opens the search, or closes it from its own field.
    fn find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let closes = self.searching && search::find_closes(&self.search, window, cx);
        self.set_searching(!closes, window, cx);
    }

    /// The search button: a press has taken the keyboard from the field, so
    /// it goes by whether the search is open.
    fn toggle_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_searching(!self.searching, window, cx);
    }

    fn set_searching(&mut self, searching: bool, window: &mut Window, cx: &mut Context<Self>) {
        let in_field = self.search.focus_handle(cx).is_focused(window);
        if searching && !in_field {
            self.lit_before = window.focus_was_visible();
        }
        self.searching = searching;
        if searching {
            window.focus(&self.search.focus_handle(cx));
        } else {
            self.search.update(cx, TextInput::clear);
            self.focus_events(window, cx);
            // Nothing lights that wasn't lit as it opened.
            if in_field {
                window.set_focus_visible(self.lit_before);
            }
        }
    }
}

#[cfg(test)]
mod keyboard_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use skaera::widgets::Style;
    use skaera::{Modifiers, TestAppContext};

    #[test]
    fn calendar_columns_have_their_own_breakpoints() {
        assert!(Room::of(650.) == Room::Phone);
        assert!(Room::of(700.) == Room::Narrow);
        assert!(Room::of(939.) == Room::Narrow);
        assert!(Room::of(940.) == Room::Wide);
    }

    #[skaera::test]
    fn an_event_draft_has_a_bounded_scroll_area(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_global(Style::for_scheme("Inter".into(), false, 0x3584e4));
            cx.set_animations_enabled(false);
        });
        let (diary, window) =
            cx.add_window_view(|window, cx| Diary::new(From::Sample, None, None, window, cx));
        window.simulate_resize(skaera::size(px(960.), px(340.)));
        window.run_until_parked();
        diary.update_in(window, |diary, w, cx| diary.add_one(w, cx));
        window.run_until_parked();
        let lines = window.debug_bounds("draft-lines").expect("the draft scroller");
        assert!(lines.size.height > px(0.) && lines.bottom() <= px(340.));
        diary.read_with(window, |diary, _| {
            let draft = diary.draft.as_ref().unwrap();
            assert_eq!(draft.labels(), ("New event", "Add"));
            assert_eq!(draft.scroll.bounds().size.height, lines.size.height);
        });
    }

    #[skaera::test]
    fn the_search_button_closes_the_search_it_opened(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_global(Style::for_scheme("Inter".into(), false, 0x3584e4));
        });
        let (diary, window) =
            cx.add_window_view(|window, cx| Diary::new(From::Sample, None, None, window, cx));
        window.run_until_parked();
        let press = |window: &mut skaera::VisualTestContext| {
            let at = window.debug_bounds("find").expect("its button").center();
            window.simulate_click(at, Modifiers::default());
            window.run_until_parked();
            window.update(|_, cx| diary.read(cx).searching)
        };
        assert!(press(window));
        window.simulate_input("swim");
        assert!(!press(window), "pressed again, it closes");
        window.update(|window, cx| {
            let diary = diary.read(cx);
            assert_eq!(diary.search.read(cx).text(), "");
            assert!(diary.page.is_focused(window));
        });
        // Ctrl+F from outside the field goes to it, and from in it closes it.
        assert!(press(window));
        window.update(|window, cx| window.focus(&diary.read(cx).page));
        for open in [true, false] {
            window.simulate_keystrokes("ctrl-f");
            assert_eq!(window.update(|_, cx| diary.read(cx).searching), open);
        }
    }
}
