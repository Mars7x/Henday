//! The window from the keyboard, and what a screen reader hears of it.

use super::*;
use henday_core::{Account, AccountId};
use skaera::widgets::Style;
use skaera::{Live, Role, TestAppContext, VisualTestContext, point, size};

type Window<'a> = &'a mut VisualTestContext;

fn open(cx: &mut TestAppContext, from: From, view: View) -> (Entity<Diary>, Window<'_>) {
    cx.update(|cx| {
        cx.set_global(Style::for_scheme("Inter".into(), false, 0x3584e4));
        cx.set_animations_enabled(false);
    });
    let (diary, window) =
        cx.add_window_view(|window, cx| Diary::new(from, Some(view), None, window, cx));
    window.simulate_resize(size(px(1200.), px(900.)));
    window.run_until_parked();
    (diary, window)
}

fn sample(cx: &mut TestAppContext, view: View) -> (Entity<Diary>, Window<'_>) {
    open(cx, From::Sample, view)
}

/// What's kept on the disk and online, and what's asked of the account.
fn kept(
    cx: &mut TestAppContext,
    book: Book,
    settings: Settings,
) -> (
    Entity<Diary>,
    async_channel::Sender<News>,
    async_channel::Sender<Heard>,
    Window<'_>,
) {
    let (tasks, _) = std::sync::mpsc::channel();
    let (asks, _) = std::sync::mpsc::channel();
    let (tell, news) = async_channel::unbounded();
    let (say, heard) = async_channel::unbounded();
    let from = From::Kept {
        tasks,
        news,
        asks,
        heard,
    };
    let (diary, window) = open(cx, from, View::Week);
    let loaded = News::Loaded(book, Vec::new(), settings);
    tell.try_send(loaded).unwrap();
    window.run_until_parked();
    (diary, tell, say, window)
}

fn press(window: Window, keys: &str) {
    window.simulate_keystrokes(keys);
    window.run_until_parked();
}

/// What a screen reader says has the keyboard.
fn focused(window: Window) -> String {
    let node = window.a11y_focused();
    node.and_then(|node| node.label().map(str::to_owned))
        .unwrap_or_default()
}

/// Puts the keyboard on the control called `name`.
#[track_caller]
fn focus(window: Window, name: &str) {
    for _ in 0..200 {
        if focused(window) == name {
            return;
        }
        window.update(|window, _| window.focus_next());
    }
    panic!("nothing called {name}");
}

fn has<T>(diary: &Entity<Diary>, window: Window, what: impl Fn(&Diary) -> T) -> T {
    window.update(|_, cx| what(diary.read(cx)))
}

/// The cursor's event by its title, or none on a day.
fn on_event(diary: &Entity<Diary>, window: Window) -> Option<String> {
    has(diary, window, |diary| match &diary.cursor.place {
        CalendarPlace::Event(id) => {
            Some(diary.entry(id.parse().unwrap()).unwrap().title.to_string())
        }
        _ => None,
    })
}

fn go_to_event(diary: &Entity<Diary>, window: Window, title: &str, date: Date) {
    window.update(|_, cx| {
        diary.update(cx, |diary, cx| {
            let on = |entry: &&Entry| entry.title == title && entry.days().0 == date;
            let id = diary.entries.iter().find(on).unwrap().id;
            diary.move_to(&CalendarCursor::event(date, id.to_string()));
            cx.notify();
        })
    });
    window.run_until_parked();
}

fn december(day: i8) -> Date {
    Date::constant(2026, 12, day)
}

#[skaera::test]
fn the_agenda_starts_on_its_first_event(cx: &mut TestAppContext) {
    let (diary, window) = sample(cx, View::Agenda);
    assert_eq!(focused(window), "Nadia visiting, All day");
    for (keys, view) in [
        ("ctrl-1", View::Month),
        ("ctrl-3", View::Agenda),
        ("ctrl-2", View::Week),
        ("ctrl-3", View::Agenda),
    ] {
        press(window, keys);
        assert!(has(&diary, window, |diary| diary.view == view), "{keys}");
    }
    assert_eq!(focused(window), "Nadia visiting, All day");
    press(window, "down");
    let second = focused(window);
    assert_ne!(second, "Nadia visiting, All day");
    // Back on the one that was opened, and on the next once that's deleted.
    press(window, "enter");
    assert!(has(&diary, window, |diary| diary.card.open));
    press(window, "escape");
    assert_eq!(focused(window), second);
    press(window, "up enter");
    focus(window, "Delete");
    press(window, "enter");
    assert!(!focused(window).is_empty());
    assert!(!focused(window).starts_with("Nadia"));
    press(window, "ctrl-z");
    assert!(has(&diary, window, |diary| diary.done.is_none()));
    assert!(has(&diary, window, |diary| {
        diary.shown().any(|entry| entry.title == "Nadia visiting")
    }));
}

#[skaera::test]
fn an_empty_agenda_still_takes_the_shortcuts(cx: &mut TestAppContext) {
    let (diary, _tell, _say, window) = kept(cx, Book::default(), Settings::default());
    press(window, "ctrl-3");
    press(window, "ctrl-1");
    assert!(has(&diary, window, |diary| diary.view == View::Month));
}

#[skaera::test]
fn tab_goes_between_the_parts_of_the_window(cx: &mut TestAppContext) {
    let (diary, window) = sample(cx, View::Week);
    let start = focused(window);
    press(window, "tab");
    assert!(!window.update(|window, cx| diary.read(cx).page.is_focused(window)));
    press(window, "shift-tab");
    assert_eq!(focused(window), start);
}

#[skaera::test]
fn the_sidebar_leaves_the_keyboard_on_the_events(cx: &mut TestAppContext) {
    let (diary, window) = sample(cx, View::Week);
    let events = focused(window);
    focus(window, "Work");
    press(window, "ctrl-b");
    assert_eq!(focused(window), events);
    press(window, "ctrl-b");
    assert!(has(&diary, window, |diary| diary.flap == Some(true)));
    assert_eq!(focused(window), events);
}

#[skaera::test]
fn a_dialog_gives_the_keyboard_back_to_what_opened_it(cx: &mut TestAppContext) {
    let (diary, window) = sample(cx, View::Week);
    let events = focused(window);
    for keys in ["ctrl-,", "ctrl-?"] {
        press(window, keys);
        assert!(has(&diary, window, |diary| diary.open.is_some()));
        press(window, "escape");
        assert!(has(&diary, window, |diary| diary.open.is_none()));
        assert_eq!(focused(window), events, "{keys}");
    }
    for name in ["New calendar", "Invitations, 1 to answer"] {
        focus(window, name);
        press(window, "enter");
        assert!(has(&diary, window, |diary| diary.open.is_some()), "{name}");
        press(window, "escape");
        assert!(has(&diary, window, |diary| diary.open.is_none()), "{name}");
        assert_eq!(focused(window), name);
    }
    // From a menu, to the menu's button.
    focus(window, "Menu");
    press(window, "enter");
    press(window, "end enter");
    assert!(has(&diary, window, |diary| diary.open == Some(Open::Settings)));
    press(window, "escape");
    assert_eq!(focused(window), "Menu");
}

#[skaera::test]
fn page_keys_go_by_what_the_buttons_do(cx: &mut TestAppContext) {
    let (diary, window) = sample(cx, View::Week);
    let date = |window: Window| has(&diary, window, |diary| diary.cursor.date);
    press(window, "pagedown");
    assert_eq!(date(window), december(28));
    // From the header too.
    focus(window, "Search");
    press(window, "pageup");
    assert_eq!(date(window), december(21));
    press(window, "ctrl-3 pagedown");
    assert_eq!(date(window), Date::constant(2027, 1, 1));
    assert!(focused(window).starts_with("New Year’s Day"));
    press(window, "pageup ctrl-1 pagedown");
    assert_eq!(date(window), Date::constant(2027, 1, 1));
    // A phone shows two days, and goes by weeks.
    press(window, "ctrl-2 ctrl-t");
    window.simulate_resize(size(px(400.), px(800.)));
    window.run_until_parked();
    press(window, "pagedown");
    assert_eq!(date(window), december(28));
    // The sidebar's own month goes by itself.
    window.simulate_resize(size(px(1200.), px(900.)));
    window.run_until_parked();
    window.update(|window, cx| window.focus(&diary.read(cx).days));
    press(window, "pagedown");
    assert_eq!(date(window), december(28));
    assert!(has(&diary, window, |diary| diary.browsing.is_some()));
}

#[skaera::test]
fn a_search_goes_to_its_results_and_back(cx: &mut TestAppContext) {
    let (diary, window) = sample(cx, View::Week);
    let in_field = |window: Window| {
        window.update(|window, cx| diary.read(cx).search.focus_handle(cx).is_focused(window))
    };
    press(window, "ctrl-f");
    window.simulate_input("swim");
    window.run_until_parked();
    for keys in ["enter", "down"] {
        press(window, keys);
        let now = focused(window);
        assert!(now.starts_with("Swim"), "{keys}: {now}");
        press(window, "escape");
        assert!(in_field(window));
    }
    let nodes = window.a11y_tree();
    let found = nodes.iter().find(|node| {
        node.role() == Role::Status && node.label().is_some_and(|says| says.ends_with("found"))
    });
    assert_eq!(found.unwrap().live(), Some(Live::Polite));
    // Emptied, then closed.
    press(window, "escape");
    assert!(has(&diary, window, |diary| diary.searching));
    press(window, "escape");
    assert!(!has(&diary, window, |diary| diary.searching));
    assert!(window.update(|window, cx| diary.read(cx).page.is_focused(window)));
    // Nothing found, Enter stays where it is.
    press(window, "ctrl-f");
    window.simulate_input("zzz");
    press(window, "enter");
    assert!(in_field(window));
}

#[skaera::test]
fn the_cursor_leaves_an_event_that_goes(cx: &mut TestAppContext) {
    let (diary, window) = sample(cx, View::Week);
    go_to_event(&diary, window, "Planning 2027", december(22));
    assert!(on_event(&diary, window).is_some());
    window.update(|_, cx| {
        diary.update(cx, |diary, cx| {
            let work = diary.sources.iter().position(|one| one.name == "Work");
            diary.show_source(work.unwrap(), false);
            cx.notify();
        })
    });
    window.run_until_parked();
    assert_eq!(on_event(&diary, window), None);
    // Enter adds one on the day, as from its heading.
    press(window, "enter");
    assert!(has(&diary, window, |diary| diary.card.open
        && diary.card.what == Some(Card::Draft)));
}

#[skaera::test]
fn a_week_goes_on_at_the_same_time(cx: &mut TestAppContext) {
    let (diary, window) = sample(cx, View::Week);
    go_to_event(&diary, window, "Film at the Rio", december(27));
    // Past the week's end and back.
    press(window, "right");
    assert_eq!(has(&diary, window, |diary| diary.cursor.date), december(28));
    press(window, "right left left");
    assert_eq!(has(&diary, window, |diary| diary.cursor.date), december(27));
    go_to_event(&diary, window, "Demo day", december(15));
    press(window, "escape");
    assert_eq!(on_event(&diary, window), None);
    // Two days on a phone: every other press is past the edge.
    window.simulate_resize(size(px(400.), px(800.)));
    go_to_event(&diary, window, "Planning 2027", december(22));
    press(window, "right");
    assert_eq!(on_event(&diary, window).as_deref(), Some("Food shop"));
    press(window, "right");
    assert_eq!(on_event(&diary, window).as_deref(), Some("Carol service"));
}

#[skaera::test]
fn shortcuts_leave_the_page_under_a_card_alone(cx: &mut TestAppContext) {
    let (diary, window) = sample(cx, View::Week);
    let still = |window: Window, over: &str| {
        press(window, "ctrl-1 ctrl-3 ctrl-t ctrl-b ctrl-f ctrl-, pagedown");
        assert!(
            has(&diary, window, |diary| {
                diary.view == View::Week
                    && diary.cursor.date == december(22)
                    && diary.flap.is_none()
                    && !diary.searching
                    && diary.open.is_none()
            }),
            "{over}"
        );
    };
    go_to_event(&diary, window, "Planning 2027", december(22));
    press(window, "enter");
    still(window, "an event");
    assert!(has(&diary, window, |diary| diary.card.open));
    press(window, "escape");
    assert_eq!(on_event(&diary, window).as_deref(), Some("Planning 2027"));
    for name in ["Menu", "Name and colour of Home"] {
        focus(window, name);
        press(window, "enter");
        still(window, name);
        press(window, "escape");
        assert_eq!(focused(window), name);
    }
}

#[skaera::test]
fn escape_closes_one_thing_at_a_time(cx: &mut TestAppContext) {
    let (diary, _tell, say, window) = kept(cx, sample::book(), Settings::default());
    // A menu in Settings, then Settings.
    press(window, "ctrl-,");
    focus(window, "Open on");
    press(window, "enter");
    assert!(has(&diary, window, |diary| diary.choosing.open));
    press(window, "escape");
    assert!(has(&diary, window, |diary| !diary.choosing.open
        && diary.open == Some(Open::Settings)));
    // Signing in goes back to where it was opened.
    window.update(|_, cx| {
        diary.update(cx, |diary, cx| {
            diary.show_settings(Page::Sources);
            cx.notify();
        })
    });
    focus(window, "Connect");
    press(window, "enter");
    assert!(has(&diary, window, |diary| diary.open == Some(Open::SignIn)));
    press(window, "escape");
    assert!(has(&diary, window, |diary| diary.open == Some(Open::Settings)));
    assert_eq!(focused(window), "Connect");
    press(window, "enter alt-left");
    assert_eq!(focused(window), "Connect");
    press(window, "escape");
    assert!(has(&diary, window, |diary| diary.open.is_none()));
    drop(say);
}

#[skaera::test]
fn a_day_opened_from_the_month_goes_back_to_it(cx: &mut TestAppContext) {
    let (diary, window) = sample(cx, View::Month);
    let now = |window: Window| has(&diary, window, |diary| (diary.view, diary.cursor.date));
    // A day with nothing on it.
    window.update(|_, cx| {
        diary.update(cx, |diary, cx| {
            diary.move_to(&CalendarCursor::day(december(13)));
            cx.notify();
        })
    });
    for back in ["alt-left", "escape"] {
        press(window, "enter");
        assert_eq!(now(window), (View::Week, december(13)));
        press(window, "right");
        press(window, back);
        assert_eq!(now(window), (View::Month, december(13)), "{back}");
    }
    press(window, "alt-right");
    assert_eq!(now(window), (View::Week, december(13)));
    // Chosen itself, a week has nothing to go back to.
    press(window, "ctrl-2 alt-left escape");
    assert_eq!(now(window).0, View::Week);
}

#[skaera::test]
fn closing_waits_for_the_last_save_and_stays_open_if_it_fails(cx: &mut TestAppContext) {
    let (diary, _tell, _say, window) = kept(cx, sample::book(), Settings::default());
    let (send, tasks) = std::sync::mpsc::channel();
    window.update(|_, cx| diary.update(cx, |diary, _| diary.tasks = Some(send)));
    let answer = |ok| {
        let Task::Check(reply) = tasks.try_recv().unwrap() else {
            panic!("the window asks whether changes are saved");
        };
        reply.try_send(ok).unwrap();
    };
    press(window, "ctrl-w");
    assert_eq!(window.windows().len(), 1);
    answer(false);
    window.run_until_parked();
    assert!(has(&diary, window, |diary| matches!(
        diary.kept,
        Kept::Unsaved
    )));
    press(window, "ctrl-q");
    window.update(|_, cx| {
        let diary = diary.read(cx);
        diary.send(Task::Calendars(diary.book.calendars.clone()));
    });
    answer(true);
    window.run_until_parked();
    assert_eq!(window.windows().len(), 1);
    assert!(matches!(tasks.try_recv(), Ok(Task::Calendars(_))));
    answer(true);
    window.run_until_parked();
    assert!(window.windows().is_empty());
}

#[skaera::test]
fn a_failed_close_keeps_the_offer_to_continue_a_draft(cx: &mut TestAppContext) {
    let (diary, _tell, _say, window) = kept(cx, sample::book(), Settings::default());
    press(window, "ctrl-n");
    window.simulate_input("Tea");
    press(window, "escape");
    let before = unfinished(&diary, window).unfinished;
    assert!(before.is_some());
    // The test writer is disconnected, so the check cannot succeed.
    press(window, "ctrl-w");
    assert!(has(&diary, window, |diary| matches!(
        diary.kept,
        Kept::Unsaved
    )));
    assert_eq!(unfinished(&diary, window).unfinished, before);
    press(window, "ctrl-z");
    assert!(has(&diary, window, |diary| diary.card.open));
    assert_eq!(title(&diary, window), "Tea");
}

#[cfg(target_os = "linux")]
#[skaera::test]
fn a_file_arriving_during_a_save_keeps_the_window_open(cx: &mut TestAppContext) {
    let (diary, tell, _say, window) = kept(cx, sample::book(), Settings::default());
    press(window, "ctrl-n");
    window.simulate_input("Tea");
    let (send, tasks) = std::sync::mpsc::channel();
    window.update(|_, cx| diary.update(cx, |diary, _| diary.tasks = Some(send)));
    press(window, "ctrl-w");
    let reply = tasks
        .try_iter()
        .find_map(|task| match task {
            Task::Check(reply) => Some(reply),
            _ => None,
        })
        .unwrap();
    tell.try_send(News::Open("/tmp/tea.ics".into())).unwrap();
    window.run_until_parked();
    reply.try_send(true).unwrap();
    window.run_until_parked();
    assert_eq!(window.windows().len(), 1);
    assert!(has(&diary, window, |diary| diary.files.len() == 1));
    assert_eq!(title(&diary, window), "Tea");
}

#[skaera::test]
fn what_goes_wrong_is_announced(cx: &mut TestAppContext) {
    let account = Account {
        id: AccountId("one".into()),
        user: "me@example.com".into(),
    };
    let mut book = sample::book();
    book.accounts.push(account.clone());
    let (_diary, tell, _say, window) = kept(cx, book, Settings::default());
    let live = |window: Window, words: &str| {
        let nodes = window.a11y_tree();
        let node = nodes.iter().find(|node| node.label() == Some(words));
        node.unwrap_or_else(|| panic!("no {words}")).live()
    };
    assert_eq!(live(window, "Syncing with iCloud"), None);
    tell.try_send(News::Saved(false)).unwrap();
    window.run_until_parked();
    assert_eq!(
        live(window, "Couldn’t save, trying again"),
        Some(Live::Polite)
    );
}

#[skaera::test]
fn calendars_with_one_name_can_each_be_chosen(cx: &mut TestAppContext) {
    let mut book = Book::default();
    for _ in 0..2 {
        book.add_calendar("Home", henday_core::Colour::Accent(0));
    }
    let (diary, _tell, _say, window) = kept(cx, book, Settings::default());
    press(window, "ctrl-n");
    focus(window, "Calendar: Home");
    press(window, "enter");
    assert!(has(&diary, window, |diary| diary.choosing.open));
    let second = window.debug_bounds("choices-choice-1").expect("the second");
    assert_ne!(Some(second), window.debug_bounds("choices-choice-0"));
    press(window, "down enter");
    assert!(has(&diary, window, |diary| {
        diary.draft.as_ref().unwrap().calendar == 1
    }));
    assert_eq!(focused(window), "Calendar: Home");
}

/// Where typing is done on the screen a time is turned to, and takes the end with it.
#[skaera::test]
fn a_time_is_turned_to_on_a_phone(cx: &mut TestAppContext) {
    let (diary, window) = sample(cx, View::Agenda);
    window.simulate_typing_on_screen();
    window.simulate_resize(size(px(360.), px(800.)));
    window.run_until_parked();
    press(window, "ctrl-n");
    let times = |window: Window| {
        diary.read_with(window, |diary, cx| {
            let draft = diary.draft.as_ref().unwrap();
            [false, true].map(|end| draft.time(end, cx).unwrap().to_string())
        })
    };
    assert_eq!(times(window), ["17:00:00", "18:00:00"]);
    focus(window, "Starts at: 17:00");
    press(window, "enter");
    let hours = window.debug_bounds("wheels-hour").expect("the wheels");
    assert!(hours.left() > px(0.) && hours.right() < px(360.));
    window.simulate_click(hours.center() + point(px(0.), px(36.)), Default::default());
    window.run_until_parked();
    assert_eq!(times(window), ["18:00:00", "19:00:00"]);
    press(window, "escape");
    assert!(has(&diary, window, |diary| diary.picking.is_none()
        && diary.draft.is_some()));
}

/// The month's last week comes clear of a phone's tabs when it's gone to.
#[skaera::test]
fn a_months_last_week_is_gone_to_on_a_phone(cx: &mut TestAppContext) {
    let (diary, window) = sample(cx, View::Month);
    window.simulate_typing_on_screen();
    window.simulate_resize(size(px(360.), px(730.)));
    window.run_until_parked();
    diary.update(window, |diary, cx| {
        diary.go_to(super::Date::constant(2026, 12, 31));
        diary.rows.rest();
        cx.notify();
    });
    window.run_until_parked();
    let week = window
        .debug_bounds("ground-2026-12-31")
        .expect("its last week");
    let page = window.debug_bounds("month").unwrap();
    assert!(
        week.bottom() < page.bottom() - px(50.),
        "{week:?} in {page:?}"
    );
    let title = diary.read_with(window, |diary, _| diary.month_shown());
    assert_eq!(title.month(), 12);
}

/// A new event's sheet leaves a phone's keyboard down until a field is tapped.
#[skaera::test]
fn a_new_event_leaves_the_keyboard_down_on_a_phone(cx: &mut TestAppContext) {
    let (diary, window) = sample(cx, View::Agenda);
    window.simulate_typing_on_screen();
    window.simulate_resize(size(px(360.), px(800.)));
    window.run_until_parked();
    press(window, "ctrl-n");
    window
        .executor()
        .advance_clock(std::time::Duration::from_secs(1));
    window.run_until_parked();
    let title = diary.read_with(window, |diary, cx| {
        skaera::Focusable::focus_handle(&diary.draft.as_ref().unwrap().title, cx)
    });
    assert!(!window.update(|window, _| title.is_focused(window)));
}

/// A birthday's year is turned to, and its day then picked from its own month.
#[skaera::test]
fn a_birthday_is_turned_to(cx: &mut TestAppContext) {
    let (diary, window) = sample(cx, View::Agenda);
    window.simulate_resize(size(px(360.), px(800.)));
    press(window, "ctrl-n");
    diary.update(window, |diary, cx| {
        diary.picked = diary.draft.as_ref().unwrap().first;
        diary.picking = Some(super::Picking::First);
        cx.notify();
    });
    window.run_until_parked();
    let tap = |window: Window, id: &'static str, down: f32| {
        let at = window
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("no {id}"))
            .center();
        window.simulate_click(at + point(px(0.), px(down)), Default::default());
        window.run_until_parked();
    };
    let tall = |window: Window| window.debug_bounds("picker-card").unwrap().size;
    let was = tall(window);
    tap(window, "picker-title", 0.);
    assert_eq!(tall(window), was);
    for _ in 0..36 {
        tap(window, "picker-year", -36.);
    }
    tap(window, "picker-month", -36.);
    let picked = |window: Window| diary.read_with(window, |diary, _| diary.picked.to_string());
    assert_eq!(picked(window), "1990-11-21");
    tap(window, "picker-title", 0.);
    assert!(window.debug_bounds("picker-year").is_none());
    let days = diary.read_with(window, |diary, _| diary.picker_days.clone());
    window.update(|window, _| window.focus(&days));
    press(window, "enter");
    let first = diary.read_with(window, |diary, _| diary.draft.as_ref().unwrap().first);
    assert_eq!(first.to_string(), "1990-11-21");
}

/// A calendar can be called anything: its name stays in the sheet.
#[skaera::test]
fn a_long_calendar_name_fits_a_phone(cx: &mut TestAppContext) {
    let mut book = Book::default();
    let name = "Everything the whole family is doing over the holidays and after";
    book.add_calendar(name, henday_core::Colour::Accent(0));
    let (_, _tell, _say, window) = kept(cx, book, Settings::default());
    window.simulate_resize(size(px(360.), px(800.)));
    window.run_until_parked();
    press(window, "ctrl-n");
    let button = window.debug_bounds("set-calendar").expect("its calendar");
    assert!(
        button.right() <= px(344.) && button.size.width > px(150.),
        "{button:?}"
    );
}

#[skaera::test]
fn the_date_picker_has_the_keyboard_to_itself(cx: &mut TestAppContext) {
    let (diary, window) = sample(cx, View::Week);
    press(window, "ctrl-n");
    let first = has(&diary, window, |diary| diary.draft.as_ref().unwrap().first);
    let starts = format!("Starts: {}", editor::day(first, 2026));
    focus(window, &starts);
    press(window, "enter");
    window.update(|window, cx| {
        let diary = diary.read(cx);
        assert!(diary.picker_days.is_focused(window));
        assert!(!diary.days.is_focused(window));
    });
    press(window, "right enter");
    let now = has(&diary, window, |diary| diary.draft.as_ref().unwrap().first);
    assert_eq!(now, plus(first, 1));
    // The page is where it was.
    assert!(has(&diary, window, |diary| diary.browsing.is_none()));
}

#[skaera::test]
fn what_was_being_written_is_gone_back_to_and_left(cx: &mut TestAppContext) {
    let (diary, window) = sample(cx, View::Week);
    let events =
        |window: Window| window.update(|window, cx| diary.read(cx).page.is_focused(window));
    let writing = |window: Window| {
        window.update(|window, cx| {
            let diary = diary.read(cx);
            let title = &diary.draft.as_ref().unwrap().title;
            diary.card.open && title.focus_handle(cx).is_focused(window)
        })
    };
    press(window, "ctrl-n");
    window.simulate_input("Tea");
    press(window, "escape");
    assert!(events(window));
    focus(window, "Continue");
    press(window, "enter");
    assert!(writing(window));
    press(window, "escape");
    assert!(!has(&diary, window, |diary| diary.card.open));
    assert!(!focused(window).is_empty());
    // One of a series asks how much of it, and Escape goes back to it.
    go_to_event(&diary, window, "Stand-up", december(22));
    window.update(|window, cx| window.focus(&diary.read(cx).page));
    press(window, "enter");
    focus(window, "Edit");
    press(window, "enter");
    window.simulate_input("s");
    press(window, "enter");
    assert!(has(&diary, window, |diary| diary.open == Some(Open::Scope)));
    press(window, "escape");
    assert!(has(&diary, window, |diary| diary.card.open));
    assert!(writing(window));
    press(window, "enter");
    press(window, "enter");
    assert!(has(&diary, window, |diary| diary.open.is_none()
        && !diary.card.open));
    assert!(events(window));
}

#[skaera::test]
fn the_keyboard_goes_back_with_animations_too(cx: &mut TestAppContext) {
    let (diary, window) = sample(cx, View::Agenda);
    window.update(|_, cx| cx.set_animations_enabled(true));
    let event = focused(window);
    press(window, "enter");
    focus(window, "Edit");
    press(window, "enter escape");
    assert!(has(&diary, window, |diary| !diary.card.open));
    assert_eq!(focused(window), event);
    press(window, "ctrl-, escape");
    assert_eq!(focused(window), event);
}

#[skaera::test]
fn a_phones_month_stays_still_between_views(cx: &mut TestAppContext) {
    let (_, window) = sample(cx, View::Month);
    window.simulate_resize(size(px(360.), px(800.)));
    window.run_until_parked();
    let name = window.debug_bounds("month-shown");
    assert!(name.is_some());
    for keys in ["ctrl-2", "ctrl-3", "ctrl-1"] {
        press(window, keys);
        assert_eq!(window.debug_bounds("month-shown"), name, "{keys}");
    }
}

#[skaera::test]
fn a_new_event_can_be_added_from_a_phones_sheet(cx: &mut TestAppContext) {
    let (diary, window) = sample(cx, View::Agenda);
    window.simulate_resize(size(px(360.), px(800.)));
    window.run_until_parked();
    press(window, "ctrl-n");
    window.simulate_input("Dinner");
    focus(window, "Add");
    press(window, "enter");
    assert!(has(&diary, window, |diary| {
        diary.open.is_none() && diary.shown().any(|entry| entry.title == "Dinner")
    }));
}

#[skaera::test]
fn a_phones_sheets_give_the_keyboard_back(cx: &mut TestAppContext) {
    let (diary, window) = sample(cx, View::Agenda);
    window.simulate_resize(size(px(400.), px(800.)));
    window.run_until_parked();
    let event = focused(window);
    press(window, "enter");
    assert!(has(&diary, window, |diary| matches!(
        diary.open,
        Some(Open::Event(_))
    )));
    press(window, "escape");
    assert_eq!(focused(window), event);
    let calendars = "Calendars, with invitations to answer";
    focus(window, calendars);
    press(window, "enter");
    focus(window, "Invitations, 1 to answer");
    press(window, "enter escape");
    assert!(has(&diary, window, |diary| diary.open.is_none()));
    assert_eq!(focused(window), calendars);
}

#[skaera::test]
fn the_shortcuts_dialog_says_how_to_go_back(cx: &mut TestAppContext) {
    let (_, window) = sample(cx, View::Week);
    press(window, "ctrl-?");
    let nodes = window.a11y_tree();
    let mut labels = nodes.iter().filter_map(|node| node.label());
    assert!(labels.any(|label| label.contains("Back to Month")));
}

/// What's kept of the event being written, as it would be on the disk.
fn unfinished(diary: &Entity<Diary>, window: Window) -> Settings {
    window.update(|_, cx| diary.update(cx, |diary, cx| diary.keep_draft(cx)));
    let settings = has(diary, window, |diary| diary.settings.clone());
    Settings::read(Some(&serde_json::to_string(&settings).unwrap()))
}

fn title(diary: &Entity<Diary>, window: Window) -> String {
    window.update(|_, cx| {
        let draft = diary.read(cx).draft.as_ref().unwrap();
        draft.title.read(cx).text().to_owned()
    })
}

#[skaera::test]
fn an_event_left_unfinished_is_there_the_next_time(cx: &mut TestAppContext) {
    let (diary, window) = sample(cx, View::Week);
    press(window, "ctrl-n");
    assert_eq!(unfinished(&diary, window).unfinished, None);
    window.simulate_input("Tea");
    let settings = unfinished(&diary, window);
    let left = settings.unfinished.clone().unwrap();
    assert_eq!(left.event, None);
    let book = has(&diary, window, |diary| diary.book.clone());

    let (diary, _tell, _say, window) = kept(cx, book, settings);
    assert!(!has(&diary, window, |diary| diary.card.open));
    press(window, "ctrl-z");
    assert!(has(&diary, window, |diary| diary.card.open));
    assert_eq!(title(&diary, window), "Tea");
    assert_eq!(unfinished(&diary, window).unfinished, Some(left));
    // Once it's added there's nothing left over.
    let before = has(&diary, window, |diary| diary.book.events.len());
    press(window, "enter");
    assert_eq!(
        has(&diary, window, |diary| diary.book.events.len()),
        before + 1
    );
    assert_eq!(unfinished(&diary, window).unfinished, None);
}

#[skaera::test]
fn a_change_left_unfinished_is_still_to_that_event(cx: &mut TestAppContext) {
    let (diary, window) = sample(cx, View::Week);
    go_to_event(&diary, window, "Stand-up", december(22));
    window.update(|window, cx| window.focus(&diary.read(cx).page));
    press(window, "enter");
    focus(window, "Edit");
    press(window, "enter");
    window.simulate_input(", later");
    let settings = unfinished(&diary, window);
    let (event, at) = settings.unfinished.clone().unwrap().event.unwrap();
    assert_eq!(at.date(), december(22));
    let mut book = has(&diary, window, |diary| diary.book.clone());

    let (diary, _tell, _say, window) = kept(cx, book.clone(), settings.clone());
    press(window, "ctrl-z");
    assert_eq!(title(&diary, window), "Stand-up, later");
    let same = |diary: &Diary| {
        let id = diary.draft.as_ref().unwrap().id?;
        let one = &diary.entry(id).unwrap().one;
        Some((one.event.clone(), one.at))
    };
    assert_eq!(has(&diary, window, same), Some((event.clone(), at)));

    // Its event went meanwhile, so it's a new one: nothing typed is lost.
    book.events.retain(|there| there.id != event);
    let (diary, _tell, _say, window) = kept(cx, book, settings);
    press(window, "ctrl-z");
    assert_eq!(title(&diary, window), "Stand-up, later");
    assert_eq!(has(&diary, window, same), None);
}

#[skaera::test]
fn an_event_thats_let_go_of_isnt_offered_again(cx: &mut TestAppContext) {
    let (diary, window) = sample(cx, View::Week);
    press(window, "ctrl-n");
    window.simulate_input("Tea");
    press(window, "escape");
    // Not yet: its message is still there.
    assert!(unfinished(&diary, window).unfinished.is_some());
    window.executor().advance_clock(Duration::from_secs(20));
    window.run_until_parked();
    assert_eq!(
        has(&diary, window, |diary| diary.settings.unfinished.clone()),
        None
    );
}

#[skaera::test]
fn a_screen_reader_adds_an_event_from_a_days_heading(cx: &mut TestAppContext) {
    let (diary, window) = sample(cx, View::Week);
    let heading = |node: &skaera::accesskit::Node| {
        let day = |label: &str| label.starts_with("Wednesday") && label.contains(" 23");
        node.role() == Role::Button && node.label().is_some_and(day)
    };
    let nodes = window.a11y_tree_with_ids();
    let (target_node, _) = nodes.iter().rfind(|(_, node)| heading(node)).unwrap();
    window.a11y_action(skaera::accesskit::ActionRequest {
        action: skaera::AccessibleAction::Click,
        target_tree: skaera::accesskit::TreeId::ROOT,
        target_node: *target_node,
        data: None,
    });
    assert!(has(&diary, window, |diary| diary.card.open));
    assert_eq!(
        has(&diary, window, |diary| diary.draft.as_ref().unwrap().first),
        december(23)
    );
}

/// Closed, the search lights nothing that wasn't lit as it opened.
#[skaera::test]
fn closing_search_lights_only_what_was_lit(cx: &mut TestAppContext) {
    let (_, window) = sample(cx, View::Month);
    let lit = |window: Window| window.update(|window, _| window.focus_visible());
    press(window, "ctrl-f escape");
    assert!(!lit(window), "nothing is lit");
    press(window, "down");
    assert!(lit(window));
    press(window, "ctrl-f escape");
    assert!(lit(window), "back to what was lit");
}

/// What a day or time is picked from opens in the event, under its line, in a sheet and in a
/// card: everything else stays in sight, and moves to make room.
#[skaera::test]
fn a_picker_opens_under_its_line(cx: &mut TestAppContext) {
    for wide in [360., 1100.] {
        let (diary, window) = sample(cx, View::Week);
        window.simulate_resize(size(px(wide), px(800.)));
        window.run_until_parked();
        press(window, "ctrl-n");
        let first = has(&diary, window, |diary| diary.draft.as_ref().unwrap().first);
        let starts = format!("Starts: {}", editor::day(first, 2026));
        let place = |window: Window, id: &'static str| window.debug_bounds(id);
        assert!(place(window, "picker-card").is_none());
        focus(window, &starts);
        press(window, "enter");
        window.run_until_parked();
        let card = place(window, "picker-card").expect("the month");
        let (over, under) = (place(window, "set-first"), place(window, "set-calendar"));
        assert!(card.top() >= over.unwrap().bottom(), "{wide}");
        assert!(card.bottom() <= under.unwrap().top(), "{wide}");
        assert!(card.left() >= px(0.) && card.right() <= px(wide), "{wide}");
        // Escape closes it alone, and the keyboard's back where it was.
        press(window, "escape");
        assert!(has(&diary, window, |diary| diary.picking.is_none()
            && diary.draft.is_some()));
        assert_eq!(focused(window), starts);
        // So does what opened it.
        press(window, "enter");
        focus(window, &starts);
        press(window, "enter");
        assert!(has(&diary, window, |diary| diary.picking.is_none()));
        // An end that's yet to be chosen has no line to open under but the first day's.
        focus(window, "End date");
        press(window, "enter");
        assert!(place(window, "picker-card").is_some(), "{wide}");
        press(window, "right enter");
        let last = has(&diary, window, |diary| diary.draft.as_ref().unwrap().last);
        assert_eq!(last, plus(first, 1));
    }
}

/// A finger on a wheel turns it, and doesn't pull the sheet it's in.
#[skaera::test]
fn a_wheel_in_a_sheet_is_turned_by_a_finger(cx: &mut TestAppContext) {
    let (diary, window) = sample(cx, View::Agenda);
    window.simulate_typing_on_screen();
    window.simulate_resize(size(px(360.), px(800.)));
    window.run_until_parked();
    press(window, "ctrl-n");
    focus(window, "Starts at: 17:00");
    press(window, "enter");
    let at = window
        .debug_bounds("wheels-hour")
        .expect("the wheels")
        .center();
    let sheet = |window: Window| window.debug_bounds("set-first").unwrap().top();
    let was = sheet(window);
    let mut finger = |down: f32, touch_phase: skaera::TouchPhase| {
        window.simulate_event(skaera::ScrollWheelEvent {
            position: at,
            delta: skaera::ScrollDelta::Pixels(point(px(0.), px(down))),
            touch_phase,
            ..Default::default()
        });
        window.run_until_parked();
    };
    // Gesture velocity should depend on the recorded motion, not build load.
    skaera::clock::freeze_clock(Some(skaera::clock::now()));
    finger(0., skaera::TouchPhase::Started);
    for _ in 0..8 {
        skaera::clock::advance(std::time::Duration::from_millis(16));
        finger(9., skaera::TouchPhase::Moved);
    }
    skaera::clock::advance(std::time::Duration::from_millis(300));
    assert_eq!(sheet(window), was);
    window.simulate_event(skaera::ScrollWheelEvent {
        position: at,
        touch_phase: skaera::TouchPhase::Ended,
        ..Default::default()
    });
    window.run_until_parked();
    skaera::clock::freeze_clock(None);
    let from = diary.read_with(window, |diary, cx| {
        diary
            .draft
            .as_ref()
            .unwrap()
            .time(false, cx)
            .unwrap()
            .hour()
    });
    // The wheel keeps the new hour when the finger pauses and lifts.
    assert_ne!(from, 17);
    assert!(has(&diary, window, |diary| diary.draft.is_some()));
}

/// A day in another year is said with it, and there's still room for what's beside it.
#[skaera::test]
fn a_day_in_another_year_leaves_room_for_whats_beside_it(cx: &mut TestAppContext) {
    for wide in [360., 1100.] {
        let (diary, window) = sample(cx, View::Month);
        window.simulate_typing_on_screen();
        window.simulate_resize(size(px(wide), px(1000.)));
        window.run_until_parked();
        press(window, "ctrl-n");
        let place = |window: Window, id| window.debug_bounds(id).expect(id);
        // As tall as what's in it: with something too wide in it, a sheet was taller.
        let foot = place(window, "set-zone").bottom();
        let write = |window: Window, change: fn(&mut Draft)| {
            diary.update(window, |diary, cx| {
                change(diary.draft.as_mut().unwrap());
                cx.notify();
            });
            window.run_until_parked();
        };
        let fits = |window: Window, id| {
            let from = place(window, "set-first").left();
            let end = place(window, id).right();
            assert!(end - from <= px(292.), "{wide} {id}: {from:?} to {end:?}");
        };
        write(window, |draft| draft.start_on(Date::constant(2027, 1, 20)));
        fits(window, "set-to");
        if wide < 500. {
            assert_eq!(place(window, "set-zone").bottom(), foot);
        }
        write(window, |draft| {
            (draft.all_day, draft.last) = (true, Date::constant(2027, 1, 27));
        });
        fits(window, "set-end");
        assert!(place(window, "set-end").top() > place(window, "set-first").bottom());
    }
}

/// A shorter month's agenda has none of the next one's days under its name.
#[skaera::test]
fn an_agenda_from_the_first_ends_with_the_month(cx: &mut TestAppContext) {
    let (diary, window) = sample(cx, View::Agenda);
    let days = |window: Window, month: i8| {
        diary.update(window, |diary, _| {
            diary.cursor = CalendarCursor::day(Date::constant(2026, month, 1));
            let listing = diary.listing("");
            listing.days.iter().map(|(day, _)| *day).collect::<Vec<_>>()
        })
    };
    assert!(days(window, 11).iter().all(|day| day.month() == 11));
    let december = days(window, 12);
    assert!(december.contains(&Date::constant(2026, 12, 31)));
    assert!(december.iter().all(|day| day.month() == 12));
}

/// The small month must keep turning while the week beside it moves.
#[skaera::test]
fn sidebar_turns_into_january_without_pointer_motion(cx: &mut TestAppContext) {
    cx.disable_accessibility();
    let (diary, window) = sample(cx, View::Week);
    diary.update(window, |diary, cx| {
        diary.go_to(Date::constant(2026, 12, 29));
        cx.notify();
    });
    window.run_until_parked();
    // A Tuesday outside the main week belongs only to the sidebar.
    let tuesday = window.debug_bounds("day-2026-12-08").unwrap();
    skaera::clock::freeze_clock(Some(skaera::clock::now()));
    window.update(|_, cx| cx.set_animations_enabled(true));
    diary.update(window, |diary, cx| {
        diary.go_to(Date::constant(2027, 1, 5));
        cx.notify();
    });
    window.run_until_parked();
    for _ in 0..60 {
        skaera::clock::advance(std::time::Duration::from_millis(16));
        window.update(|window, cx| {
            window.run_next_frame(cx);
            window.set_moving();
            cx.notify(diary.entity_id());
        });
        window.run_until_parked();
    }
    skaera::clock::freeze_clock(None);
    // A replayed sidebar has no hitboxes. Check the painted selection
    // against the same cell in December. Its circle sits at the top.
    window.update(|window, _| {
        let scale = window.scale_factor();
        let marks: Vec<_> = window
            .rendered_scene()
            .fills()
            .filter_map(|(bounds, _)| {
                let width = bounds.size.width.0 / scale;
                let height = bounds.size.height.0 / scale;
                let x = bounds.left().0 / scale + width / 2.;
                let y = bounds.top().0 / scale + height / 2.;
                ((width - 28.).abs() < 1. && (height - 28.).abs() < 1. && x < 300.)
                    .then_some((x, y))
            })
            .collect();
        assert!(
            marks
                .iter()
                .any(|&(x, y)| (x - f32::from(tuesday.center().x)).abs() < 1.
                    && (y - f32::from(tuesday.top()) - 14.).abs() < 2.),
            "{marks:?} vs {tuesday:?}"
        );
    });
}
