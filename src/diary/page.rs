//! What the window looks like: the sidebar, the header, the three views and
//! the foot.

use super::settings::Page;
use super::{Card, Diary, Kept, LOW, Listing, Open, Room, VIEWS, View, plus};
use crate::entries::{self, Entry, Group, agenda};
use henday_core::When;
use skaera::widgets::calendar::{Date, DateTime};
use skaera::widgets::dialog::content_palette;
use skaera::widgets::icons::icon;
use skaera::widgets::menu::Align;
use skaera::widgets::motion::{self, OpeningRows, reveal_still};
use skaera::widgets::navigation::{breakpoints, floating_palette, floating_room, page_title};
use skaera::widgets::style::{radius, space, text};
use skaera::widgets::toast::ToastAction;
use skaera::widgets::{
    ActionRow, Banner, BannerKind, Button, ButtonPill, ButtonSize, Calendar, CalendarColour,
    CalendarCursor, CalendarEvent, CalendarSlot, CheckButton, EventTime, HeaderBar, Menu,
    MenuButton, MenuItem, MonthView, NavigationPage, OverlaySplitView, Pager, Popover,
    PreferencesGroup, ScrolledWindow, SearchBar, SearchEntry, StatusIndicator, StatusPage, Style,
    ToastOverlay, ViewSwitcher, ViewSwitcherBar, ViewSwitcherItem, WeekView, window,
};
use skaera::{
    AnyElement, Bounds, Context, Div, ElementId, FontWeight, Hsla, Kept as Recorded, Pixels,
    SharedString, Stateful, Window, canvas, div, kept, prelude::*, px, rgb,
};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

/// `element`, keeping where it's drawn in `bounds`.
pub(super) fn noted(element: Stateful<Div>, bounds: &Rc<Cell<Bounds<Pixels>>>) -> Stateful<Div> {
    let bounds = bounds.clone();
    element.relative().child(
        canvas(move |drawn, _, _| bounds.set(drawn), |_, _, _, _| {})
            .absolute()
            .inset_0(),
    )
}

/// A bar in a calendar's `colour`, as tall as what it's beside.
pub(super) fn bar(colour: CalendarColour, style: &Style) -> Div {
    div()
        .flex_none()
        .w(px(4.))
        .rounded_full()
        .bg(colour.colour(style))
}

/// An icon button, round as the window's own are. On a `phone` it's in a pill, as what
/// floats at the foot is.
fn round(button: Button, phone: bool) -> Button {
    match phone {
        true => button.in_pill(),
        false => button.pill().flat(),
    }
}

/// How many events are listed at first, and how many more as they've been scrolled through.
const LISTED: usize = 40;

/// "Monday, December 21", with "Today" or "Tomorrow" where it is, and the year if it's
/// another.
fn day_title(date: Date, today: Date) -> String {
    let day = date.strftime("%A, %B %-d");
    match date {
        _ if date == today => format!("Today, {day}"),
        _ if date == plus(today, 1) => format!("Tomorrow, {day}"),
        _ if date.year() != today.year() => format!("{day}, {}", date.year()),
        _ => day.to_string(),
    }
}

impl Diary {
    /// A part of the window that `key` says all about, but for the style: not
    /// made again while things only move.
    fn still<K: PartialEq + 'static>(
        id: &'static str,
        key: K,
        style: &Style,
        cx: &Context<Self>,
        build: impl FnOnce(&Diary, &Style, &mut Window, &mut Context<Diary>) -> AnyElement + 'static,
    ) -> Recorded<(K, Style, f32)> {
        let diary = cx.entity();
        kept(
            id,
            (key, style.clone(), text::scale()),
            move |window, cx| {
                diary.update(cx, |diary, cx| {
                    let style = cx.global::<Style>().clone();
                    build(diary, &style, window, cx)
                })
            },
        )
    }

    /// An icon alone in a header, its tooltip its label and the keys that do
    /// the same.
    fn icon_button(
        &self,
        id: &'static str,
        icon: &'static str,
        (label, keys): (&'static str, Option<&'static str>),
        style: &Style,
        cx: &Context<Self>,
        act: impl Fn(&mut Diary, &mut Window, &mut Context<Diary>) + 'static,
    ) -> Stateful<Div> {
        let act = Self::act(cx, act);
        let button = round(Button::new(id), false)
            .size(ButtonSize::Icon)
            .icon(icon)
            .label(label)
            .when_some(keys, Button::shortcut)
            .on_click(move |_, window, cx| act(window, cx))
            .build(style);
        self.ring.control(button, id.into(), radius::PILL, cx)
    }

    /// Back or on by what's shown.
    fn step_button(&self, by: i32, style: &Style, cx: &Context<Self>) -> Stateful<Div> {
        let week = self.view == View::Week;
        let (id, icon, label) = match (by < 0, week) {
            (true, true) => ("previous", "go-previous", "Previous week"),
            (true, false) => ("previous", "go-previous", "Previous month"),
            (false, true) => ("next", "go-next", "Next week"),
            (false, false) => ("next", "go-next", "Next month"),
        };
        let keys = Some(if by < 0 { "pageup" } else { "pagedown" });
        self.icon_button(id, icon, (label, keys), style, cx, move |diary, _, _| {
            diary.step(by)
        })
    }

    /// A day in the month being shown.
    pub(super) fn month_shown(&self) -> Date {
        match self.view {
            View::Month => MonthView::month_from(self.top, self.starts()),
            View::Week => self.from,
            View::Agenda => self.cursor.date,
        }
    }

    /// What's shown: "December 2026", "December 21 to 27, 2026".
    fn title(&self, room: Room) -> String {
        if self.view != View::Week || room == Room::Phone {
            return self.month_shown().strftime("%B %Y").to_string();
        }
        let (first, days) = self.week(room);
        let last = plus(first, days as i32 - 1);
        let from = match first.year() == last.year() {
            true => "%B %-d",
            false => "%B %-d, %Y",
        };
        let to = match first.month() == last.month() {
            true => "%-d, %Y",
            false => "%B %-d, %Y",
        };
        format!("{} to {}", first.strftime(from), last.strftime(to))
    }

    fn header(
        &self,
        room: Room,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> HeaderBar {
        // Lit while the search is open; another press closes it.
        let act = Self::act(cx, Self::toggle_search);
        let phone = room == Room::Phone;
        let page = style;
        let style = &if phone {
            floating_palette(style)
        } else {
            style.clone()
        };
        let search = round(Button::new("find"), phone)
            .size(ButtonSize::Icon)
            .icon("system-search")
            .label("Search")
            .shortcut("ctrl-f")
            .chosen(self.searching)
            .on_click(move |_, window, cx| act(window, cx))
            .build(style)
            .debug_selector(|| "find".into());
        let search = self.ring.control(search, "find".into(), radius::PILL, cx);
        // Where there's a calendar that could be added to.
        let add = self.can_set().then(|| {
            let act = Self::act(cx, Self::add_one);
            let button = round(Button::new("add"), phone)
                .size(ButtonSize::Icon)
                .icon("list-add")
                .label("Add event")
                .shortcut("ctrl-n")
                .chosen(self.adding_from_button())
                .on_click(move |_, window, cx| act(window, cx))
                .build(style);
            let button = self.ring.control(button, "add".into(), radius::PILL, cx);
            noted(button, &self.plus)
        });
        let header = HeaderBar::new("header")
            .on_close(Self::act(cx, Self::request_close))
            .gap(px(space::S));
        if room == Room::Phone {
            // The month is said under it, large.
            // The calendars are where a wider window has its sidebar.
            // They're behind it, so it's marked while any invitation waits.
            let label = match self.waiting.is_empty() {
                true => "Calendars",
                false => "Calendars, with invitations to answer",
            };
            let button = Button::new("calendars")
                .floating()
                .size(ButtonSize::Icon)
                .icon("calendars")
                .label(label)
                .on_click(Self::on(cx, |diary, _| diary.show_dialog(Open::Calendars)))
                .build(page);
            let button = self
                .ring
                .control(button, "calendars".into(), radius::PILL, cx);
            let marked = div()
                .relative()
                .child(button)
                .when(!self.waiting.is_empty(), |button| {
                    let mark = div().size(px(8.)).rounded_full().bg(style.accent);
                    button.child(mark.absolute().top(px(2.)).right(px(2.)))
                });
            let does = ButtonPill::new("does-pill")
                .button(search)
                .when_some(add, ButtonPill::button)
                .button(self.main_menu(style, window, cx));
            return header
                .start_buttons(true)
                .start(marked)
                .title(div())
                .end(does.build(page));
        }
        let out = self.flap_out(room);
        let act = Self::act(cx, move |diary, _, _| diary.flap = Some(!out));
        // Lit while the sidebar's out. Pressed or not says the rest, so its
        // name stays the same.
        let flap = round(Button::new("sidebar"), phone)
            .size(ButtonSize::Icon)
            .icon("sidebar-show")
            .label("Sidebar")
            .tooltip(if out { "Hide sidebar" } else { "Show sidebar" })
            .shortcut("ctrl-b")
            .chosen(out)
            .on_click(move |_, window, cx| act(window, cx))
            .build(style);
        let flap = self.ring.control(flap, "sidebar".into(), radius::PILL, cx);
        header
            .start_buttons(!out)
            .start(flap)
            .title(page_title("title", self.title(room), style))
            .end(search)
            .when_some(add, HeaderBar::end)
    }

    fn adding_from_button(&self) -> bool {
        self.card.open && self.card.what == Some(Card::Draft) && self.card.from == self.plus.get()
    }

    /// Along the foot: today, with the way back and on beside it, and the views. Where
    /// it floats, as on a phone, the days are swiped, or a phone's arrows are over them.
    fn view_bar(&self, room: Room, style: &Style, cx: &Context<Self>) -> Stateful<Div> {
        let days = room == Room::Phone;
        let shown = VIEWS
            .iter()
            .position(|view| view.0 == self.view)
            .unwrap_or(0);
        let items = VIEWS.iter().map(|&(view, icon)| {
            let name = view.name(days);
            ViewSwitcherItem::new(format!("view-{name}"), name).icon(icon)
        });
        let choose = cx.listener(|diary, &at: &usize, window, cx| {
            diary.choose_view(VIEWS[at].0, window, cx);
            cx.notify();
        });
        let go = Self::act(cx, |diary, window, cx| {
            diary.leave_search(window, cx);
            diary.go_to(diary.today());
        });
        if self.floats() {
            let today = ViewSwitcherItem::new("today", "Today").icon("today");
            return items
                .fold(
                    ViewSwitcherBar::new("views").label("View"),
                    ViewSwitcherBar::item,
                )
                .action(today, go)
                .active(shown)
                .on_activate(choose)
                .build_with(style, |at, tab| {
                    let id = match at < VIEWS.len() {
                        true => ("view", at).into(),
                        false => "today".into(),
                    };
                    self.ring.control(tab, id, radius::PILL, cx)
                });
        }
        let today = Button::new("today")
            .flat()
            .label("Today")
            .on_click(move |_, window, cx| go(window, cx))
            .build(style);
        let today = self.ring.control(today, "today".into(), radius::BUTTON, cx);
        let views = items
            .fold(ViewSwitcher::new("views").label("View"), ViewSwitcher::item)
            .active(shown)
            .on_activate(choose)
            .build_with(style, |at, tab| {
                self.ring
                    .control(tab, ("view", at).into(), radius::BUTTON, cx)
            });
        div()
            .id("foot-section")
            .flex_none()
            .w_full()
            .px(px(space::S))
            .py(px(space::S))
            .border_t_1()
            .border_color(style.divider)
            .flex()
            .items_center()
            .gap(px(space::XS))
            .child(self.step_button(-1, style, cx))
            .child(today)
            .child(self.step_button(1, style, cx))
            .child(div().flex_1())
            .child(views)
            .focus_section()
    }

    /// Whether the bar with the views floats over the page's foot: on a phone, and lying on
    /// its side too, where a bar of its own would take much of the height.
    fn floats(&self) -> bool {
        self.phone || self.low
    }

    fn main_menu(
        &self,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let settings = MenuItem::new("menu-settings", "Settings")
            .shortcut("ctrl-,")
            .on_activate(Self::act(cx, |diary, _, _| {
                diary.show_settings(Page::General)
            }));
        let import = MenuItem::new("menu-import", "Import a file")
            .on_activate(Self::act(cx, Self::choose_file));
        let import = (self.can_set() && self.new_in().is_some()).then_some(import);
        let shortcuts = MenuItem::new("menu-shortcuts", "Keyboard shortcuts")
            .shortcut("ctrl-?")
            .on_activate(Self::act(cx, |diary, _, _| {
                diary.show_dialog(Open::Shortcuts)
            }));
        let about = MenuItem::new("menu-about", "About Henday")
            .on_activate(Self::act(cx, |diary, _, _| diary.show_dialog(Open::About)));
        let menu = Menu::new()
            .items(import)
            // Only where there are keys to press.
            .items((!window.types_on_screen()).then_some(shortcuts))
            .item(about)
            .items(self.can_set().then_some(settings));
        MenuButton::new("main-menu")
            .map(|button| {
                if self.phone {
                    button.in_pill()
                } else {
                    button.pill()
                }
            })
            .icon("open-menu")
            .label("Menu")
            .menu(menu)
            .focus_ring(&self.ring)
            .build(style, window, cx)
    }

    /// The calendars, under headings for where they are.
    pub(super) fn calendars(
        &self,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut list = div()
            .flex()
            .flex_col()
            .children(self.invitations_row(style, cx));
        for group in Group::ALL {
            if self.settings.hides(group) {
                continue;
            }
            let words = group.words();
            let does = match group {
                Group::Mine => Some(self.icon_button(
                    "new-calendar",
                    "list-add",
                    ("New calendar", None),
                    style,
                    cx,
                    |diary, _, cx| diary.new_calendar(Group::Mine, cx),
                )),
                Group::ICloud if self.can_change_online() => Some(self.icon_button(
                    "new-icloud-calendar",
                    "list-add",
                    ("New iCloud calendar", None),
                    style,
                    cx,
                    |diary, _, cx| diary.new_calendar(Group::ICloud, cx),
                )),
                _ => None,
            };
            let within: Vec<_> = (0..self.sources.len())
                .filter(|&at| self.sources[at].group == group)
                .collect();
            if within.is_empty() && does.is_none() {
                continue;
            }
            list = list.child(
                div()
                    .pt(px(space::L))
                    .pl(px(space::M))
                    .min_h(px(36. + space::L))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .id(words)
                            .role(skaera::Role::Heading)
                            .aria_label(words)
                            .flex_1()
                            .font_weight(FontWeight::BOLD)
                            .child(words),
                    )
                    .children(does),
            );
            for at in within {
                list = list.child(self.source(at, style, window, cx));
            }
        }
        list
    }

    /// The small month, over the calendars.
    fn side(&self, style: &Style, window: &mut Window, cx: &mut Context<Self>) -> NavigationPage {
        // The same while the events move beside it, or it slides itself.
        let shown = (
            (
                self.cursor.date,
                self.browsing,
                self.month_shown().first_of_month(),
            ),
            (self.view, self.today(), self.colouring, self.low),
            (
                self.sources.clone(),
                self.settings.clone(),
                self.status(style),
                self.mixing,
                (self.waiting.len(), self.can_change_online()),
            ),
        );
        let content = Self::still("side", shown, style, cx, |diary, style, window, cx| {
            diary.side_content(style, window, cx).into_any_element()
        });
        NavigationPage::new("calendars", "Henday")
            .end(self.main_menu(style, window, cx))
            .content(content.live_under_pointer().size_full())
    }

    fn side_content(
        &self,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (words, colour) = self.status(style);
        let date = self.cursor.date;
        // The month scrolled to, unless it's the chosen day's.
        let scrolled = self.month_shown().first_of_month();
        let beside = match self.view {
            View::Month if scrolled != date.first_of_month() => scrolled,
            _ => date,
        };
        let month = Calendar::new("small-month", self.browsing.unwrap_or(beside))
            .week_starts(self.starts())
            .today(self.today())
            .selected(Some(date))
            .when(self.view == View::Week, |month| {
                month.showing(WeekView::start(date, self.starts()), 7)
            })
            .year_arrows(true)
            .day_size(28.)
            .focus(&self.days)
            .focus_ring(&self.ring)
            // Looking through the months leaves the events where they are.
            .on_cursor(Self::on(cx, |diary, &date| diary.browsing = Some(date)))
            .on_select(Self::on(cx, |diary, &date| diary.go_to(date)))
            .build(style, window, cx);
        let content = div()
            .px(px(space::M))
            .pb(px(space::M))
            .flex()
            .flex_col()
            .child(month)
            .child(self.calendars(style, window, cx));
        let status = div()
            .flex_none()
            .px(px(space::M * 2.))
            .py(px(space::L))
            .child(
                StatusIndicator::new("status", words)
                    .colour(colour)
                    .muted(true)
                    .when(self.in_trouble(), StatusIndicator::announced)
                    .build(style),
            );
        // Always in sight, unless that leaves the calendars too little.
        let (within, under) = match self.low {
            true => (Some(status), None),
            false => (None, Some(status)),
        };
        div()
            .id("sidebar-section")
            .track_focus(&self.side)
            .size_full()
            .flex()
            .flex_col()
            .child(
                div().flex_1().min_h_0().child(
                    ScrolledWindow::new("sidebar-scroll", &self.side_scroll, &self.side_bar)
                        .child(div().child(content).children(within))
                        .build(style)
                        .size_full(),
                ),
            )
            .children(under)
            .focus_section()
    }

    /// Whether how the calendars are doing is something to be told of. Not
    /// each time they sync, which is every few minutes.
    pub(super) fn in_trouble(&self) -> bool {
        matches!(self.kept, Kept::Unsaved | Kept::Failed(_)) || self.sync_failed()
    }

    /// How the calendars are doing, at the foot of the sidebar: what's
    /// wrong here before how it is online.
    pub(super) fn status(&self, style: &Style) -> (String, Hsla) {
        let (words, wrong) = match self.kept {
            Kept::Sample => ("Sample events, not saved".into(), false),
            Kept::Opening => ("Opening".into(), false),
            Kept::Unsaved => ("Couldn’t save, trying again".into(), true),
            Kept::Failed(_) => ("Not available".into(), true),
            Kept::Saved => self
                .online_words()
                .unwrap_or(("Saved on this device".into(), false)),
        };
        (words, if wrong { style.error } else { style.muted })
    }

    /// A calendar: whether it's shown, and at its end what opens its colour.
    fn source(
        &self,
        at: usize,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let source = &self.sources[at];
        let raised = content_palette(style);
        let open = self.colouring == Some(at);
        let colour = Popover::new(format!("colour-card-{at}"))
            .label(source.name.clone())
            .width(320.);
        let colour = match open {
            true => colour.child(self.colour_card(at, &raised, window, cx)),
            false => colour,
        };
        let colour = MenuButton::new(format!("colour-{at}"))
            .child(icon("info", 18.).text_color(style.muted))
            .label(match self.can_name(at) {
                true => format!("Name and colour of {}", source.name),
                false => format!("Colour of {}", source.name),
            })
            .align(Align::End)
            .focus_ring(&self.ring)
            .open(open)
            .on_toggle(cx.listener(move |diary, &open: &bool, _, cx| {
                // Closed first: what's typed next is another's name.
                diary.close_colours_as_typed(cx);
                let name = diary.sources[at].name.clone();
                if open {
                    diary
                        .naming
                        .update(cx, |field, cx| field.set_text(name, cx));
                }
                diary.colouring = open.then_some(at);
                // The sliders start from the colour it has.
                let style = cx.global::<Style>();
                (diary.colour, diary.mixing) = match diary.sources[at].colour {
                    CalendarColour::Custom(own) => (rgb(own).into(), true),
                    accent => (accent.colour(style), false),
                };
                cx.notify();
            }))
            .popover(colour)
            .build(style, window, cx);
        // Over the row's end, a control of its own: there while the pointer or
        // the keyboard is, and always for a finger.
        let button = self
            .ring
            .existing(&ElementId::Name(format!("colour-{at}").into()));
        let on_it =
            window.focus_visible() && button.is_some_and(|button| button.is_focused(window));
        let seen = self.phone || window.touched() || open || on_it || self.over_source == Some(at);
        div()
            .id(SharedString::from(format!("calendar-{at}")))
            .relative()
            .on_hover(cx.listener(move |diary, &over: &bool, _, cx| {
                if over {
                    diary.over_source = Some(at);
                } else if diary.over_source == Some(at) {
                    diary.over_source = None;
                }
                cx.notify();
            }))
            .child(
                CheckButton::new(format!("show-{at}"), source.shown)
                    .label(source.name.clone())
                    .flat(source.colour.colour(style), 44.)
                    .focus_ring(&self.ring)
                    .on_toggle(Self::on(cx, move |diary, &on| {
                        diary.show_source(at, on);
                    }))
                    .build(style, cx),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right_0()
                    .flex()
                    .items_center()
                    .text_color(style.muted)
                    .child(
                        reveal_still(
                            SharedString::from(format!("calendar-{at}-end")),
                            seen,
                            colour,
                        )
                        .reachable(),
                    ),
            )
    }

    fn month(
        &self,
        events: Rc<[CalendarEvent]>,
        phone: bool,
        style: &Style,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        MonthView::new("month", &self.cursor, events)
            .scrolling(
                self.top,
                &self.rows,
                Self::on(cx, |diary, &by: &i32| {
                    diary.top = MonthView::row_on(diary.top, by, diary.starts());
                    diary.browsing = None;
                }),
            )
            .week_starts(self.starts())
            .clock(self.settings.clock())
            .today(self.today())
            .open_days(phone)
            // A phone has them over the page.
            .weekdays(!phone)
            .when(self.floats(), |month| {
                month.room_below(floating_room(window))
            })
            .focus(&self.page)
            .focus_ring(&self.ring)
            .on_cursor(Self::on(cx, |diary, at: &CalendarCursor| diary.move_to(at)))
            .on_activate(
                cx.listener(|diary, opened, window, cx| diary.activate(opened, window, cx)),
            )
            .build(style, window)
    }

    /// A phone's strip: the week its two days start in, to choose others
    /// from. What's marked on it is what the hours show, wherever a swipe or
    /// a slide has them, so the two go together.
    fn days(&self, style: &Style, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let marked: Rc<[(Date, Date)]> = self.shown().map(Entry::days).collect();
        let mut strip = Pager::new("strip", &self.strip)
            .on_turn(Self::on(cx, |diary, &by: &i32| diary.turn_strip(by)));
        for at in self.strip.in_sight(1) {
            let marked = marked.clone();
            let week = Calendar::new("days", plus(self.from, at * 7))
                .week_starts(self.starts())
                .weekdays(false)
                .today(self.today())
                .selected(Some(self.from))
                .showing(self.from, 2)
                .going(self.hours.offset())
                .sliding(self.strip.is_moving())
                .day_size(34.)
                .heading(false)
                .one_week(true)
                .has_events(move |date| {
                    marked
                        .iter()
                        .any(|(first, last)| (first..=last).contains(&&date))
                })
                .on_cursor(Self::on(cx, |diary, &date| diary.go_to(date)))
                .on_select(Self::on(cx, |diary, &date| diary.go_to(date)))
                // Only the one that's staying has the keyboard.
                .when(at == 0, |week| {
                    week.focus(&self.days).focus_ring(&self.ring)
                })
                .build(style, window, cx);
            strip = strip.page(at, div().pb(px(space::S)).child(week));
        }
        div()
            .id("days-section")
            .flex_none()
            .child(strip.build(window))
            .focus_section()
    }

    /// The hours of a week, or of a phone's two days, with others a swipe
    /// away.
    fn hours(
        &self,
        room: Room,
        events: Rc<[CalendarEvent]>,
        style: &Style,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let (first, days) = self.week(room);
        // Shown on the hours it was started from. The header's button starts
        // one of no hours in particular: its card says when.
        let adding = self.draft.as_ref().filter(|draft| {
            draft.id.is_none()
                && self.card.open
                && self.card.what == Some(Card::Draft)
                && !self.adding_from_button()
        });
        let adding = adding.and_then(|draft| match draft.when(cx) {
            Ok(When::Timed { start, end, .. }) => {
                let source = &self.sources[draft.calendar];
                let time = EventTime::Timed { start, end };
                let event = CalendarEvent::new("adding", draft.name(cx), time);
                Some(event.calendar(source.name.clone(), source.colour))
            }
            _ => None,
        });
        WeekView::new("week", first, &self.cursor, events, &self.scroll, &self.bar)
            .days(days)
            .scrolling(
                &self.hours,
                Self::on(cx, |diary, &days: &i32| diary.turn_hours(days)),
            )
            .now(self.now)
            .clock(self.settings.clock())
            .when(self.floats(), |week| week.room_below(floating_room(window)))
            .when_some(adding, WeekView::adding)
            .focus(&self.page)
            .focus_ring(&self.ring)
            .on_cursor(Self::on(cx, |diary, at: &CalendarCursor| diary.move_to(at)))
            .on_activate(
                cx.listener(|diary, opened, window, cx| diary.activate(opened, window, cx)),
            )
            .on_create(cx.listener(|diary, slot: &CalendarSlot, window, cx| {
                diary.move_to(&CalendarCursor::day(slot.start.date()));
                diary.add(slot.start, slot.bounds, window, cx);
            }))
            .build(style, window)
    }

    /// The events a day from the cursor's on, or those a search found.
    fn agenda(&self, words: &str, phone: bool, style: &Style, cx: &Context<Self>) -> AnyElement {
        let listing = self.listing(words);
        if listing.days.is_empty() {
            let (title, line) = match words.is_empty() {
                true => (
                    "Nothing coming up",
                    "Your calendars have no events in the month after this day.",
                ),
                false => (
                    "Nothing found",
                    "No event’s title, place or notes have those words.",
                ),
            };
            return StatusPage::new("nothing", title)
                .icon("view-agenda")
                .description(line)
                .build(style)
                .into_any_element();
        }
        // More of them, with a page's height still to scroll.
        let scroll = &self.list_scroll;
        let left = scroll.max_offset().height + scroll.offset().y;
        let most = self.listed.get();
        if most < listing.count && left < scroll.bounds().size.height {
            self.listed.set(most + LISTED);
        }
        let most = self.listed.get();
        let shown = (
            (
                self.cursor.date,
                words.to_owned(),
                phone,
                most.min(listing.count),
            ),
            (self.today(), self.settings.clock(), self.listed_from()),
        );
        let groups = Self::still(
            "days-listed",
            shown,
            style,
            cx,
            move |diary, style, _, cx| {
                let mut before = 0;
                let days = listing.days.iter().take_while(|(_, on)| {
                    let within = before < most;
                    before += on.len();
                    within
                });
                let groups = days.enumerate().map(|(at, (day, on))| {
                    let on: Vec<_> = on.iter().map(|&entry| &diary.entries[entry]).collect();
                    let group = diary.group(*day, &on, at == 0, phone, style, cx);
                    // What's gone by, after what's to come.
                    let heading = (at == listing.coming).then(|| {
                        div()
                            .id("earlier")
                            .role(skaera::Role::Heading)
                            .aria_label("Earlier")
                            .pb(px(space::L))
                            .text_size(text::TITLE_3.px())
                            .line_height(text::TITLE_3.line_px())
                            .font_weight(FontWeight::BOLD)
                            .child("Earlier")
                    });
                    div().children(heading).child(group)
                });
                div()
                    .flex()
                    .flex_col()
                    .gap(px(space::XL))
                    .children(groups)
                    .into_any_element()
            },
        );
        self.listed(groups.fits().w_full(), style)
            .into_any_element()
    }

    /// A month's events from the cursor's day on, or those a search found.
    pub(super) fn listing(&self, words: &str) -> Rc<Listing> {
        let today = self.today();
        let key = (
            words.to_lowercase(),
            self.cursor.date,
            today,
            self.listed_from(),
        );
        let mut made = self.listing.borrow_mut();
        if let Some((before, listing)) = &*made
            && *before == key
        {
            return listing.clone();
        }
        // Another list is seen from its start. The same one, with an event changed in it,
        // stays where it is.
        if made
            .as_ref()
            .is_none_or(|(before, _)| (&before.0, before.1) != (&key.0, key.1))
        {
            self.listed.set(LISTED);
            self.list_scroll.set_offset(skaera::point(px(0.), px(0.)));
        }
        let (days, coming) = match words.is_empty() {
            true => {
                // A month, however long it is: from its first day, none of the next.
                let from = self.cursor.date;
                let until = from.saturating_add(jiff::Span::new().months(1));
                let days = agenda(self.shown(), from, (until - from).get_days());
                let count = days.len();
                (days, count)
            }
            false => {
                // Declined ones too: there's no other way back to them.
                let found = self
                    .entries
                    .iter()
                    .filter(|entry| self.sources[entry.calendar].seen() && entry.matches(&key.0));
                entries::found(found, today)
            }
        };
        let places: HashMap<_, _> = self
            .entries
            .iter()
            .enumerate()
            .map(|(at, entry)| (entry.id, at))
            .collect();
        let place = |entry: &Entry| places[&entry.id];
        let days: Vec<(Date, Vec<usize>)> = days
            .into_iter()
            .map(|(day, on)| (day, on.into_iter().map(place).collect()))
            .collect();
        let listing = Rc::new(Listing {
            count: days.iter().map(|(_, on)| on.len()).sum(),
            days,
            coming,
        });
        let (_, listing) = made.insert((key, listing));
        listing.clone()
    }

    /// How many a search found, for screen readers alone: anyone else sees.
    fn found_words(&self, words: &str) -> Stateful<Div> {
        let found = match self.listing(words).count {
            0 => "Nothing found".to_owned(),
            1 => "1 event found".to_owned(),
            many => format!("{many} events found"),
        };
        div()
            .id("found")
            .role(skaera::Role::Status)
            .aria_live(skaera::Live::Polite)
            .aria_label(found)
    }

    /// Rows down the middle of the page, scrolled.
    fn listed(&self, rows: impl IntoElement, style: &Style) -> Stateful<Div> {
        let column = div()
            .w_full()
            .max_w(px(632.))
            .mx_auto()
            .px(px(space::L))
            .pt(px(space::S))
            .pb(px(space::XL))
            .child(rows);
        div()
            .id("list-section")
            .size_full()
            .child(
                ScrolledWindow::new("list", &self.list_scroll, &self.list_bar)
                    .child(column)
                    .build(style)
                    .size_full(),
            )
            .focus_section()
    }

    /// A day's events, as rows. The keyboard starts on the `first` day's
    /// first.
    fn group(
        &self,
        day: Date,
        entries: &[&Entry],
        first: bool,
        phone: bool,
        style: &Style,
        cx: &Context<Self>,
    ) -> Div {
        let rows = entries.iter().enumerate().map(|(at, entry)| {
            let row = self.row(day, entry, phone, style, cx);
            row.when(first && at == 0, |row| row.track_focus(&self.first))
        });
        PreferencesGroup::new()
            .heading(day_title(day, self.today()))
            .rows(rows)
            .build(style)
    }

    /// An event: on a phone its times are one over the other, to leave its
    /// title the width.
    fn row(
        &self,
        day: Date,
        entry: &Entry,
        phone: bool,
        style: &Style,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let source = &self.sources[entry.calendar];
        let clock = |at: DateTime| self.settings.clock().words(at.time());
        let when = match entry.time {
            EventTime::AllDay { .. } => "All day".to_owned(),
            EventTime::Timed { start, end } => format!("{} to {}", clock(start), clock(end)),
        };
        let times = match entry.time {
            EventTime::Timed { start, end } if phone => vec![clock(start), clock(end)],
            _ => vec![when.clone()],
        };
        let times = times.into_iter().map(|time| div().child(time));
        let mut under = source.name.to_string();
        if !entry.place.is_empty() {
            under.push_str(&format!(", {}", entry.place));
        }
        if entry.declined() {
            under.push_str(", not going");
        }
        let last = entry.days().1;
        if last > day {
            under.push_str(&format!(", until {}", last.strftime("%a, %b %-d")));
        }
        let from = Rc::new(Cell::new(Bounds::default()));
        let (id, bounds) = (entry.id, from.clone());
        let row = ActionRow::new(entry.title.clone())
            .id(format!("row-{id}-{day}"))
            .subtitle(under)
            .prefix(
                div()
                    .flex()
                    .items_center()
                    .gap(px(space::M))
                    .child(
                        div()
                            .w(px(if phone { 48. } else { 100. } * text::scale()))
                            .text_size(text::SECONDARY.px())
                            .text_color(style.muted)
                            .children(times),
                    )
                    .child(bar(source.colour, style).h(px(32. * text::scale()))),
            )
            .on_click(Self::on(cx, move |diary, _| diary.see(id, bounds.get())))
            .build(style)
            .aria_label(format!("{}, {when}", entry.title));
        noted(row, &from)
    }

    fn events_page(
        &self,
        room: Room,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> NavigationPage {
        let phone = room == Room::Phone;
        let shown = (
            (self.title(room), self.flap_out(room), self.searching),
            (
                room,
                window.is_window_active(),
                window.is_maximized(),
                self.waiting.is_empty(),
                self.can_set(),
                self.adding_from_button(),
            ),
        );
        let header = Self::still(
            "header-kept",
            shown,
            style,
            cx,
            move |diary, style, window, cx| {
                diary.header(room, style, window, cx).into_any_element()
            },
        );
        let foot = Self::still(
            "foot",
            (room, self.floats(), self.view),
            style,
            cx,
            move |diary, style, _, cx| diary.view_bar(room, style, cx).into_any_element(),
        );
        let words = self.search.read(cx).text().trim().to_owned();
        let found = self.found(cx);
        let section = |view: Stateful<Div>| {
            div()
                .id("events-section")
                .size_full()
                .child(view)
                .focus_section()
                .into_any_element()
        };
        let page = match self.view {
            _ if let Kept::Failed(error) = &self.kept => {
                StatusPage::new("failed", "Your calendar couldn’t be opened")
                    .icon("dialog-warning")
                    .description(format!("{error}. Nothing in it has been changed."))
                    .build(style)
                    .into_any_element()
            }
            _ if found => self.agenda(&words, phone, style, cx),
            View::Agenda => self.agenda("", phone, style, cx),
            View::Week => section(self.hours(room, self.events(), style, window, cx)),
            View::Month => section(self.month(self.events(), phone, style, window, cx)),
        };
        // What the bar gives back and what the rows then take: the view is laid out once for it.
        let making = motion::Room::default();
        let bar = SearchBar::new("search-bar", self.searching)
            .making_room(&making)
            .entry(SearchEntry::new("search", self.search.clone()).build(style, cx));
        let steps = (phone && !found).then(|| {
            let of = self.month_shown();
            let month = div()
                .flex()
                .items_baseline()
                .gap(px(space::S))
                .child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .child(of.strftime("%B").to_string()),
                )
                .child(
                    div()
                        .font_weight(FontWeight::NORMAL)
                        .text_color(style.muted)
                        .child(of.year().to_string()),
                );
            // The next one's name fades in as its days go by.
            let key = (of.year(), of.month());
            let month = motion::crossfade("month-comes", key, style.main, month);
            div()
                .id("steps-section")
                .flex_none()
                .pl(px(space::L))
                .pr(px(space::S))
                .pb(px(space::S))
                .flex()
                .items_center()
                .child(
                    div()
                        .id("shown")
                        .debug_selector(|| "month-shown".into())
                        .role(skaera::Role::Heading)
                        .aria_label(self.title(room))
                        .flex_1()
                        .min_w_0()
                        .h(text::LARGE_TITLE.line_px())
                        .text_size(text::LARGE_TITLE.px())
                        .line_height(text::LARGE_TITLE.line_px())
                        .child(month),
                )
                .child(self.step_button(-1, style, cx))
                .child(self.step_button(1, style, cx))
                .focus_section()
        });
        // What's the same in one view as in the next is over them, and stays still.
        let lettered = phone && !found && self.view != View::Agenda;
        let letters = lettered.then(|| Calendar::weekday_letters(self.starts(), style));
        let over = OpeningRows::new("over-view").making_room(&making);
        let over = match steps {
            Some(steps) => over.row("steps", steps),
            None => over,
        };
        let over = match letters {
            Some(letters) => over.row("letters", letters),
            None => over,
        };
        let days =
            (phone && !found && self.view == View::Week).then(|| self.days(style, window, cx));
        let view = div()
            .size_full()
            .flex()
            .flex_col()
            .children(days)
            .child(div().flex_1().min_h_0().child(page));
        // Another view fades in over the last, and so do other days that are listed.
        let listed = self.view == View::Agenda || found;
        let from = (listed && words.is_empty()).then_some(self.cursor.date);
        let key = (self.view as u8, found, from);
        // A month is seen from further off than its days.
        let near = i32::from(self.view != View::Month || found);
        let view = motion::crossfade("view-comes", key, style.main, view).near(near);
        let sign_in = Self::act(cx, Self::show_sign_in);
        let sign_in = move |_: &skaera::ClickEvent, window: &mut Window, cx: &mut skaera::App| {
            sign_in(window, cx)
        };
        let content = div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("search-section")
                    .flex_none()
                    .child(bar)
                    .children((found && !words.is_empty()).then(|| self.found_words(&words)))
                    .focus_section(),
            )
            .child(
                Banner::new("signed-out", "iCloud needs you to sign in again")
                    .kind(BannerKind::Warning)
                    .revealed(self.signed_out())
                    .primary_button("Sign in", sign_in)
                    .narrow(phone)
                    .focus_ring(&self.ring),
            )
            .child(div().flex_none().child(over))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(motion::steady(&making, view)),
            );
        // A phone's page is laid out another way: it fades in over the other.
        let content = motion::crossfade("room-comes", phone, style.main, content);
        let events = NavigationPage::new("events", self.title(room))
            .header(
                div()
                    .id("header-section")
                    .child(header.fits().live_under_pointer().w_full())
                    .focus_section(),
            )
            .content(content);
        let foot = foot.fits().live_under_pointer().flex_none().w_full();
        match self.floats() {
            true => events.floating_bar(foot),
            false => events.bottom_bar(foot),
        }
    }
}

impl Render for Diary {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.open_waiting_file(window, cx);
        self.ring.begin();
        let style = cx.global::<Style>().clone();
        let floating = window::floating(window);
        window::set_inset(floating, window);
        self.dialog.sync(self.open.as_ref(), motion::animate(cx));
        let room = Room::of(breakpoints::available_width(window));
        let phone = room == Room::Phone;
        self.phone = phone;
        self.types_on_screen = window.types_on_screen();
        self.touched = window.touched();
        self.low = window.viewport_size().height < px(LOW);
        self.reach_on();
        self.check_cursor();
        if self.view == View::Month && !std::mem::replace(&mut self.fitted, true) {
            // Drawn once it has its height, for the week today's in to be in sight.
            cx.on_next_frame(window, |diary, _, cx| {
                diary.top = diary.top_with(diary.top, diary.cursor.date);
                cx.notify();
            });
        }
        // Widened, the window has its sidebar for them.
        if !phone && self.open == Some(Open::Calendars) {
            self.close_dialog();
        }
        // Narrowed to a phone's width too, for it to slide away. There, the
        // calendars are a sheet.
        let sheet = self.open == Some(Open::Calendars);
        let side = (!sheet).then(|| self.side(&style, window, cx));
        let events = self.events_page(room, &style, window, cx);
        let split = OverlaySplitView::new("split")
            .when_some(side, OverlaySplitView::sidebar)
            .content(events)
            // Room for the longest month's name between its arrows.
            .sidebar_width(300. * text::scale().max(1.))
            .collapsed(phone)
            .show_sidebar(!phone && self.flap_out(room))
            .focus_ring(&self.ring);
        let raised = content_palette(&style);
        let card = self.card(&raised, window, cx);
        let shown = self.dialog.shown().map(|(open, phase)| (*open, phase));
        let dialog = shown.map(|(open, phase)| self.dialog(open, phase, &raised, window, cx));
        let menu = self.menu(window, cx);
        let surface: Stateful<Div> = div()
            .id("surface")
            .track_focus(&self.surface)
            .relative()
            .size_full()
            .bg(style.main)
            .text_color(style.text)
            .font_family(style.font.clone())
            .text_size(text::BODY.px())
            .font_weight(FontWeight::MEDIUM)
            .capture_key_down(cx.listener(Self::first_keys))
            .on_key_down(cx.listener(Self::keys))
            .child(split)
            .children(card)
            .children(dialog)
            .children(menu)
            .child(
                // Over the bar at the bottom, not on it. They keep clear of a floating one by
                // themselves.
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .bottom(px(match self.floats() {
                        true => 0.,
                        false => 56. * text::scale().max(1.),
                    }))
                    .child(
                        ToastOverlay::new(&self.toasts)
                            .palette(&raised)
                            .on_action(cx.listener(|diary, action: &ToastAction, _, cx| {
                                match action.action.as_ref() {
                                    "undo" => diary.undo(cx),
                                    "write-on" => diary.go_on(cx),
                                    _ => {}
                                }
                                cx.notify();
                            }))
                            .focus_ring(&self.ring),
                    ),
            )
            .child(
                self.ring
                    .overlay(window.focus_visible(), cx.animations_enabled()),
            );
        window::frame(window::surface(surface, floating, &style), floating, &style)
    }
}
