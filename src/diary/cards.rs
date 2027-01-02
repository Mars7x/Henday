//! What opens over the page: an event's card, a calendar's colours, the
//! dialogs, and the menus their choosers open.

use super::draft::{Draft, Repeats};
use super::editor::day;
use super::page::bar;
use super::{Card, Choice, Diary, Open, Zones};
use crate::entries::{
    ALERTS, ANYWHERE, Group, alert_words, kept_colour, month_day_words, often_words, repeat_words,
    unit_words, zones,
};
use henday_core::{MonthDay, Often, Scope, Unit};
use skaera::widgets::about::{CreditGroup, recent_changes, system_details};
use skaera::widgets::calendar::{Date, DateTime};
use skaera::widgets::CalendarClock;
use skaera::widgets::icons::icon;
use skaera::widgets::menu::Align;
use skaera::widgets::motion::Phase;
use skaera::widgets::style::{ACCENT_NAMES, radius, space, text};
use skaera::widgets::{
    AboutDialog, ActionRow, AlertDialog, Button, ButtonSize, CalendarColour, ColourRow, ComboRow,
    Dialog, Entry, EventTime, Menu, MenuItem, Popover, PopoverMenu, PreferencesGroup,
    ResponseAppearance, ShortcutsDialog, ShortcutsItem, ShortcutsSection, StatusIndicator, Style,
};
use skaera::{
    AnyElement, Context, Div, Focusable, FontWeight, SharedString, Stateful, Window, div,
    prelude::*, px,
};
use std::cell::Cell;
use std::rc::Rc;

/// Said of an event that isn't to be changed here.
fn locked_words(entry: &crate::entries::Entry) -> &'static str {
    match entry.guests.is_empty() {
        true => "It repeats in a way of its own. Change it in iCloud.",
        false => "Its guests would be told of a change. Change it in iCloud.",
    }
}

pub(super) struct EventHours(Option<(String, String)>);

impl EventHours {
    pub(super) fn new(time: EventTime, clock: CalendarClock) -> Self {
        Self(match time {
            EventTime::AllDay { .. } => None,
            EventTime::Timed { start, end } => Some((clock.words(start.time()), clock.words(end.time()))),
        })
    }

    pub(super) fn range(&self) -> String {
        match &self.0 {
            Some((start, end)) => format!("{start} to {end}"),
            None => "All day".into(),
        }
    }

    pub(super) fn lines(&self, narrow: bool) -> Vec<String> {
        match &self.0 {
            Some((start, end)) if narrow => vec![start.clone(), end.clone()],
            _ => vec![self.range()],
        }
    }
}

fn event_dates((first, last): (Date, Date), year: i16) -> String {
    if first == last {
        day(first, year)
    } else {
        format!("{} to {}", day(first, year), day(last, year))
    }
}

struct EventDetails {
    dates: String,
    hours: String,
    elsewhere: Option<String>,
    repeat: Option<String>,
    alert: SharedString,
    editable: bool,
}

impl Diary {
    /// What to call a calendar where one's chosen: with where it is, if
    /// another has the same name.
    pub(super) fn calendar_name(&self, at: usize) -> SharedString {
        let source = &self.sources[at];
        let named = self.sources.iter().filter(|one| one.name == source.name);
        match source.group == Group::ICloud && named.count() > 1 {
            true => format!("{}, in iCloud", source.name).into(),
            false => source.name.clone(),
        }
    }

    /// The card about an event, or adding one.
    pub(super) fn card(
        &self,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Popover> {
        let what = self.card.what?;
        let popover = Popover::new("card")
            .anchor(self.card.from)
            .align(Align::Center)
            // From the button for it, it hangs under that.
            .map(|card| match self.card.from == self.plus.get() {
                true => card.align(Align::End),
                false => card.beside(),
            })
            .open(self.card.open)
            .width(360.)
            .held(self.choosing.open)
            .on_close(Self::act(cx, move |diary, window, cx| {
                // What a day or time is picked from goes first.
                if diary.picking.is_some() {
                    return diary.close_picker(window);
                }
                diary.card.open = false;
                if what == Card::Draft {
                    diary.leave_draft(cx);
                }
            }));
        Some(match what {
            Card::Event(id) => popover.label("Event").children(self.details(id, style, cx)),
            Card::Draft => popover
                .map(|popover| match &self.draft {
                    Some(draft) => popover
                        .label(draft.labels().0)
                        .initial_focus(&draft.title.focus_handle(cx)),
                    None => popover,
                })
                .children(self.writing(style, window, cx)),
        })
    }

    /// A button filling its share of a card's foot.
    pub(super) fn foot(
        &self,
        button: Button,
        style: &Style,
        cx: &Context<Self>,
        act: impl Fn(&mut Diary, &mut Window, &mut Context<Diary>) + 'static,
    ) -> Stateful<Div> {
        let act = Self::act(cx, act);
        button
            .size(ButtonSize::Small)
            .on_click(move |_, window, cx| act(window, cx))
            .build_with_ring(style, &self.ring, cx)
            .flex_1()
    }

    fn event_details(&self, entry: &crate::entries::Entry) -> EventDetails {
        let clock = self.settings.clock();
        EventDetails {
            dates: event_dates(entry.days(), self.today().year()),
            hours: EventHours::new(entry.time, clock).range(),
            elsewhere: entry.elsewhere(clock),
            repeat: entry.repeat.as_ref().map(|repeat| repeat_words(repeat, entry.one.at.date())),
            alert: alert_words(entry.alert),
            editable: self.sources[entry.calendar].writable && !entry.locked,
        }
    }

    fn details(&self, id: usize, style: &Style, cx: &Context<Self>) -> Vec<AnyElement> {
        // Gone, as its card fades.
        let Some(entry) = self.entry(id) else {
            return Vec::new();
        };
        let source = &self.sources[entry.calendar];
        let small = |words: String| {
            div()
                .text_size(text::SECONDARY.px())
                .line_height(text::SECONDARY.line_px())
                .font_weight(FontWeight::NORMAL)
                .text_color(style.muted)
                .child(words)
        };
        let line = |name: &'static str, words: Div| {
            div()
                .flex()
                .items_start()
                .gap(px(space::M))
                .child(
                    div()
                        .h(text::BODY.line_px())
                        .flex()
                        .items_center()
                        .text_color(style.muted)
                        .child(icon(name, 16.)),
                )
                .child(words.flex_1().min_w_0())
                .into_any_element()
        };
        let facts = self.event_details(entry);
        let head = div()
            .flex()
            .gap(px(space::M))
            .child(
                // As wide as the icons under it.
                div()
                    .w(px(16.))
                    .flex()
                    .justify_center()
                    .child(bar(source.colour, style)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(text::TITLE_4.px())
                            .line_height(text::TITLE_4.line_px())
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(entry.title.clone()),
                    )
                    .child(small(match source.group {
                        Group::Mine => format!("{} calendar", source.name),
                        Group::ICloud => format!("{}, in iCloud", source.name),
                        Group::Subscribed => format!("{}, a subscribed calendar", source.name),
                    })),
            );
        let mut card = vec![head.into_any_element()];
        let times = div().child(facts.dates).child(small(facts.hours));
        card.push(line(
            "clock",
            times.children(facts.elsewhere.map(small)),
        ));
        if let Some(words) = facts.repeat {
            card.push(line("repeat", div().child(words)));
        }
        if !entry.place.is_empty() {
            card.push(line("location", div().child(entry.place.clone())));
        }
        if entry.alert.is_some() {
            card.push(line("alarm", div().child(facts.alert)));
        }
        if !entry.notes.is_empty() {
            card.push(line("notes", small(entry.notes.to_string())));
        }
        if let Some(guests) = self.guests(entry, style) {
            card.push(guests.into_any_element());
        }
        if let Some(answers) = self.answers(id, true, style, cx) {
            card.push(answers.into_any_element());
        } else if source.writable && entry.locked {
            card.push(small(locked_words(entry).into()).into_any_element());
        }
        if facts.editable {
            let edit = Button::new("edit").label("Edit").icon("document-edit");
            let delete = Button::new("delete")
                .label("Delete")
                .icon("user-trash")
                .destructive();
            card.push(
                div()
                    .flex()
                    .gap(px(space::S))
                    .child(
                        self.foot(edit, style, cx, move |diary, window, cx| {
                            diary.edit(id, window, cx);
                        }),
                    )
                    .child(self.foot(delete, style, cx, move |diary, _, cx| {
                        diary.ask_or_delete(id, cx);
                    }))
                    .into_any_element(),
            );
        }
        card
    }

    /// An event in full, as a phone has it: what the card says, with room.
    fn event_sheet(
        &self,
        id: usize,
        phase: Phase,
        style: &Style,
        close: impl Fn(&mut Window, &mut skaera::App) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(entry) = self.entry(id) else {
            return div().into_any_element();
        };
        let source = &self.sources[entry.calendar];
        let facts = self.event_details(entry);
        let head = div()
            .flex()
            .gap(px(space::M))
            .child(bar(source.colour, style))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(text::TITLE_3.px())
                            .line_height(text::TITLE_3.line_px())
                            .font_weight(FontWeight::BOLD)
                            .child(entry.title.clone()),
                    )
                    .child(div().pt(px(space::XS)).child(facts.dates))
                    .child(div().text_color(style.muted).child(facts.hours))
                    .children(
                        facts.elsewhere
                            .map(|when| div().text_color(style.muted).child(when)),
                    ),
            );
        let options = PreferencesGroup::new()
            .row(
                ActionRow::new("Calendar")
                    .value(source.name.clone())
                    .build(style),
            )
            .when_some(facts.repeat, |options, words| {
                options.row(ActionRow::new("Repeat").value(words).build(style))
            })
            .row(
                ActionRow::new("Alert")
                    .value(facts.alert)
                    .build(style),
            );
        let words = |heading: &'static str, words: SharedString| {
            PreferencesGroup::new()
                .heading(heading)
                .row(div().py(px(space::M)).child(words))
                .build(style)
        };
        let delete = Button::new("delete")
            .label("Delete event")
            .icon("user-trash")
            .destructive();
        let content = div()
            .flex()
            .flex_col()
            .gap(px(space::XL))
            .child(head)
            .children(self.slice(entry, style))
            .when(!entry.place.is_empty(), |sheet| {
                sheet.child(words("Location", entry.place.clone()))
            })
            .child(options.build(style))
            .when_some(self.guests(entry, style), |sheet, guests| {
                sheet.child(guests)
            })
            .map(|sheet| match self.answers(id, true, style, cx) {
                Some(answers) => sheet.child(answers),
                None if source.writable && entry.locked => {
                    let words = locked_words(entry);
                    sheet.child(div().text_color(style.muted).child(words))
                }
                None => sheet,
            })
            .when(!entry.notes.is_empty(), |sheet| {
                sheet.child(words("Notes", entry.notes.clone()))
            })
            .when(facts.editable, |sheet| {
                sheet.child(div().flex().child(self.foot(
                    delete,
                    style,
                    cx,
                    move |diary, _, cx| diary.ask_or_delete(id, cx),
                )))
            });
        Dialog::new("event-sheet")
            .title("Event")
            .when(facts.editable, |sheet| {
                sheet
                    .action("edit", "Edit", ResponseAppearance::Default)
                    .on_action(Self::act(cx, move |diary, window, cx| {
                        diary.edit(id, window, cx)
                    }))
            })
            .focus_ring(&self.ring)
            .phase(phase)
            .on_close(close)
            .child(content)
            .into_any_element()
    }

    /// The part of its day an event has, an hour either side of it: not for
    /// one so long there'd be nothing round it to see.
    fn slice(&self, entry: &crate::entries::Entry, style: &Style) -> Option<Div> {
        let hour_height = 32. * text::scale().max(1.);
        let EventTime::Timed { start, end } = entry.time else {
            return None;
        };
        let past = |time: DateTime| f32::from(time.hour()) + f32::from(time.minute()) / 60.;
        let (from, to) = (past(start), past(end));
        if start.date() != end.date() || to - from > 4. {
            return None;
        }
        let minimum = skaera::widgets::WeekView::MIN_EVENT_MINUTES as f32 / 60.;
        let to = to.max(from + minimum);
        let source = &self.sources[entry.calendar];
        let first = from.ceil() as i32 - 1;
        let last = to.floor() as i32 + 1;
        let above = f32::from(text::CAPTION.line_px()) / 2.;
        let hours = (first.max(0)..=last.min(24)).map(|hour| {
            div()
                .absolute()
                .top(px((hour - first) as f32 * hour_height))
                .left_0()
                .right_0()
                .flex()
                .items_center()
                .gap(px(space::S))
                .child(
                    div()
                        .w(px(52. * text::scale()))
                        .text_right()
                        .text_size(text::CAPTION.px())
                        .line_height(text::CAPTION.line_px())
                        .text_color(style.muted)
                        .child(self.settings.clock().hour((hour % 24) as i8)),
                )
                .child(div().flex_1().h(px(1.)).bg(style.divider))
        });
        let block = div()
            .absolute()
            .top(px((from - first as f32) * hour_height + above + 1.))
            .h(px((to - from) * hour_height - 1.))
            .left(px(52. * text::scale() + space::M))
            .right_0()
            .px(px(space::S))
            .rounded(px(radius::CONTROL))
            .overflow_hidden()
            .bg(source.colour.colour(style).opacity(0.35))
            .flex()
            .items_center()
            .text_size(text::CAPTION.px())
            .line_height(text::CAPTION.line_px())
            .child(div().text_fade().child(entry.title.clone()));
        Some(
            div()
                .p(px(space::M))
                .rounded(px(radius::ROW))
                .bg(style.sidebar)
                .child(
                    div()
                        .relative()
                        .h(px((last - first) as f32 * hour_height + above * 2.))
                        .children(hours)
                        .child(block),
                ),
        )
    }

    /// What's wrong with what's typed.
    pub(super) fn wrong(&self, words: impl Into<SharedString>, style: &Style) -> Stateful<Div> {
        skaera::widgets::inline_error("wrong", words, style)
    }

    /// The colours, called `title`, and what choosing one does.
    pub(super) fn colours(
        &self,
        title: SharedString,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
        in_popover: bool,
        choose: impl Fn(&mut Diary, CalendarColour) + 'static,
    ) -> AnyElement {
        let palette = style.clone();
        let row = ACCENT_NAMES.iter().enumerate().fold(
            ColourRow::new("colour", title, self.colour),
            |row, (accent, name)| row.swatch(*name, CalendarColour::Accent(accent).colour(style)),
        );
        row.stacked(true)
            .in_popover(in_popover)
            .custom_open(self.mixing)
            .focus_ring(&self.ring)
            .on_custom(Self::on(cx, |diary, &open| diary.mixing = open))
            .on_change(Self::on(cx, move |diary, &colour| {
                diary.colour = colour;
                choose(diary, CalendarColour::of(colour, &palette));
            }))
            .build(style, window, cx)
            .into_any_element()
    }

    pub(super) fn colour_card(
        &self,
        at: usize,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let own = self.can_name(at);
        let title = match own {
            true => "Colour".into(),
            false => self.sources[at].name.clone(),
        };
        let row = self.colours(title, style, window, cx, true, move |diary, colour| {
            let colour = kept_colour(colour);
            if diary.book.calendars[at].colour != colour {
                diary.book.calendars[at].colour = colour;
                diary.calendars_changed();
            }
        });
        let export = Button::new("export-calendar").label("Export");
        let export = self.foot(
            export,
            style,
            cx,
            move |diary, window, cx| {
                diary.close_colours();
                diary.export(at, window, cx);
            },
        );
        if !own {
            return div()
                .flex()
                .flex_col()
                .gap(px(space::L))
                .child(row)
                .child(div().flex().child(export))
                .into_any_element();
        }
        let name = Entry::new("rename", self.naming.clone())
            .focus_ring(&self.ring)
            .build(style, cx);
        let delete = Button::new("delete-calendar")
            .label("Delete calendar")
            .destructive();
        let delete = self.foot(delete, style, cx, move |diary, _, _| {
            diary.ask_to_delete(at);
        });
        div()
            .flex()
            .flex_col()
            .gap(px(space::L))
            .child(name)
            .child(row)
            .child(div().flex().gap(px(space::S)).child(export).child(delete))
            .into_any_element()
    }

    pub(super) fn dialog(
        &self,
        open: Open,
        phase: Phase,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let close = Self::act(cx, |diary, _, _| diary.close_dialog());
        match open {
            Open::Draft => self.writing_sheet(phase, style, window, cx),
            Open::Scope => AlertDialog::new("scope", "Change just this event?")
                .body("It’s one of a series. The ones before it stay as they are.")
                .response("this", "This event", ResponseAppearance::Default)
                .response("later", "This and later", ResponseAppearance::Default)
                .response("cancel", "Cancel", ResponseAppearance::Default)
                .default_response("this")
                .close_response("cancel")
                .focus_ring(&self.ring)
                .phase(phase)
                .on_response({
                    let diary = cx.entity().downgrade();
                    move |response, _, cx| {
                        let _ = diary.update(cx, |diary, cx| {
                            match response.as_ref() {
                                "this" => diary.save_as(Scope::This, cx),
                                "later" => diary.save_as(Scope::Later, cx),
                                _ => diary.write_on(),
                            }
                            cx.notify();
                        });
                    }
                })
                // Back to it, with all that was typed.
                .on_close(Self::act(cx, |diary, _, _| diary.write_on()))
                .into_any_element(),
            Open::Delete(id) => {
                let entry = self.entry(id);
                let title = entry.map(|entry| entry.title.clone()).unwrap_or_default();
                let diary = cx.entity().downgrade();
                AlertDialog::new("delete-event", format!("Delete “{title}”?"))
                    .body("It’s one of a series.")
                    .response("this", "This event", ResponseAppearance::Destructive)
                    .response("later", "This and later", ResponseAppearance::Destructive)
                    .response("cancel", "Cancel", ResponseAppearance::Default)
                    .close_response("cancel")
                    .focus_ring(&self.ring)
                    .phase(phase)
                    .on_response(move |response, _, cx| {
                        let _ = diary.update(cx, |diary, cx| {
                            match response.as_ref() {
                                "this" => diary.delete(id, Scope::This, cx),
                                "later" => diary.delete(id, Scope::Later, cx),
                                _ => {}
                            }
                            diary.close_dialog();
                            cx.notify();
                        });
                    })
                    .on_close(close)
                    .into_any_element()
            }
            Open::Event(id) => self.event_sheet(id, phase, style, close, cx),
            Open::Invitations => self.invitations_dialog(phase, style, close, cx),
            Open::Import => self.import_dialog(phase, style, close, cx),
            Open::Calendars => Dialog::new("calendars-sheet")
                .title("Calendars")
                .focus_ring(&self.ring)
                .phase(phase)
                .on_close(close)
                .child(self.calendars(style, window, cx))
                .child({
                    let (words, colour) = self.status(style);
                    div().pt(px(space::XL)).px(px(space::M)).child(
                        StatusIndicator::new("sheet-status", words)
                            .colour(colour)
                            .muted(true)
                            .when(self.in_trouble(), StatusIndicator::announced)
                            .build(style),
                    )
                })
                .into_any_element(),
            Open::NewCalendar
            | Open::DeleteCalendar
            | Open::Settings
            | Open::SignIn
            | Open::Disconnect => self.calendar_dialog(open, phase, style, close, window, cx),
            Open::About => AboutDialog::new("about")
                .icon("io.github.Mars7x.Henday.svg")
                .name("Henday")
                .version(env!("CARGO_PKG_VERSION"))
                .tagline("A calendar")
                .developer("Mars7x (Andrew Slaiman)")
                .release_notes(recent_changes(include_str!("../../CHANGELOG.md"), 8, 1))
                .report_problems_at("https://github.com/Mars7x/Henday/issues")
                .system_details(system_details(
                    concat!("Henday ", env!("CARGO_PKG_VERSION")),
                    window,
                    cx,
                ))
                .credits([
                    CreditGroup::new(
                        "Interface and graphics",
                        ["Skaera, started from Zed’s GPUI"],
                    ),
                    CreditGroup::new("Dates and time zones", ["Jiff"]),
                    CreditGroup::new("Passwords in the keyring", ["oo7"]),
                ])
                .legal(
                    "Henday is free software under the MIT or Apache 2.0 licence, at your choice.",
                )
                .sheet(skaera::widgets::dialog::is_sheet(window))
                .focus_ring(&self.ring)
                .phase(phase)
                .on_close(close)
                .into_any_element(),
            Open::Shortcuts => {
                let going = ShortcutsSection::new("Getting about")
                    .item(ShortcutsItem::new("Month", "ctrl-1"))
                    .item(ShortcutsItem::new("Week", "ctrl-2"))
                    .item(ShortcutsItem::new("Agenda", "ctrl-3"))
                    .item(ShortcutsItem::new("Today", "ctrl-t"))
                    .item(ShortcutsItem::new("Month or week before", "pageup"))
                    .item(ShortcutsItem::new("Month or week after", "pagedown"))
                    .item(ShortcutsItem::new("Back to Month from a day", "alt-left"))
                    .item(ShortcutsItem::new("On to that day again", "alt-right"))
                    .item(ShortcutsItem::new("Search", "ctrl-f"))
                    .item(ShortcutsItem::new("Sidebar", "ctrl-b"))
                    .item(ShortcutsItem::new("Next part of the window", "tab"))
                    .item(ShortcutsItem::new("Part before", "shift-tab"))
                    .item(ShortcutsItem::new("Close or go back", "escape"))
                    .item(ShortcutsItem::new("Settings", "ctrl-,"))
                    .item(ShortcutsItem::new("Keyboard shortcuts", "ctrl-?"))
                    .item(ShortcutsItem::new("Close window", "ctrl-w"))
                    .item(ShortcutsItem::new("Quit", "ctrl-q"));
                let month = ShortcutsSection::new("In Month")
                    .item(ShortcutsItem::new("Day before or after", "left").or("right"))
                    .item(ShortcutsItem::new("Week before or after", "up").or("down"))
                    .item(ShortcutsItem::new("Start or end of the week", "home").or("end"))
                    .item(ShortcutsItem::new("Year before", "shift-pageup"))
                    .item(ShortcutsItem::new("Year after", "shift-pagedown"))
                    .item(ShortcutsItem::new(
                        "Into a day’s events, or its week",
                        "enter",
                    ))
                    .item(ShortcutsItem::new("Back to the day", "escape"));
                let week = ShortcutsSection::new("In Week")
                    .item(ShortcutsItem::new("Day before or after", "left").or("right"))
                    .item(ShortcutsItem::new("Through a day’s events", "up").or("down"))
                    .item(ShortcutsItem::new("First or last event of the day", "home").or("end"))
                    .item(ShortcutsItem::new("Add an event on a day", "enter"))
                    .item(ShortcutsItem::new("Back to the day", "escape"));
                let events = ShortcutsSection::new("Events")
                    .item(ShortcutsItem::new("Add event", "ctrl-n"))
                    .item(ShortcutsItem::new("Open an event", "enter").or("space"))
                    .item(ShortcutsItem::new("Save from its notes", "ctrl-enter"))
                    .item(ShortcutsItem::new(
                        "Undo, or go on with an event you left",
                        "ctrl-z",
                    ));
                ShortcutsDialog::new("shortcuts")
                    .sections([going, events, month, week])
                    .focus_ring(&self.ring)
                    .phase(phase)
                    .on_close(close)
                    .into_any_element()
            }
        }
    }

    pub(super) fn combo(
        &self,
        choice: Choice,
        title: &'static str,
        value: impl Into<SharedString>,
        style: &Style,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let prefix = if matches!(choice, Choice::Setting(_)) { "set" } else { "choose" };
        ComboRow::new(format!("{prefix}-{title}"), title, value)
            .open(self.choosing.open && self.choosing.what == Some(choice))
            .on_open(Self::on(cx, move |diary, &from| {
                diary.choosing.show(choice, from);
            }))
            .build(style)
    }

    /// The menu a chooser opened.
    pub(super) fn menu(&self, window: &Window, cx: &Context<Self>) -> Option<PopoverMenu> {
        let choice = self.choosing.what?;
        if let Choice::Setting(setting) = choice {
            return Some(self.choices(self.setting_menu(setting, cx), window, cx));
        }
        if let (Choice::Into, Some(file)) = (choice, &self.importing) {
            let own = self.sources.iter().enumerate();
            let own = own.filter(|(_, source)| source.takes_events());
            let own = own.map(|(at, _)| {
                let name = self.calendar_name(at);
                MenuItem::radio(format!("choice-{at}"), name, file.into == at).on_activate(
                    Self::act(cx, move |diary, _, _| {
                        if let Some(file) = &mut diary.importing {
                            file.into = at;
                        }
                    }),
                )
            });
            return Some(self.choices(("Calendar", own.collect()), window, cx));
        }
        let draft = self.draft.as_ref()?;
        // A choice, and what choosing it does to the draft. Two can have the
        // same name, as calendars can.
        let made = Cell::new(0);
        let item = |name: SharedString, on: bool, choose: Rc<dyn Fn(&mut Draft)>| {
            let at = made.replace(made.get() + 1);
            MenuItem::radio(format!("choice-{at}"), name, on).on_activate(Self::act(
                cx,
                move |diary, _, _| {
                    diary.refused = None;
                    if let Some(draft) = &mut diary.draft {
                        choose(draft);
                    }
                },
            ))
        };
        let menu: (&str, Vec<MenuItem>) = match choice {
            Choice::Setting(_) | Choice::Into => return None,
            Choice::Unit | Choice::MonthDay => {
                let Repeats::Custom(custom) = &draft.repeats else {
                    return None;
                };
                if choice == Choice::Unit {
                    let units = Unit::ALL.into_iter().map(|unit| {
                        let words = unit_words(unit, custom.every).into();
                        let choose = Rc::new(move |draft: &mut Draft| {
                            if let Repeats::Custom(custom) = &mut draft.repeats {
                                custom.unit = unit;
                                draft.came = None;
                            }
                        });
                        item(words, custom.unit == unit, choose)
                    });
                    ("Repeat by", units.collect())
                } else {
                    let days = MonthDay::of(draft.first).into_iter().map(|on| {
                        let choose = Rc::new(move |draft: &mut Draft| {
                            if let Repeats::Custom(custom) = &mut draft.repeats {
                                custom.on = on;
                                draft.came = None;
                            }
                        });
                        let words = month_day_words(on, draft.first).into();
                        item(words, custom.on == on, choose)
                    });
                    ("On", days.collect())
                }
            }
            Choice::Calendar => {
                let own = self
                    .sources
                    .iter()
                    .enumerate()
                    .filter(|(_, source)| source.takes_events());
                let own = own.map(|(at, _)| {
                    let choose = Rc::new(move |draft: &mut Draft| draft.calendar = at);
                    item(self.calendar_name(at), draft.calendar == at, choose)
                });
                ("Calendar", own.collect())
            }
            Choice::Alert => {
                let mut alerts = ALERTS.to_vec();
                if !alerts.contains(&draft.alert) {
                    alerts.push(draft.alert);
                }
                let alerts = alerts.into_iter().map(|alert| {
                    let choose = Rc::new(move |draft: &mut Draft| draft.alert = alert);
                    item(alert_words(alert), draft.alert == alert, choose)
                });
                ("Alert", alerts.collect())
            }
            Choice::Repeat => {
                let mut choices = vec![Repeats::Never];
                choices.extend(Often::ALL.map(Repeats::Plain));
                // The rule it came with stays a choice once it's left.
                let came = draft.id.and_then(|id| self.entry(id)?.repeat.clone());
                choices.extend(
                    came.filter(|repeat| {
                        repeat.plain().is_none() && repeat.as_custom(draft.first).is_none()
                    })
                    .map(Repeats::Own),
                );
                choices.push(Repeats::Custom(draft.custom(self.starts())));
                let choices = choices.into_iter().map(|repeats| {
                    let name = match &repeats {
                        Repeats::Never => "Never".into(),
                        Repeats::Plain(often) => often_words(*often).into(),
                        Repeats::Custom(_) => "Custom".into(),
                        Repeats::Own(repeat) => repeat_words(repeat, draft.first).into(),
                    };
                    let on = match (&draft.repeats, &repeats) {
                        (Repeats::Custom(_), Repeats::Custom(_)) => true,
                        (now, one) => now == one,
                    };
                    let choose = Rc::new(move |draft: &mut Draft| {
                        if draft.repeats != repeats {
                            draft.repeats = repeats.clone();
                            draft.came = None;
                        }
                    });
                    item(name, on, choose)
                });
                ("Repeat", choices.collect())
            }
            Choice::Zone => {
                let came = draft.id.and_then(|id| self.entry(id));
                let came = came.and_then(|entry| match &entry.one.details.when {
                    henday_core::When::Timed { zone, .. } => Some(zone.clone()),
                    _ => None,
                });
                let others = [self.zone_here(), draft.zone.clone(), came.clone().flatten()];
                let zones = self.zones(others, draft.first.at(12, 0, 0, 0));
                let zones = zones
                    .iter()
                    .cloned()
                    .map(|(name, words)| (Some(name), words));
                let anywhere = draft.zone.is_none() || came == Some(None);
                let anywhere = anywhere.then(|| (None, ANYWHERE.into()));
                let zones = anywhere.into_iter().chain(zones).map(|(zone, words)| {
                    let on = draft.zone == zone;
                    let choose = Rc::new(move |draft: &mut Draft| draft.zone = zone.clone());
                    item(words, on, choose)
                });
                ("Time zone", zones.collect())
            }
        };
        Some(self.choices(menu, window, cx))
    }

    fn zones(&self, others: [Option<String>; 3], at: DateTime) -> Zones {
        let key = (others, at);
        let mut made = self.zones.borrow_mut();
        match &*made {
            Some((before, zones)) if *before == key => zones.clone(),
            _ => {
                let zones: Zones = zones(&key.0, key.1).into();
                *made = Some((key, zones.clone()));
                zones
            }
        }
    }

    fn choices(
        &self,
        (label, items): (&'static str, Vec<MenuItem>),
        window: &Window,
        cx: &Context<Self>,
    ) -> PopoverMenu {
        PopoverMenu::new("choices", Menu::new().items(items))
            .label(label)
            .anchor(self.choosing.from)
            .open(self.choosing.open)
            .keyboard(window.focus_visible())
            .on_close(Self::act(cx, |diary, _, _| diary.choosing.open = false))
    }
}

#[cfg(test)]
mod detail_tests {
    use super::*;

    #[test]
    fn multi_day_and_all_day_details_share_the_agenda_clock() {
        let first = Date::constant(2027, 1, 1);
        let last = Date::constant(2027, 1, 2);
        assert_eq!(event_dates((first, first), 2027), day(first, 2027));
        assert_eq!(event_dates((first, last), 2027), "Friday, January 1 to Saturday, January 2");
        let clock = CalendarClock::TwentyFour;
        let all = EventHours::new(EventTime::AllDay { first, last }, clock);
        assert_eq!(all.lines(true), ["All day"]);
        let timed = EventHours::new(EventTime::Timed {
            start: first.at(23, 30, 0, 0),
            end: last.at(1, 0, 0, 0),
        }, clock);
        assert_eq!(timed.range(), "23:30 to 01:00");
        assert_eq!(timed.lines(true), ["23:30", "01:00"]);
    }
}
