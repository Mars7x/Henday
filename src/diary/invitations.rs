//! Being asked to events: who else is, saying whether you're coming, and what's
//! still to be answered.

use super::page::bar;
use super::{Diary, Done, Open};
use crate::entries::{Entry, repeat_words};
use henday_core::{Answer, Guest};
use skaera::widgets::motion::Phase;
use skaera::widgets::style::{radius, space, text};
use skaera::widgets::{
    ActionRow, Badge, Button, ButtonSize, CalendarColour, Dialog, EventTime, PreferencesGroup,
    Style,
};
use skaera::{
    AnyElement, App, Context, Div, FontWeight, Hsla, SharedString, Window, div, prelude::*, px,
};
use std::collections::HashMap;

/// How many guests are named before the rest are only counted.
const NAMED: usize = 8;
/// The accent that says "maybe": orange.
const MAYBE: CalendarColour = CalendarColour::Accent(5);

/// What there is to answer: as it's asked, and once it's said.
const ANSWERS: [(Answer, &str, &str); 3] = [
    (Answer::Going, "Accept", "Going"),
    (Answer::Maybe, "Maybe", "Maybe"),
    (Answer::NotGoing, "Decline", "Not going"),
];

fn answer_words(answer: Answer) -> &'static str {
    let said = ANSWERS.iter().find(|(one, ..)| *one == answer);
    said.map_or("No answer yet", |(_, _, said)| said)
}

fn answer_colour(answer: Answer, style: &Style) -> Hsla {
    match answer {
        Answer::None => style.muted,
        Answer::Going => style.success,
        Answer::Maybe => MAYBE.colour(style),
        Answer::NotGoing => style.error,
    }
}

impl Diary {
    /// The next time of each event that waits for an answer, soonest first.
    pub(super) fn waiting_now(&self) -> Vec<usize> {
        let waits = self.entries.iter().filter(|entry| {
            let source = &self.sources[entry.calendar];
            entry.answer == Some(Answer::None)
                && source.writable
                && !source.hidden
                && entry.ends() >= self.now
        });
        let mut next: HashMap<_, &Entry> = HashMap::new();
        for entry in waits {
            let first = next.entry(&entry.one.event).or_insert(entry);
            if entry.ends() < first.ends() {
                *first = entry;
            }
        }
        let mut next: Vec<_> = next.into_values().collect();
        next.sort_by_key(|entry| (entry.ends(), entry.id));
        next.into_iter().map(|entry| entry.id).collect()
    }

    /// Says whether the reader's going. That they aren't can be undone before
    /// anybody's told: it takes the event out of sight.
    pub(super) fn answer(&mut self, id: usize, answer: Answer, cx: &mut Context<Self>) {
        let entry = self.entry(id);
        let Some(entry) = entry.filter(|entry| entry.answer != Some(answer)) else {
            return;
        };
        let title = entry.title.clone();
        let Some(before) = self.book.event(&entry.one.event).cloned() else {
            return;
        };
        match self.book.answer(&before.id, answer) {
            Ok(changes) => {
                if answer == Answer::NotGoing {
                    let after = self.book.event(&before.id).cloned();
                    self.can_undo(
                        format!("“{title}” declined"),
                        Done::Changed(Box::new((before, after))),
                        cx,
                    );
                    self.card.open = false;
                }
                self.changed(changes);
                self.list();
            }
            Err(error) => log::warn!("Couldn’t answer: {error}"),
        }
    }

    /// Has the keyboard on the next to answer, as the button it was on is
    /// gone with its invitation; after the last, the list's closed.
    fn focus_next_invitation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.waiting.first() {
            Some(id) => {
                let accept = SharedString::from(format!("answer-{id}-Accept"));
                self.ring.handle(accept.into(), cx).focus(window);
            }
            None => self.close_dialog(window),
        }
    }

    /// The three answers, side by side: `id` tells them from another event's.
    pub(super) fn answers(
        &self,
        id: usize,
        suggest: bool,
        style: &Style,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let entry = self.entry(id)?;
        let mine = entry.answer?;
        if !self.sources[entry.calendar].writable {
            return None;
        }
        let buttons = ANSWERS.map(|(answer, ask, said)| {
            let on = mine == answer;
            let name = SharedString::from(format!("answer-{id}-{ask}"));
            let button = Button::new(name.clone())
                .size(ButtonSize::Small)
                .label(if on { said } else { ask })
                .chosen(on)
                .on_click(cx.listener(move |diary, _, window, cx| {
                    diary.answer(id, answer, cx);
                    if diary.open == Some(Open::Invitations) {
                        diary.focus_next_invitation(window, cx);
                    }
                    cx.notify();
                }));
            let button = match (on, answer) {
                (true, _) => button.icon("object-select"),
                (false, Answer::Going) if suggest && mine == Answer::None => button.primary(),
                _ => button,
            };
            // Room for the longest of them, with its tick.
            let button = button.build(style).flex_1().px(px(space::S));
            self.ring.control(button, name.into(), radius::BUTTON, cx)
        });
        Some(div().flex().gap(px(space::S)).children(buttons))
    }

    /// Everybody asked to an event, and what they've said.
    pub(super) fn guests(&self, entry: &Entry, style: &Style) -> Option<Div> {
        if entry.guests.is_empty() {
            return None;
        }
        let row = |guest: &Guest| {
            let name = match guest.me {
                true => "You".into(),
                false => guest.name.clone(),
            };
            div()
                .flex()
                .items_center()
                .gap(px(space::M))
                .child(div().flex_1().min_w_0().text_fade().child(name))
                .child(
                    div()
                        .flex_none()
                        .text_size(text::SECONDARY.px())
                        .text_color(answer_colour(guest.answer, style))
                        .child(answer_words(guest.answer)),
                )
        };
        // The reader's always among those that are named.
        let mut guests: Vec<_> = entry.guests.iter().collect();
        guests.sort_by_key(|guest| (!guest.organiser, !guest.me));
        let more = guests.len().saturating_sub(NAMED);
        let rows = guests.into_iter().take(NAMED).map(row);
        let small = |words: String| {
            div()
                .text_size(text::SECONDARY.px())
                .line_height(text::SECONDARY.line_px())
                .text_color(style.muted)
                .child(words)
        };
        let asked = entry
            .asked_by()
            .map(|by| small(format!("{by} invited you")));
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(space::XS))
                .children(asked)
                .children(rows)
                .children((more > 0).then(|| small(format!("and {more} more")))),
        )
    }

    /// In the sidebar, for as long as any wait.
    pub(super) fn invitations_row(&self, style: &Style, cx: &Context<Self>) -> Option<Div> {
        let count = self.waiting.len();
        if count == 0 {
            return None;
        }
        let row = ActionRow::new("Invitations")
            .id("invitations")
            .inset(true)
            .suffix(
                // Something to do, not only a count.
                Badge::new(count)
                    .build(style)
                    .bg(style.accent)
                    .text_color(style.on_accent),
            )
            .on_click(Self::on(cx, |diary, _| {
                diary.close_colours();
                diary.show_dialog(Open::Invitations);
            }))
            .build(style)
            .aria_label(match count {
                1 => "Invitations, 1 to answer".to_owned(),
                many => format!("Invitations, {many} to answer"),
            });
        Some(div().pt(px(space::L)).child(row))
    }

    pub(super) fn invitations_dialog(
        &self,
        phase: Phase,
        style: &Style,
        close: impl Fn(&mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let one = |id: &usize| {
            let entry = self.entry(*id)?;
            let date = entry.days().0;
            let clock = self.settings.clock();
            let mut when = date.strftime("%A %-d %B").to_string();
            if let EventTime::Timed { start, .. } = entry.time {
                when += &format!(", {}", clock.words(start.time()));
            }
            if let Some(repeat) = &entry.repeat {
                when += &format!("\n{}", repeat_words(repeat, entry.one.at.date()));
            }
            let when = match entry.asked_by() {
                Some(by) => format!("{by}\n{when}"),
                None => when,
            };
            let head = div()
                .flex()
                .gap(px(space::M))
                .child(bar(self.sources[entry.calendar].colour, style))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(entry.title.clone()),
                        )
                        .children(when.lines().map(|line| {
                            div()
                                .text_size(text::SECONDARY.px())
                                .line_height(text::SECONDARY.line_px())
                                .text_color(style.muted)
                                .child(line.to_owned())
                        })),
                );
            let content = div()
                .py(px(space::M))
                .flex()
                .flex_col()
                .gap(px(space::L))
                .child(head)
                .children(self.answers(*id, false, style, cx));
            Some(PreferencesGroup::new().row(content).build(style))
        };
        Dialog::new("invitations")
            .title("Invitations")
            .close_button(true)
            .content_width(400.)
            .focus_ring(&self.ring)
            .phase(phase)
            .on_close(close)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(space::M))
                    .children(self.waiting.iter().filter_map(one)),
            )
            .into_any_element()
    }
}
