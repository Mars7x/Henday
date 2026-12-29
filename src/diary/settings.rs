//! Settings: how the calendar opens and writes its times, what new events
//! start with, and where its calendars come from.

use super::{Choice, Diary, Kept, Open, VIEWS};
use crate::entries::{ALERTS, Group, alert_words};
use crate::keep::Task;
use crate::settings::{LENGTHS, Settings, WeekStarts, length_words, names};
use skaera::widgets::motion::Phase;
use skaera::widgets::preferences::dialog::{self, PageTab};
use skaera::widgets::{
    ComboRow, MenuItem, PreferencesDialog, PreferencesGroup, PreferencesPage, Style, SwitchRow,
};
use skaera::{
    AnyElement, App, Context, SharedString, Stateful, Window, div, point, prelude::*, px,
};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Page {
    General,
    Sources,
}

const PAGES: [(Page, &str, &str, &str); 2] = [
    (Page::General, "general", "General", "settings"),
    (Page::Sources, "sources", "Sources", "calendars"),
];

/// A setting with a menu of choices.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Setting {
    OpensOn,
    WeekStarts,
    Clock,
    Calendar,
    Length,
    Alert,
}

impl Setting {
    fn title(self) -> &'static str {
        match self {
            Setting::OpensOn => "Open on",
            Setting::WeekStarts => "Week starts on",
            Setting::Clock => "Time",
            Setting::Calendar => "Calendar",
            Setting::Length => "Length",
            Setting::Alert => "Alert",
        }
    }
}

/// A setting's choice: its words, whether it's the one, and what it does.
type Offer = (SharedString, bool, Rc<dyn Fn(&mut Settings)>);

impl Diary {
    /// Whether there's anything to keep settings with, or nothing's kept.
    pub(super) fn can_set(&self) -> bool {
        matches!(self.kept, Kept::Saved | Kept::Unsaved | Kept::Sample)
    }

    pub(super) fn show_settings(&mut self, page: Page) {
        self.online.turned = self.open == Some(Open::SignIn);
        self.turn_to(page);
        self.show_dialog(Open::Settings);
    }

    fn turn_to(&mut self, page: Page) {
        self.settings_page = page;
        self.choosing.open = false;
        self.settings_scroll.set_offset(point(px(0.), px(0.)));
    }

    /// Changes a setting, which shows at once and is kept.
    pub(super) fn set(&mut self, change: impl FnOnce(&mut Settings)) {
        let was = self.settings.clone();
        change(&mut self.settings);
        if self.settings == was {
            return;
        }
        if self.settings.week_starts != was.week_starts {
            // The weeks are other ones now: there's nothing to slide from.
            self.browsing = None;
            self.top = self.cursor.date.first_of_month();
            for pager in [&self.hours, &self.strip, &self.rows] {
                pager.rest();
            }
        }
        self.sources = self.sources_now();
        self.waiting = self.waiting_now();
        self.send(Task::Settings(self.settings.clone()));
    }

    /// Where a new event goes: the calendar that's set, if it takes them.
    pub(super) fn new_in(&self) -> Option<usize> {
        let set = self.sources.iter().position(|source| {
            source.takes_events() && Some(&source.id) == self.settings.calendar.as_ref()
        });
        set.or_else(|| self.sources.iter().position(|source| source.takes_events()))
    }

    /// What there is to choose from for a setting.
    fn offers(&self, setting: Setting) -> Vec<Offer> {
        fn offer(
            words: impl Into<SharedString>,
            on: bool,
            choose: impl Fn(&mut Settings) + 'static,
        ) -> Offer {
            (words.into(), on, Rc::new(choose))
        }
        let now = &self.settings;
        match setting {
            Setting::OpensOn => VIEWS
                .map(|(view, ..)| {
                    offer(view.name(self.phone), view == now.opens_on, move |set| {
                        set.opens_on = view
                    })
                })
                .into(),
            Setting::WeekStarts => WeekStarts::ALL
                .map(|day| {
                    let on = day == now.week_starts;
                    offer(day.words(), on, move |set| set.week_starts = day)
                })
                .into(),
            Setting::Clock => [(false, "24-hour"), (true, "12-hour")]
                .map(|(twelve, words)| {
                    let on = twelve == now.twelve_hours;
                    offer(words, on, move |set| set.twelve_hours = twelve)
                })
                .into(),
            Setting::Calendar => {
                let chosen = self.new_in();
                let sources = self.sources.iter().enumerate();
                let sources = sources.filter(|(_, source)| source.takes_events());
                let offers = sources.map(|(at, source)| {
                    let id = source.id.clone();
                    offer(self.calendar_name(at), chosen == Some(at), move |set| {
                        set.calendar = Some(id.clone());
                    })
                });
                offers.collect()
            }
            Setting::Length => LENGTHS
                .map(|minutes| {
                    let on = minutes == now.length;
                    offer(length_words(minutes), on, move |set| set.length = minutes)
                })
                .into(),
            Setting::Alert => ALERTS
                .map(|alert| {
                    let on = alert == now.alert;
                    offer(alert_words(alert), on, move |set| set.alert = alert)
                })
                .into(),
        }
    }

    /// Its menu: what it's called, and what's in it.
    pub(super) fn setting_menu(
        &self,
        setting: Setting,
        cx: &Context<Self>,
    ) -> (&'static str, Vec<MenuItem>) {
        let offers = self.offers(setting).into_iter().enumerate();
        let items = offers.map(|(at, (words, on, choose))| {
            MenuItem::radio(format!("choice-{at}"), words, on)
                .on_activate(Self::act(cx, move |diary, _, _| {
                    diary.set(|settings| choose(settings))
                }))
        });
        (setting.title(), items.collect())
    }

    /// The row a setting is chosen from; none where there's no choice.
    fn setting_row(
        &self,
        setting: Setting,
        style: &Style,
        cx: &Context<Self>,
    ) -> Option<Stateful<skaera::Div>> {
        let (value, ..) = self.offers(setting).into_iter().find(|(_, on, _)| *on)?;
        let choice = Choice::Setting(setting);
        let title = setting.title();
        let row = ComboRow::new(format!("set-{title}"), title, value)
            .open(self.choosing.open && self.choosing.what == Some(choice))
            .on_open(Self::on(cx, move |diary, &from| {
                diary.choosing.show(choice, from);
            }));
        Some(row.build(style))
    }

    fn general(&self, page: PreferencesPage, style: &Style, cx: &Context<Self>) -> PreferencesPage {
        let group = |settings: [Setting; 3]| {
            let rows = settings.into_iter();
            let rows = rows.filter_map(|setting| self.setting_row(setting, style, cx));
            rows.fold(PreferencesGroup::new(), PreferencesGroup::row)
        };
        page.group(group([
            Setting::OpensOn,
            Setting::WeekStarts,
            Setting::Clock,
        ]))
        .group(group([Setting::Calendar, Setting::Length, Setting::Alert]).heading("New events"))
    }

    /// Which groups of calendars are shown, and the account online.
    fn sources_page(
        &self,
        page: PreferencesPage,
        style: &Style,
        cx: &mut Context<Self>,
    ) -> PreferencesPage {
        let mut shown = PreferencesGroup::new()
            .heading("Show")
            .description("A hidden source and its events aren’t shown anywhere. It still syncs.");
        for group in Group::ALL {
            let within = self.sources.iter().filter(|source| source.group == group);
            let within: Vec<_> = within.map(|source| source.name.as_ref()).collect();
            if within.is_empty() && group != Group::Mine {
                continue;
            }
            let what = match within.is_empty() {
                true => "No calendars yet".to_owned(),
                false => names(&within),
            };
            let row = SwitchRow::new(
                format!("show-{}", group.words()),
                group.words(),
                !self.settings.hides(group),
            )
            .subtitle(what)
            .on_toggle(Self::on(cx, move |diary, &on: &bool| {
                diary.set(|settings| settings.hide(group, !on));
            }));
            shown = shown.row(row.build(style));
        }
        let page = page.group(shown);
        match self.can_connect() {
            true => page.group(self.account_group(style, cx).heading("iCloud account")),
            false => page,
        }
    }

    pub(super) fn settings_dialog(
        &self,
        phase: Phase,
        style: &Style,
        close: impl Fn(&mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let across = skaera::widgets::navigation::breakpoints::available_width(window);
        let page = PreferencesPage::new("settings-page", dialog::content_width(across, self.phone))
            .track_scroll(&self.settings_scroll);
        let page = match self.settings_page {
            Page::General => self.general(page, style, cx),
            Page::Sources => self.sources_page(page, style, cx),
        };
        let shown = PAGES
            .iter()
            .position(|(page, ..)| *page == self.settings_page);
        PreferencesDialog::new("settings", "Settings")
            .pages(PAGES.map(|(_, id, title, icon)| PageTab::new(id, title, icon)))
            .shown(shown.unwrap_or(0))
            .sheet(self.phone)
            .scroll(&self.settings_scroll)
            .focus_ring(&self.ring)
            .palette(style)
            .phase(phase)
            .content(
                div()
                    .size_full()
                    .relative()
                    .child(self.turned(page.build(style).size_full()))
                    .children(self.settings_bar.overlay(
                        self.settings_scroll.clone(),
                        "settings-scrollbar",
                        style,
                    )),
            )
            .on_page(Self::on(cx, |diary, &at: &usize| {
                diary.turn_to(PAGES[at].0);
            }))
            .on_close(close)
            .into_any_element()
    }
}
