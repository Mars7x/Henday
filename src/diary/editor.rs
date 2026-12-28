//! Writing an event, a new one or one there already: a card beside where it
//! goes, or a phone's sheet. It has what every event needs. The rest waits
//! under it as buttons, each a line of its own once it's something.

use super::draft::{Draft, Repeats};
use super::page::{bar, noted};
use super::{Choice, Diary, Picking};
use crate::entries::{
    ANYWHERE, alert_words, city, day_name, month_day_words, often_words, repeat_words, unit_words,
};
use henday_core::{Custom, Unit};
use skaera::widgets::calendar::Date;
use skaera::widgets::icons::icon;
use skaera::widgets::motion::{OpeningRows, Phase};
use skaera::widgets::style::{radius, space, text};
use skaera::widgets::{
    Adjustment, Button, ButtonSize, Calendar, Dialog, Entry, Popover, ResponseAppearance,
    SpinButton, Style, TimeWheel,
};
use skaera::{
    AnyElement, Bounds, Context, Div, Focusable, FontWeight, SharedString, Stateful, Window, div,
    prelude::*, px,
};
use std::cell::Cell;
use std::rc::Rc;

/// How wide a day of the week is, to choose it by: seven fit on a phone.
const DAY: f32 = 30.;
/// How tall a line's controls are, for its icon to be level with them.
const LINE: f32 = 34.;
/// Lines of an event, each by a name for it to open and close by.
type Lines = Vec<(&'static str, Div)>;

/// Room round what scrolls for the keyboard's ring.
const RING: f32 = 4.;

/// "Tuesday, December 22", and the year unless it's `this` one.
pub(super) fn day(date: Date, this: i16) -> String {
    let words = if date.year() == this { "%A, %B %-d" } else { "%A, %B %-d, %Y" };
    date.strftime(words).to_string()
}

/// "Tue, Dec 22", and the year unless it's `this` one.
fn short_day(date: Date, this: i16) -> String {
    let words = if date.year() == this { "%a, %b %-d" } else { "%a, %b %-d, %Y" };
    date.strftime(words).to_string()
}

/// What a line's button opens.
#[derive(Clone, Copy)]
enum Opens {
    Menu(Choice),
    /// A month, on the day it starts from.
    Month(Picking, Date),
    /// The wheels for a time.
    Wheels(Picking),
}

/// A line of the card, after the icon that says what it's about.
fn line(symbol: Option<&'static str>, style: &Style) -> Div {
    let mark = symbol.map(|name| icon(name, 16.).into_any_element());
    led(mark, style)
}

/// One with anything at its start.
fn led(mark: Option<AnyElement>, style: &Style) -> Div {
    div().flex().gap(px(space::M)).child(
        div()
            .flex_none()
            .w(px(16.))
            .h(px(LINE * text::scale().max(1.)))
            .flex()
            .items_center()
            .justify_center()
            .text_color(style.muted)
            .children(mark),
    )
}

/// What's in a line, side by side.
fn beside() -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(space::S))
}

impl Diary {
    /// The window's own card for it, and its button to finish.
    pub(super) fn writing(
        &self,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(draft) = &self.draft else {
            return Vec::new();
        };
        let keep = Button::new("keep")
            .label(if draft.id.is_some() { "Save" } else { "Add" })
            .primary()
            .disabled(draft.when(cx).is_err());
        let keep = self.foot("keep", keep, style, cx, Diary::save);
        vec![
            self.title_line(draft, style).into_any_element(),
            // In a low window the lines scroll, between the title and the
            // button.
            div()
                .id("draft-lines")
                .min_h_0()
                .m(px(-RING))
                .p(px(RING))
                .overflow_y_scroll()
                .child(self.lines(draft, style, window, cx))
                .into_any_element(),
            div().flex_none().flex().child(keep).into_any_element(),
        ]
    }

    /// A phone's sheet for it.
    pub(super) fn writing_sheet(
        &self,
        phase: Phase,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(draft) = &self.draft else {
            return div().into_any_element();
        };
        let (label, action) = match draft.id {
            Some(_) => ("Edit event", "Save"),
            None => ("New event", "Add"),
        };
        Dialog::new("draft")
            // Its own title is under that.
            .label(label)
            .cancel("Cancel")
            .action("keep", action, ResponseAppearance::Suggested)
            .action_enabled(draft.when(cx).is_ok())
            .on_action(Self::act(cx, Diary::save))
            .content_width(400.)
            .when(!self.types_on_screen, |sheet| {
                sheet.initial_focus(&draft.title.focus_handle(cx))
            })
            .focus_ring(&self.ring)
            .phase(phase)
            .on_close(Self::act(cx, |diary, _, cx| {
                diary.close_dialog();
                diary.leave_draft(cx);
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(space::M))
                    .child(self.title_line(draft, style))
                    .child(self.lines(draft, style, window, cx)),
            )
            .into_any_element()
    }

    /// Its title, as large as the event's own card has it, beside its
    /// calendar's colour.
    fn title_line(&self, draft: &Draft, style: &Style) -> Div {
        let size = text::TITLE_3;
        let colour = self.sources[draft.calendar].colour;
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(space::M))
            .child(
                div()
                    .flex_none()
                    .w(px(16.))
                    .flex()
                    .justify_center()
                    .child(bar(colour, style).h(size.line_px())),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(size.px())
                    .line_height(size.line_px())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(draft.title.clone()),
            )
    }

    fn lines(
        &self,
        draft: &Draft,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let calendar = self.calendar_name(draft.calendar);
        let says = format!("Calendar: {calendar}");
        let menu = Opens::Menu(Choice::Calendar);
        let calendar = self.value("set-calendar", calendar, says, true, menu, style, cx);
        let mut lines = self.when_lines(draft, style, cx);
        lines.push(("calendar", line(Some("calendars"), style).child(beside().child(calendar))));
        if draft.has_place(cx) {
            let place = Entry::new("edit-place", draft.place.clone())
                .focus_ring(&self.ring)
                .build(style, cx);
            lines.push(("place", line(Some("location"), style).child(beside().child(place))));
        }
        lines.extend(self.repeat_lines(draft, style, window, cx));
        if draft.alert.is_some() {
            let words = alert_words(draft.alert);
            let says = format!("Alert: {words}");
            let menu = Opens::Menu(Choice::Alert);
            let alert = self.value("set-alert", words, says, true, menu, style, cx);
            lines.push(("alert", line(Some("alarm"), style).child(beside().child(alert))));
        }
        if draft.has_notes(cx) {
            let notes = Entry::new("edit-notes", draft.notes.clone())
                .focus_ring(&self.ring)
                .build(style, cx);
            lines.push(("notes", line(Some("notes"), style).child(beside().child(notes))));
        }
        if self.zone_differs(draft) {
            let words = draft.zone.as_deref().map_or(ANYWHERE.to_owned(), city);
            let says = format!("Time zone: {words}");
            let menu = Opens::Menu(Choice::Zone);
            let zone = self.value("set-zone", words, says, true, menu, style, cx);
            lines.push(("zone", line(Some("globe"), style).child(beside().child(zone))));
        }
        let offered = self.offered_lines(draft, style, cx);
        let refused = self.refused.clone().map(|why| self.wrong(why, style));
        // Another draft's are there from the start.
        let id = draft.id.map_or("lines-new".to_owned(), |id| format!("lines-{id}"));
        let rows = OpeningRows::new(SharedString::from(id)).gap(10.);
        let rows = lines.into_iter().fold(rows, |rows, (name, line)| rows.row(name, line));
        let rows = rows.row("offered", offered);
        div().child(match refused {
            Some(refused) => rows.row("refused", refused),
            None => rows,
        })
    }

    /// Whether its times are by another clock than the reader's.
    fn zone_differs(&self, draft: &Draft) -> bool {
        !draft.all_day && draft.zone != self.zone_here()
    }

    /// When it is: on one line, unless it ends on another day or its times
    /// take more room than that.
    fn when_lines(&self, draft: &Draft, style: &Style, cx: &mut Context<Self>) -> Lines {
        let to = || div().flex_none().text_color(style.muted).child("to");
        let first = {
            let says = format!("Starts: {}", day(draft.first, self.today().year()));
            let month = Opens::Month(Picking::First, draft.first);
            let words = short_day(draft.first, self.today().year());
            self.value("set-first", words, says, false, month, style, cx)
        };
        let ends = (draft.first != draft.last).then(|| {
            let says = format!("Ends: {}", day(draft.last, self.today().year()));
            let month = Opens::Month(Picking::Last, draft.last);
            let words = short_day(draft.last, self.today().year());
            self.value("set-end", words, says, false, month, style, cx)
        });
        let clock = || line(Some("clock"), style);
        let mut lines = if draft.all_day {
            let days = beside().child(first);
            vec![("when", clock().child(match ends {
                Some(last) => days.child(to()).child(last),
                None => days,
            }))]
        } else {
            let from = self.time_field("edit-from", draft, false, style, cx);
            let until = self.time_field("edit-to", draft, true, style, cx);
            let under = |mark| led(mark, style);
            match ends {
                Some(last) => vec![
                    ("when", clock().child(beside().child(first).child(from))),
                    ("ends", under(Some("to".into_any_element())).child(beside().child(last).child(until))),
                ],
                None if self.settings.twelve_hours || text::scale() > 1.1 => vec![
                    ("when", clock().child(beside().child(first))),
                    ("ends", under(None).child(beside().child(from).child(to()).child(until))),
                ],
                None => {
                    let times = beside().child(first).child(from).child(to()).child(until);
                    vec![("when", clock().child(times))]
                }
            }
        };
        if let Err(wrong) = draft.when(cx) {
            lines.push(("wrong", div().pl(px(16. + space::M)).child(self.wrong(wrong, style))));
        }
        lines
    }

    /// How it repeats, once it does.
    fn repeat_lines(
        &self,
        draft: &Draft,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Lines {
        let words = match &draft.repeats {
            Repeats::Never => return Vec::new(),
            Repeats::Plain(often) => often_words(*often).to_owned(),
            Repeats::Custom(_) => "Custom".to_owned(),
            Repeats::Own(repeat) => repeat_words(repeat, draft.first),
        };
        let says = format!("Repeat: {words}");
        let menu = Opens::Menu(Choice::Repeat);
        let often = self.value("set-repeat", words, says, true, menu, style, cx);
        let mut lines = vec![("repeat", line(Some("repeat"), style).child(beside().child(often)))];
        if let Repeats::Custom(custom) = &draft.repeats {
            lines.push(("every", line(None, style).child(self.every(custom, style, window, cx))));
            match custom.unit {
                Unit::Week => {
                    lines.push(("week-days", line(None, style).child(self.days_of_week(custom, style, cx))))
                }
                Unit::Month => {
                    let on = month_day_words(custom.on, draft.first);
                    let says = format!("On: {on}");
                    let menu = Opens::Menu(Choice::MonthDay);
                    let on = self.value("set-month-day", on, says, true, menu, style, cx);
                    lines.push(("month-day", line(None, style).child(beside().child(on))));
                }
                Unit::Day | Unit::Year => {}
            }
        }
        if let Some(until) = draft.until.filter(|_| draft.can_stop()) {
            let says = format!("Last day it repeats: {}", day(until, self.today().year()));
            let month = Opens::Month(Picking::Until, until);
            // Often in another year.
            let words = until.strftime("%b %-d, %Y").to_string();
            let until = self.value("set-until", words, says, false, month, style, cx);
            let on = Button::new("no-end")
                .flat()
                .size(ButtonSize::Icon)
                .icon("window-close")
                .label("Repeat without end")
                .on_click(Self::on(cx, |diary, _| {
                    if let Some(draft) = &mut diary.draft {
                        (draft.until, draft.came) = (None, None);
                    }
                }))
                .build(style)
                .size(px(LINE));
            let on = self.ring.control(on, "no-end".into(), radius::BUTTON, cx);
            let words = div().text_color(style.muted).child("Until");
            lines.push(("until", line(None, style).child(beside().child(words).child(until).child(on))));
        }
        lines
    }

    /// What it hasn't got, to be given it.
    fn offered_lines(&self, draft: &Draft, style: &Style, cx: &mut Context<Self>) -> Div {
        let mut offers = Vec::new();
        let all_day = draft.all_day;
        let toggle = Self::offer("set-all-day", "All day", all_day);
        let toggle = toggle.on_click(Self::on(cx, move |diary, _| {
            if let Some(draft) = &mut diary.draft {
                draft.all_day = !all_day;
            }
        }));
        offers.push(self.offered("set-all-day", toggle, all_day, style, cx));
        let opens = |diary: &Self, id, words, opens, cx: &mut Context<Self>| {
            let from = Rc::new(Cell::new(Bounds::default()));
            let button = Self::offer(id, words, false);
            let button = button.on_click(Self::opening(opens, from.clone(), cx));
            noted(diary.offered(id, button, false, style, cx), &from)
        };
        if draft.first == draft.last {
            let month = Opens::Month(Picking::Last, draft.last);
            offers.push(opens(self, "set-end", "End date", month, cx));
        }
        let types = |diary: &Self, id, words, notes: bool, cx: &mut Context<Self>| {
            let button = Self::offer(id, words, false);
            let button = button.on_click(cx.listener(move |diary, _, window, cx| {
                if let Some(draft) = &mut diary.draft {
                    draft.open_words(notes).focus_handle(cx).focus(window);
                }
                cx.notify();
            }));
            diary.offered(id, button, false, style, cx)
        };
        if !draft.has_place(cx) {
            offers.push(types(self, "add-place", "Location", false, cx));
        }
        if draft.repeats == Repeats::Never {
            let menu = Opens::Menu(Choice::Repeat);
            offers.push(opens(self, "set-repeat", "Repeat", menu, cx));
        } else if draft.can_stop() && draft.until.is_none() {
            let month = Opens::Month(Picking::Until, draft.some_until());
            offers.push(opens(self, "set-until", "Stop repeating", month, cx));
        }
        if draft.alert.is_none() {
            let menu = Opens::Menu(Choice::Alert);
            offers.push(opens(self, "set-alert", "Alert", menu, cx));
        }
        if !draft.has_notes(cx) {
            offers.push(types(self, "add-notes", "Notes", true, cx));
        }
        if !draft.all_day && !self.zone_differs(draft) {
            let menu = Opens::Menu(Choice::Zone);
            offers.push(opens(self, "set-zone", "Time zone", menu, cx));
        }
        div()
            .pt(px(space::S))
            .flex()
            .flex_wrap()
            .gap(px(space::S))
            .children(offers)
    }

    fn offer(id: &'static str, words: &'static str, on: bool) -> Button {
        let button = Button::new(id).size(ButtonSize::Small).pill().label(words);
        if on {
            button.chosen(true)
        } else {
            button.flat()
        }
    }

    /// An offer as it's drawn: an outline, so it isn't taken for something
    /// the event has.
    fn offered(
        &self,
        id: &'static str,
        button: Button,
        on: bool,
        style: &Style,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let button = button
            .build(style)
            .px(px(space::M))
            .h(px(DAY * text::scale().max(1.)))
            .text_size(text::SECONDARY.px())
            .when(!on, |button| {
                button
                    .border_1()
                    .border_color(style.edge)
                    .text_color(style.muted)
            });
        self.ring.control(button, id.into(), DAY / 2., cx)
    }

    /// Something the event has, in a button that opens what it's chosen
    /// from. An offer of it has the same `id`: the keyboard stays on it as
    /// one becomes the other.
    #[allow(clippy::too_many_arguments)]
    fn value(
        &self,
        id: &'static str,
        words: impl Into<SharedString>,
        says: String,
        chevron: bool,
        opens: Opens,
        style: &Style,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let from = Rc::new(Cell::new(Bounds::default()));
        let button = Button::new(id)
            .size(ButtonSize::Small)
            .label(words)
            .chevron(chevron)
            .on_click(Self::opening(opens, from.clone(), cx))
            .build(style)
            .px(px(space::M))
            .debug_selector(move || id.into())
            .aria_label(says);
        let button = self.ring.control(button, id.into(), radius::BUTTON, cx);
        noted(button, &from)
    }

    fn opening(
        opens: Opens,
        from: Rc<Cell<Bounds<skaera::Pixels>>>,
        cx: &Context<Self>,
    ) -> impl Fn(&skaera::ClickEvent, &mut Window, &mut skaera::App) + 'static {
        Self::on(cx, move |diary, _| match opens {
            Opens::Menu(choice) => diary.choosing.show(choice, from.get()),
            Opens::Month(which, date) => {
                diary.picked = date;
                diary.far.close();
                diary.picking.show(which, from.get());
            }
            Opens::Wheels(which) => {
                diary.wheels.rest();
                diary.picking.show(which, from.get());
            }
        })
    }

    fn time_field(
        &self,
        id: &'static str,
        draft: &Draft,
        end: bool,
        style: &Style,
        cx: &mut Context<Self>,
    ) -> Div {
        if self.types_on_screen {
            let (id, says, which) = match end {
                false => ("set-from", "Starts at", Picking::From),
                true => ("set-to", "Ends at", Picking::To),
            };
            let field = if end { &draft.to } else { &draft.from };
            let words = field.read(cx).text().to_owned();
            let says = format!("{says}: {words}");
            let opens = Opens::Wheels(which);
            return div().flex_none().child(self.value(id, words, says, false, opens, style, cx));
        }
        let field = if end { &draft.to } else { &draft.from };
        // "12:30 pm" is longer than "12:30".
        let width = if self.settings.twelve_hours { 91. } else { 70. };
        div().flex_none().w(px(width * text::scale())).child(
            Entry::new(id, field.clone())
                .focus_ring(&self.ring)
                .build(style, cx),
        )
    }

    /// How many of what a repeat's put together by hand goes by.
    fn every(
        &self,
        custom: &Custom,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let every = SpinButton::new("every", Adjustment::new(custom.every.into(), 1., 99.))
            .label("Every")
            .focus_ring(&self.ring)
            .on_change(Self::on(cx, |diary, &every: &f64| {
                if let Some(draft) = &mut diary.draft
                    && let Repeats::Custom(custom) = &mut draft.repeats
                {
                    custom.every = every as u32;
                    draft.came = None;
                }
            }))
            .build(style, window, cx);
        let words = unit_words(custom.unit, custom.every);
        let says = format!("Repeat by: {words}");
        let menu = Opens::Menu(Choice::Unit);
        beside()
            .child(div().text_color(style.muted).child("Every"))
            .child(every)
            .child(self.value("set-unit", words, says, true, menu, style, cx))
    }

    /// The days of the week it's on, each a round button.
    fn days_of_week(&self, custom: &Custom, style: &Style, cx: &Context<Self>) -> Div {
        let days = self.starts().cycle_forward().take(7).map(|day| {
            let (name, on) = (day_name(day), custom.days.contains(&day));
            let id = SharedString::from(format!("on-{name}"));
            let button = Button::new(id.clone())
                .size(ButtonSize::Small)
                .pill()
                .when(on, Button::primary)
                .chosen(on)
                .label(&name[..1])
                .on_click(Self::on(cx, move |diary, _| {
                    if let Some(draft) = &mut diary.draft {
                        draft.repeat_on(day, !on);
                    }
                }))
                .build(style)
                .px_0()
                .w(px(DAY))
                .h(px(DAY))
                .aria_label(name);
            self.ring.control(button, id.into(), DAY / 2., cx)
        });
        beside().gap(px(space::XS)).children(days)
    }

    /// The wheels a time is turned to on, in steps of five minutes.
    fn time_picker(&self, draft: &Draft, end: bool, style: &Style, cx: &mut Context<Self>) -> Popover {
        let clock = self.settings.clock();
        let wheels = TimeWheel::new("wheels", draft.time(end, cx).unwrap_or_default(), &self.wheels)
            .clock(clock)
            .every(5)
            .focus_ring(&self.ring)
            .on_change(cx.listener(move |diary, &time, _, cx| {
                if let Some(draft) = &mut diary.draft {
                    draft.set_time(end, time, cx);
                }
                cx.notify();
            }))
            .build(style, cx);
        Popover::new("picker-card")
            .label(if end { "End time" } else { "Start time" })
            .anchor(self.picking.from)
            .width(if self.settings.twelve_hours { 260. } else { 200. })
            .open(self.picking.open)
            .on_close(Self::act(cx, |diary, _, _| diary.picking.open = false))
            .child(wheels)
    }

    /// The month a day is picked from.
    pub(super) fn picker(
        &self,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Popover> {
        let which = self.picking.what?;
        let draft = self.draft.as_ref()?;
        if let Picking::From | Picking::To = which {
            return Some(self.time_picker(draft, which == Picking::To, style, cx));
        }
        let month = Calendar::new("picker", self.picked)
            .week_starts(self.starts())
            .today(self.today())
            .selected(match which {
                Picking::First => Some(draft.first),
                Picking::Last => Some(draft.last),
                Picking::Until => draft.until,
                Picking::From | Picking::To => None,
            })
            .wheels(&self.far)
            .focus(&self.picker_days)
            .focus_ring(&self.ring)
            .on_cursor(Self::on(cx, |diary, &date| diary.picked = date))
            .on_select(Self::on(cx, move |diary, &date| {
                if let Some(draft) = &mut diary.draft {
                    match which {
                        Picking::First => draft.start_on(date),
                        Picking::Last => draft.last = date,
                        Picking::Until => (draft.until, draft.came) = (Some(date), None),
                        Picking::From | Picking::To => {}
                    }
                }
                diary.picking.open = false;
            }))
            .build(style, window, cx);
        Some(
            Popover::new("picker-card")
                .label(match which {
                    Picking::First => "First day",
                    Picking::Last => "Last day",
                    Picking::Until => "Last day it repeats",
                    Picking::From | Picking::To => "Time",
                })
                .anchor(self.picking.from)
                .width(300.)
                .initial_focus(&self.picker_days)
                .open(self.picking.open)
                .on_close(Self::act(cx, |diary, _, _| diary.picking.open = false))
                .child(month),
        )
    }
}
