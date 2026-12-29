//! Files of events (`.ics`), from and for other apps: opening one shows what's
//! in it before any of that's added.

use super::page::bar;
use super::{Choice, Diary, Done, Open};
use crate::entries::{day_and_year, repeat_words};
use henday_core::{Event, Shown, occurrences};
use skaera::widgets::motion::Phase;
use skaera::widgets::style::{space, text};
use skaera::widgets::{ActionRow, Dialog, PreferencesGroup, ResponseAppearance, Style, Toast};
use skaera::{AnyElement, App, Context, PathPromptOptions, Window, div, prelude::*, px};
use std::path::{Path, PathBuf};

/// How many of a file's events are listed.
const LISTED: usize = 50;
/// The most of a file that's read, in bytes.
const LARGEST: u64 = 32 << 20;

/// A file's events, and the calendar they'd go in.
pub(super) struct Importing {
    events: Vec<Event>,
    pub(super) into: usize,
}

fn read(path: &Path) -> Result<Vec<Event>, String> {
    let size = std::fs::metadata(path).map_err(|error| error.to_string())?;
    if size.len() > LARGEST {
        return Err("It’s too large".into());
    }
    let file = std::fs::read(path).map_err(|error| error.to_string())?;
    let events = henday_icloud::import(&String::from_utf8_lossy(&file));
    match events {
        Ok(events) if events.is_empty() => Err("There are no events in it".into()),
        Ok(events) => Ok(events),
        Err(_) => Err("It isn’t a calendar file".into()),
    }
}

fn many(events: usize) -> String {
    match events {
        1 => "1 event".into(),
        many => format!("{many} events"),
    }
}

impl Diary {
    fn failed(&self, title: String, why: String, cx: &mut Context<Self>) {
        let toast = Toast::new(title).detail(why).failed();
        self.toasts.update(cx, |toasts, cx| toasts.push(toast, cx));
    }

    /// Asks for a file, and opens it.
    pub(super) fn choose_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open".into()),
        });
        cx.spawn_in(window, async move |diary, cx| {
            let chosen = chosen.await;
            let _ = diary.update_in(cx, |diary, _, cx| match chosen {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        diary.files.push_back(path);
                        cx.notify();
                    }
                }
                Ok(Err(error)) => {
                    diary.failed("Couldn’t choose a file".into(), error.to_string(), cx);
                }
                // Thought better of.
                _ => {}
            });
        })
        .detach();
    }

    /// A second launch must not interrupt another preview or an edit.
    pub(super) fn open_waiting_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.can_set()
            && self.open.is_none()
            && !self.card.open
            && !self.reading_file
            && let Some(path) = self.files.pop_front()
        {
            self.reading_file = true;
            self.open_file(path, window, cx);
        }
    }

    fn open_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let name = path.file_name().unwrap_or(path.as_os_str());
        let name = name.to_string_lossy().into_owned();
        let source = path.clone();
        let read = cx.background_executor().spawn(async move { read(&source) });
        cx.spawn_in(window, async move |diary, cx| {
            let events = read.await;
            let _ = diary.update_in(cx, |diary, _, cx| {
                diary.reading_file = false;
                if diary.open.is_some() || diary.card.open {
                    diary.files.push_front(path);
                    cx.notify();
                    return;
                }
                let into = diary
                    .new_in()
                    .ok_or("There’s no calendar here to put it in");
                match events.and_then(|events| Ok((events, into?))) {
                    Ok((events, into)) => {
                        diary.importing = Some(Importing { events, into });
                        diary.show_dialog(Open::Import);
                    }
                    Err(why) => diary.failed(format!("Couldn’t open “{name}”"), why, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Adds a file's events.
    fn import(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let Some(Importing { events, into }) = self.importing.take() else {
            return;
        };
        let (all, id) = (events.len(), self.sources[into].id.clone());
        let name = self.calendar_name(into);
        self.close_dialog();
        match self.book.add_all(&id, events) {
            Ok((added, _)) if added.is_empty() => {
                let toast = Toast::new(format!("Nothing new for {name}"));
                let toast = toast.detail(match all {
                    1 => "The event is in it already",
                    _ => "The events are all in it already",
                });
                self.toasts.update(cx, |toasts, cx| toasts.push(toast, cx));
            }
            Ok((added, changes)) => {
                let title = format!("{} added to {name}", many(added.len()));
                // To where they'd be seen.
                let first = added.first().and_then(|id| self.book.event(id));
                let first = first.map(|event| event.details.when.start().date());
                self.can_undo(title, Done::Added(added.into_iter().collect()), cx);
                self.changed(changes);
                self.show_source(into, true);
                if let Some(first) = first {
                    self.go_to(first);
                }
                self.list();
            }
            Err(error) => self.failed("Couldn’t add them".into(), error.to_string(), cx),
        }
        cx.notify();
    }

    /// Writes a calendar to a file, wherever's chosen.
    pub(super) fn export(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let source = &self.sources[at];
        let (id, name) = (source.id.clone(), source.name.to_string());
        let folder = dirs::document_dir().or_else(dirs::home_dir);
        let safe = name.replace(['/', '\0'], "-");
        let safe = safe.trim_start_matches('.').trim();
        let suggested = match safe {
            "" => "Calendar.ics".to_owned(),
            safe => format!("{safe}.ics"),
        };
        let chosen = cx.prompt_for_new_path(&folder.unwrap_or_default(), Some(&suggested));
        cx.spawn_in(window, async move |diary, cx| {
            let path = match chosen.await {
                Ok(Ok(Some(path))) => path,
                Ok(Err(error)) => {
                    let _ = diary.update(cx, |diary, cx| {
                        let title = format!("Couldn’t export {name}");
                        diary.failed(title, error.to_string(), cx);
                    });
                    return;
                }
                _ => return,
            };
            let events = diary.read_with(cx, |diary, _| {
                let events = diary.book.events.iter();
                let events = events.filter(|event| event.calendar == id);
                events.cloned().collect::<Vec<_>>()
            });
            let Ok(events) = events else {
                return;
            };
            let called = name.clone();
            let write = cx.background_executor().spawn(async move {
                let (text, left_out) = henday_icloud::export(&called, events.iter());
                let written = std::fs::write(&path, text);
                written.map(|()| (events.len() - left_out, left_out))
            });
            let written = write.await;
            let _ = diary.update(cx, |diary, cx| {
                let toast = match written {
                    Ok((events, 0)) => {
                        Toast::new(format!("{} exported from {name}", many(events))).succeeded()
                    }
                    Ok((events, left_out)) => {
                        Toast::new(format!("{} exported from {name}", many(events)))
                            .detail(format!("{} couldn’t be written", many(left_out)))
                            .failed()
                    }
                    Err(error) => Toast::new(format!("Couldn’t export {name}"))
                        .detail(error.to_string())
                        .failed(),
                };
                diary.toasts.update(cx, |toasts, cx| toasts.push(toast, cx));
            });
        })
        .detach();
    }

    /// When an event of a file's is, by the reader's clock.
    fn when_words(&self, event: &Event) -> String {
        let first = event.details.when.start().date();
        let around = (super::plus(first, -1), super::plus(first, 1));
        let found = occurrences(event, around.0, around.1, &self.here);
        let shown = found.into_iter().map(|one| one.shown).next();
        let year = self.today().year();
        let day = |date| day_and_year(date, year);
        let clock = |time| self.settings.clock().words(time);
        let when = match shown {
            Some(Shown::AllDay { first, last }) if first != last => {
                format!("{} to {}", day(first), day(last))
            }
            Some(Shown::Timed { start, end }) if start.date() == end.date() => format!(
                "{}, {} to {}",
                day(start.date()),
                clock(start.time()),
                clock(end.time())
            ),
            Some(Shown::Timed { start, end }) => format!(
                "{}, {} to {}, {}",
                day(start.date()),
                clock(start.time()),
                day(end.date()),
                clock(end.time())
            ),
            Some(Shown::AllDay { first, .. }) => day(first),
            None => day(first),
        };
        match &event.repeat {
            Some(repeat) => format!("{when}\n{}", repeat_words(repeat, first)),
            None => when,
        }
    }

    pub(super) fn import_dialog(
        &self,
        phase: Phase,
        style: &Style,
        close: impl Fn(&mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(Importing { events, into }) = &self.importing else {
            return div().into_any_element();
        };
        let colour = self.sources[*into].colour;
        let rows = events.iter().take(LISTED).map(|event| {
            ActionRow::new(event.details.title.clone())
                .subtitle(self.when_words(event))
                .prefix(bar(colour, style).h(px(32. * text::scale())))
                .build(style)
        });
        let rows = PreferencesGroup::new().rows(rows).build(style);
        let more = events.len().saturating_sub(LISTED);
        let more = (more > 0).then(|| {
            div()
                .px(px(space::M))
                .text_color(style.muted)
                .child(format!("and {more} more"))
        });
        let into = self.combo(
            Choice::Into,
            "Calendar",
            self.calendar_name(*into),
            style,
            cx,
        );
        Dialog::new("import")
            .title(format!("Add {}", many(events.len())))
            .cancel("Cancel")
            .action("import", "Add", ResponseAppearance::Suggested)
            .on_action(Self::act(cx, Self::import))
            .content_width(440.)
            .focus_ring(&self.ring)
            .phase(phase)
            .on_close(close)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(space::L))
                    .child(PreferencesGroup::new().row(into).build(style))
                    .child(rows)
                    .children(more),
            )
            .into_any_element()
    }
}
