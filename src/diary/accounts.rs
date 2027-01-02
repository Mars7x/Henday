//! The calendars themselves: adding one, its name, taking it away, and the
//! account online others come from.

use super::settings::Page;
use super::{Diary, Kept, Open};
use crate::entries::{Group, kept_colour};
use crate::keep::Task;
use crate::online::{Ask, Heard, Problem, State, Wish};
use henday_core::{Account, CalendarId, Change, Progress, Sent};
use henday_icloud::{Error, Password};
use skaera::widgets::calendar::DateTime;
use skaera::widgets::motion::{self, Phase};
use skaera::widgets::navigation::back_button;
use skaera::widgets::style::{radius, space, text};
use skaera::widgets::{
    ActionRow, AlertDialog, Button, ButtonSize, CalendarColour, Dialog, EntryRow, LinkButton,
    PasswordEntryRow, PreferencesGroup, ResponseAppearance, Style, TextInput, TextInputEvent,
    Toast,
};
use skaera::{
    AnyElement, App, Context, Div, Entity, Focusable, Hsla, Rgba, SharedString, Window, div,
    prelude::*, px, rgb,
};

/// Where Apple has app-specific passwords made.
const APPLE_ACCOUNT: &str = "https://account.apple.com";

/// How what's online is doing.
#[derive(Default)]
pub(super) struct Online {
    state: Option<State>,
    /// When it was last all here, by the reader's clock.
    synced: Option<DateTime>,
    /// Whether the dialog went between the sources and signing in, rather
    /// than opening on one of them.
    pub(super) turned: bool,
    form: Option<Form>,
}

/// Signing in, as far as it's typed.
struct Form {
    /// The account that's signed in to again; none for a new one.
    account: Option<Account>,
    user: Entity<TextInput>,
    password: Entity<TextInput>,
    busy: bool,
    wrong: Option<SharedString>,
}

impl Form {
    /// Whether there's enough to try.
    fn ready(&self, cx: &App) -> bool {
        let typed = |field: &Entity<TextInput>| !field.read(cx).text().trim().is_empty();
        !self.busy && typed(&self.user) && typed(&self.password)
    }
}

/// A new calendar: where it'll be, and how making it there is going.
pub(super) struct Making {
    group: Group,
    busy: bool,
    wrong: Option<SharedString>,
}

/// Why something asked of iCloud's calendars wasn't done.
fn why(problem: &Problem) -> String {
    match problem {
        // It's answering, and the answer's no.
        Problem::ICloud(Error::Refused(400..500)) => "iCloud doesn’t allow it".into(),
        problem => problem.to_string(),
    }
}

/// A colour as `0xrrggbb`.
fn hex(colour: Hsla) -> u32 {
    let colour = Rgba::from(colour);
    let part = |part: f32| (part.clamp(0., 1.) * 255.).round() as u32;
    part(colour.r) << 16 | part(colour.g) << 8 | part(colour.b)
}

/// What became of a change to something deleted there.
const LOST: &str = "So your change to it is gone";

impl Diary {
    pub(super) fn ask(&self, ask: Ask) {
        if let Some(asks) = &self.asks {
            let _ = asks.send(ask);
        }
    }

    /// Listens to what comes from online.
    pub(super) fn hear_online(
        heard: async_channel::Receiver<Heard>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |diary, cx| {
            while let Ok(heard) = heard.recv().await {
                let took = diary.update_in(cx, |diary, window, cx| {
                    diary.take(heard, window, cx);
                    cx.notify();
                });
                if took.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    fn take(&mut self, heard: Heard, window: &mut Window, cx: &mut Context<Self>) {
        let unsent = self.book.unsent.clone();
        self.take_in(heard, window, cx);
        // What's changed there is in what's still to be sent now.
        if !self.book.unsent.is_empty() && self.book.unsent != unsent {
            self.send_changes();
        }
    }

    /// Says that something changed here isn't so there.
    fn say(&self, title: String, detail: impl Into<SharedString>, cx: &mut Context<Self>) {
        let toast = Toast::new(title).detail(detail).failed();
        self.toasts.update(cx, |toasts, cx| toasts.push(toast, cx));
    }

    fn take_in(&mut self, heard: Heard, window: &mut Window, cx: &mut Context<Self>) {
        // One signed out of may still have been on its way.
        let known = |diary: &Diary, id| diary.book.accounts.iter().any(|one| one.id == id);
        match heard {
            Heard::SignedIn(account) => {
                let accounts = &mut self.book.accounts;
                if let Some(known) = accounts.iter_mut().find(|one| one.id == account.id) {
                    // Signed in again, it may be with another address.
                    if known.user != account.user {
                        known.user = account.user;
                        self.synced(Vec::new(), None);
                    }
                } else {
                    self.book.accounts.push(account);
                    // Just connected, it's to be seen.
                    self.set(|settings| settings.hide(Group::ICloud, false));
                    self.synced(Vec::new(), None);
                }
                // The password isn't kept in a field nobody sees.
                self.online.form = None;
                self.online.state = Some(State::Syncing);
                if self.open == Some(Open::SignIn) {
                    self.show_sources(window, cx);
                }
            }
            Heard::Refused(problem) => {
                log::warn!("Couldn’t sign in: {problem:?}");
                if let Some(form) = &mut self.online.form {
                    form.busy = false;
                    form.wrong = Some(match &problem {
                        Problem::ICloud(Error::SignedOut) => {
                            "iCloud didn’t accept these. It needs an app-specific password.".into()
                        }
                        problem => problem.to_string().into(),
                    });
                }
            }
            Heard::State(account, state) if known(self, account.clone()) => {
                if matches!(state, State::Synced) {
                    self.online.synced = Some(super::time_in(&self.here));
                }
                self.online.state = Some(state);
            }
            Heard::Calendars(account, there) if known(self, account.clone()) => {
                let before = self.book.calendars.clone();
                let gone = self.book.set_calendars(&account, &there);
                if before != self.book.calendars {
                    self.synced(gone, None);
                }
            }
            Heard::Granted(account, wish, how) if known(self, account.clone()) => {
                self.granted(wish, how, cx);
            }
            Heard::Changes(changes, progress) if self.book.calendar(&progress.0).is_some() => {
                let (changes, lost) = self.book.synced(changes);
                for title in lost {
                    self.say(format!("“{title}” was deleted in iCloud"), LOST, cx);
                }
                self.synced(changes, Some(progress));
            }
            Heard::Sent(id, edit, how) => {
                let unsent = self.book.unsent.iter().find(|one| one.id == id);
                let title = unsent.and_then(|one| one.now.as_ref().or(one.base.as_ref()));
                if let Some(title) = title.map(|event| event.details.title.clone()) {
                    match &how {
                        Sent::Done(_) => {}
                        Sent::Lost(None) => {
                            self.say(format!("“{title}” was deleted in iCloud"), LOST, cx);
                        }
                        Sent::Lost(Some(_)) => self.say(
                            format!("“{title}” was changed in iCloud"),
                            "So it hasn’t been deleted",
                            cx,
                        ),
                        Sent::Refused(there) => self.say(
                            format!("iCloud didn’t accept “{title}”"),
                            match there {
                                Some(_) => "It’s back to how it was",
                                None => "It hasn’t been added",
                            },
                            cx,
                        ),
                    }
                    let changes = self.book.sent(&id, edit, &how);
                    self.synced(changes, None);
                }
            }
            _ => {}
        }
    }

    /// Shows and keeps what came from online.
    fn synced(&mut self, changes: Vec<Change>, progress: Option<Progress>) {
        self.relist();
        self.send(Task::Synced {
            accounts: self.book.accounts.clone(),
            calendars: self.book.calendars.clone(),
            changes,
            unsent: self.book.unsent.clone(),
            progress,
        });
    }

    /// Whether only signing in again will bring more.
    pub(super) fn signed_out(&self) -> bool {
        matches!(&self.online.state, Some(State::Failed(problem)) if problem.signed_out())
    }

    /// Whether it's to be tried again, or needs the reader.
    pub(super) fn sync_failed(&self) -> bool {
        matches!(self.online.state, Some(State::Failed(_)))
    }

    /// How it's doing online, and whether that's something wrong.
    pub(super) fn online_words(&self) -> Option<(String, bool)> {
        if self.book.accounts.is_empty() {
            return None;
        }
        let at = |at: DateTime| self.settings.clock().words(at.time());
        let waiting = match self.book.unsent.len() {
            0 => None,
            1 => Some("1 change to send".to_owned()),
            many => Some(format!("{many} changes to send")),
        };
        Some(match &self.online.state {
            None | Some(State::Syncing) => ("Syncing with iCloud".into(), false),
            Some(State::Synced) => {
                let when = self.online.synced.map(at).unwrap_or_default();
                (format!("Synced with iCloud at {when}"), false)
            }
            Some(State::Failed(problem)) => match problem {
                problem if problem.signed_out() => ("Signed out of iCloud".into(), true),
                Problem::ICloud(Error::Offline(_)) if let Some(waiting) = waiting => {
                    (format!("Offline, {waiting}"), false)
                }
                Problem::ICloud(_) if let Some(waiting) = waiting => {
                    (format!("{waiting}, trying again"), true)
                }
                Problem::ICloud(Error::Offline(_)) => match self.online.synced {
                    Some(when) => (format!("Offline, iCloud is from {}", at(when)), false),
                    None => ("Offline, iCloud is from last time".into(), false),
                },
                Problem::ICloud(_) => ("Couldn’t sync, trying again".into(), true),
                _ => (format!("Couldn’t open the {}", crate::secrets::NAME), true),
            },
        })
    }

    /// The field a calendar's named in.
    pub(super) fn naming_field(window: &Window, cx: &mut Context<Self>) -> Entity<TextInput> {
        let naming = cx.new(|cx| TextInput::new("", "Name", cx).label("Name"));
        // Typed in a calendar's card, it's called that as it's typed.
        cx.observe(&naming, |diary, field, cx| {
            let name = field.read(cx).text().trim().to_owned();
            if let Some(at) = diary.colouring
                && diary.sources[at].group == Group::Mine
                && !name.is_empty()
                && diary.book.calendars[at].name != name
            {
                diary.book.calendars[at].name = name;
                diary.calendars_changed();
            }
            cx.notify();
        })
        .detach();
        cx.subscribe_in(&naming, window, |diary, _, event, _, cx| {
            if *event == TextInputEvent::Submitted {
                match diary.open {
                    Some(Open::NewCalendar) => diary.add_calendar(cx),
                    _ => diary.close_colours_as_typed(cx),
                }
                cx.notify();
            }
        })
        .detach();
        naming
    }

    /// Closes a calendar's card. What's typed in one of iCloud's is only its
    /// name once it's closed: it's told once, not letter by letter.
    pub(super) fn close_colours_as_typed(&mut self, cx: &App) {
        let Some(at) = self.colouring.take() else {
            return;
        };
        let now = self.naming.read(cx).text().trim().to_owned();
        let calendar = &mut self.book.calendars[at];
        let (true, Some(account)) = (self.sources[at].own, calendar.account.clone()) else {
            return;
        };
        if now.is_empty() || now == calendar.name || !self.can_change_online() {
            return;
        }
        let calendar = &mut self.book.calendars[at];
        let wish = Wish::Rename {
            id: calendar.id.clone(),
            was: std::mem::replace(&mut calendar.name, now.clone()),
            now,
        };
        self.calendars_changed();
        self.ask(Ask::Calendar(account, wish));
    }

    /// Closes it without that: something else is being done to it.
    pub(super) fn close_colours(&mut self) {
        self.colouring = None;
    }

    /// Whether iCloud's calendars can be asked anything of.
    pub(super) fn can_change_online(&self) -> bool {
        self.can_connect() && !self.book.accounts.is_empty() && !self.signed_out()
    }

    /// Whether the calendar `at` is the reader's to rename and delete here.
    pub(super) fn can_name(&self, at: usize) -> bool {
        let source = &self.sources[at];
        match source.group {
            Group::Mine => true,
            Group::ICloud => source.own && self.can_change_online(),
            Group::Subscribed => false,
        }
    }

    pub(super) fn new_calendar(&mut self, group: Group, cx: &mut Context<Self>) {
        self.close_colours_as_typed(cx);
        self.naming.update(cx, TextInput::clear);
        self.making = Some(Making {
            group,
            busy: false,
            wrong: None,
        });
        // To start with, one that few others have.
        self.colour = match self.book.unlike() {
            henday_core::Colour::Accent(at) => {
                CalendarColour::Accent(at).colour(cx.global::<Style>())
            }
            henday_core::Colour::Custom(own) => rgb(own).into(),
        };
        self.mixing = false;
        self.show_dialog(Open::NewCalendar);
        cx.notify();
    }

    /// Takes in how something asked of iCloud's calendars went.
    fn granted(
        &mut self,
        wish: Wish,
        how: Result<Option<CalendarId>, Problem>,
        cx: &mut Context<Self>,
    ) {
        match (wish, how) {
            (Wish::Add { .. }, Ok(id)) => {
                let colour = CalendarColour::of(self.colour, cx.global::<Style>());
                let mut calendars = self.book.calendars.iter_mut();
                if let Some(new) = calendars.find(|one| Some(&one.id) == id.as_ref()) {
                    new.colour = kept_colour(colour);
                    self.calendars_changed();
                }
                self.set(|settings| settings.hide(Group::ICloud, false));
                self.making = None;
                if self.open == Some(Open::NewCalendar) {
                    self.close_dialog();
                }
            }
            (Wish::Add { name, .. }, Err(problem)) => {
                let making = self.making.as_mut();
                match making.filter(|_| self.open == Some(Open::NewCalendar)) {
                    Some(making) => {
                        making.busy = false;
                        making.wrong = Some(why(&problem).into());
                    }
                    // Closed meanwhile.
                    None => self.say(format!("“{name}” wasn’t added"), why(&problem), cx),
                }
            }
            (Wish::Rename { .. }, Ok(_)) => {}
            (Wish::Rename { id, was, now }, Err(problem)) => {
                self.say(format!("“{was}” wasn’t renamed"), why(&problem), cx);
                let mut calendars = self.book.calendars.iter_mut();
                let here = calendars.find(|one| one.id == id && one.name == now);
                if let Some(calendar) = here {
                    calendar.name = was;
                    self.calendars_changed();
                }
            }
            (Wish::Delete { name, .. }, Ok(_)) => {
                let toast = Toast::new(format!("“{name}” deleted from iCloud")).succeeded();
                self.toasts.update(cx, |toasts, cx| toasts.push(toast, cx));
                // What was waiting to be sent to it went with it.
                self.send_changes();
            }
            (Wish::Delete { name, .. }, Err(problem)) => {
                self.say(format!("“{name}” wasn’t deleted"), why(&problem), cx);
            }
        }
    }

    fn add_calendar(&mut self, cx: &mut Context<Self>) {
        let name = self.naming.read(cx).text().trim().to_owned();
        if name.is_empty() {
            return;
        }
        let Some(making) = &mut self.making else {
            return;
        };
        let colour = CalendarColour::of(self.colour, cx.global::<Style>());
        if making.group == Group::ICloud {
            let account = self.book.accounts.first().map(|one| one.id.clone());
            if let Some(account) = account.filter(|_| !making.busy) {
                (making.busy, making.wrong) = (true, None);
                let colour = hex(self.colour);
                self.ask(Ask::Calendar(account, Wish::Add { name, colour }));
                cx.notify();
            }
            return;
        }
        self.book.add_calendar(&name, kept_colour(colour));
        self.set(|settings| settings.hide(Group::Mine, false));
        self.relist();
        self.calendars_changed();
        self.close_dialog();
        cx.notify();
    }

    /// Asks whether to delete the calendar `at`.
    pub(super) fn ask_to_delete(&mut self, at: usize) {
        self.colouring = None;
        self.deleting = Some(self.sources[at].id.clone());
        self.show_dialog(Open::DeleteCalendar);
    }

    fn delete_calendar(&mut self) {
        let Some(id) = self.deleting.take() else {
            return;
        };
        let Some(calendar) = self.book.calendar(&id) else {
            return;
        };
        // One of iCloud's is gone from here once it's gone from there.
        if let Some(account) = calendar.account.clone() {
            let name = calendar.name.clone();
            self.ask(Ask::Calendar(account, Wish::Delete { id, name }));
            return;
        }
        match self.book.remove_calendar(&id) {
            Ok(gone) => {
                self.relist();
                self.changed(gone);
                self.calendars_changed();
            }
            Err(error) => log::warn!("Couldn’t delete the calendar: {error}"),
        }
    }

    /// Signs in to iCloud, or in again to an account it's been signed out of.
    pub(super) fn show_sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let account = self.book.accounts.first().cloned();
        let user = account.as_ref().map(|account| account.user.clone());
        let user = cx.new(|cx| {
            TextInput::new(user.unwrap_or_default(), "name@example.com", cx).label("Apple Account")
        });
        let password = cx.new(|cx| {
            TextInput::new("", "xxxx-xxxx-xxxx-xxxx", cx)
                .label("App-specific password")
                .secret()
        });
        for field in [&user, &password] {
            cx.observe(field, |_, _, cx| cx.notify()).detach();
            cx.subscribe_in(field, window, |diary, _, event, window, cx| {
                if *event == TextInputEvent::Submitted {
                    diary.sign_in(window, cx);
                }
            })
            .detach();
        }
        self.online.form = Some(Form {
            account,
            user,
            password,
            busy: false,
            wrong: None,
        });
        // Gone to from the sources, or opened straight from the banner.
        self.online.turned = self.open == Some(Open::Settings);
        self.show_dialog(Open::SignIn);
        cx.notify();
    }

    fn sign_in(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.online.form.as_mut().filter(|form| form.ready(cx)) else {
            return;
        };
        form.busy = true;
        form.wrong = None;
        let user = form.user.read(cx).text().trim().to_owned();
        let password = Password::new(form.password.read(cx).text().trim());
        let account = form.account.clone();
        self.ask(Ask::SignIn {
            account,
            user,
            password,
        });
        cx.notify();
    }

    /// Leaves iCloud, and takes what's from there away from here.
    fn sign_out(&mut self) {
        let Some(id) = self.book.accounts.first().map(|one| one.id.clone()) else {
            return;
        };
        let gone = self.book.remove_account(&id);
        self.ask(Ask::SignOut(id));
        self.online = Online::default();
        self.synced(gone, None);
    }

    /// The dialogs that are about calendars.
    pub(super) fn calendar_dialog(
        &self,
        open: Open,
        phase: Phase,
        style: &Style,
        close: impl Fn(&mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match open {
            Open::NewCalendar => {
                let making = self.making.as_ref();
                let busy = making.is_some_and(|making| making.busy);
                let online = making.is_some_and(|making| making.group == Group::ICloud);
                let colours = self.colours("Colour".into(), style, window, cx, |_, _| {});
                let name = EntryRow::new("calendar-name", self.naming.clone())
                    .title("Name")
                    .disabled(busy)
                    .focus_ring(&self.ring)
                    .build(style, cx);
                let wrong = making.and_then(|making| making.wrong.clone());
                let fields = PreferencesGroup::new().row(name).row(colours);
                Dialog::new("new-calendar")
                    .title(match online {
                        true => "New iCloud calendar",
                        false => "New calendar",
                    })
                    .cancel("Cancel")
                    .action("add-calendar", "Add", ResponseAppearance::Suggested)
                    .action_enabled(!self.naming.read(cx).text().trim().is_empty() && !busy)
                    .action_busy(busy)
                    .on_action(Self::act(cx, |diary, _, cx| diary.add_calendar(cx)))
                    .content_width(400.)
                    .initial_focus(&self.naming.focus_handle(cx))
                    .focus_ring(&self.ring)
                    .phase(phase)
                    .on_close(close)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(space::M))
                            .child(fields.build(style))
                            .children(wrong.map(|why| self.wrong(why, style))),
                    )
                    .into_any_element()
            }
            Open::DeleteCalendar => {
                let calendar = self.deleting.as_ref().and_then(|id| self.book.calendar(id));
                let name = calendar.map(|one| one.name.clone()).unwrap_or_default();
                let events = self.book.events.iter();
                let events = events.filter(|one| Some(&one.calendar) == self.deleting.as_ref());
                let online = calendar.is_some_and(|one| one.account.is_some());
                let everywhere = if online { ", on all your devices" } else { "" };
                let body = match events.count() {
                    0 if online => "It goes from all your devices. It has no events.".to_owned(),
                    0 => "It has no events.".to_owned(),
                    1 => format!("Its one event goes with it{everywhere}."),
                    many => format!("Its {many} events go with it{everywhere}."),
                };
                let body = format!("{body} This can’t be undone.");
                let heading = match online {
                    true => format!("Delete “{name}” from iCloud?"),
                    false => format!("Delete “{name}”?"),
                };
                let diary = cx.entity().downgrade();
                AlertDialog::new("delete-calendar", heading)
                    .body(body)
                    .response("cancel", "Cancel", ResponseAppearance::Default)
                    .response("delete", "Delete", ResponseAppearance::Destructive)
                    .close_response("cancel")
                    .focus_ring(&self.ring)
                    .phase(phase)
                    .on_response(move |response, _, cx| {
                        let _ = diary.update(cx, |diary, cx| {
                            if response.as_ref() == "delete" {
                                diary.delete_calendar();
                            }
                            diary.close_dialog();
                            cx.notify();
                        });
                    })
                    .on_close(close)
                    .into_any_element()
            }
            Open::SignIn => self.sign_in_dialog(phase, style, close, window, cx),
            Open::Disconnect => self.disconnect_dialog(phase, cx),
            _ => self.settings_dialog(phase, style, close, window, cx),
        }
    }

    fn sign_in_dialog(
        &self,
        phase: Phase,
        style: &Style,
        close: impl Fn(&mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(form) = &self.online.form else {
            return div().into_any_element();
        };
        let again = form.account.is_some();
        let small = |words: SharedString| -> Div {
            div()
                .text_size(text::SECONDARY.px())
                .line_height(text::SECONDARY.line_px())
                .text_color(style.muted)
                .child(words)
        };
        let how = div()
            .px(px(space::XS))
            .flex()
            .flex_col()
            .items_start()
            .gap(px(space::S))
            .child(small(
                "Apple gives other apps a password of their own, not the one you sign in with. \
                 Make one under Sign-In and Security, App-Specific Passwords."
                    .into(),
            ))
            .child(
                LinkButton::new("apple-account", APPLE_ACCOUNT, "Open account.apple.com")
                    .focus_ring(&self.ring)
                    .build(style, cx),
            );
        let fields = PreferencesGroup::new()
            .row(
                EntryRow::new("sign-in-user", form.user.clone())
                    .title("Apple Account")
                    .disabled(form.busy || again)
                    .focus_ring(&self.ring)
                    .build(style, cx),
            )
            .row(
                PasswordEntryRow::new("sign-in-password", form.password.clone())
                    .title("App-specific password")
                    .error(form.wrong.clone())
                    .disabled(form.busy)
                    .focus_ring(&self.ring)
                    .build(style, window, cx),
            )
            .build(style);
        let page = div()
            .flex()
            .flex_col()
            .gap(px(space::L))
            .child(how)
            .child(fields)
            .child(small(
                format!(
                    "The password is kept in your {}. What you add, change \
                     or delete in these calendars is changed in iCloud too.",
                    crate::secrets::NAME,
                )
                .into(),
            ));
        let turn = Self::act(cx, Self::show_sources);
        let back = back_button(
            "sign-in-back",
            Some(&self.ring),
            "go-previous",
            false,
            style,
            cx,
        )
        .on_click(move |_, window, cx| turn(window, cx));
        let first = if again { &form.password } else { &form.user };
        Dialog::new("sign-in")
            .title(if again {
                "Sign in again"
            } else {
                "Connect iCloud"
            })
            .header_start(back)
            .action("connect", "Connect", ResponseAppearance::Suggested)
            .action_enabled(form.ready(cx))
            .action_busy(form.busy)
            .on_action(Self::act(cx, Self::sign_in))
            .content_width(440.)
            .initial_focus(&first.focus_handle(cx))
            .focus_ring(&self.ring)
            .phase(phase)
            .on_close(close)
            .child(self.turned(page))
            .into_any_element()
    }

    /// The account online and how it's doing, or connecting to one.
    pub(super) fn account_group(&self, style: &Style, cx: &mut Context<Self>) -> PreferencesGroup {
        let button = |button: Button,
                      id: &'static str,
                      act: fn(&mut Diary, &mut Window, &mut Context<Diary>)| {
            let act = Self::act(cx, act);
            let button = button
                .size(ButtonSize::Small)
                .on_click(move |_, window, cx| act(window, cx))
                .build(style);
            self.ring.control(button, id.into(), radius::COMPACT, cx)
        };
        let icloud = ActionRow::new("iCloud");
        let mut rows = PreferencesGroup::new();
        if let Some(account) = self.book.accounts.first() {
            let (words, wrong) = self.online_words().unwrap_or_default();
            let icloud = match &self.online.state {
                Some(State::Failed(problem)) if wrong => icloud
                    .subtitle(problem.to_string())
                    .subtitle_colour(style.error),
                _ => icloud.subtitle(format!("{}\n{words}", account.user)),
            };
            let does = match self.signed_out() {
                true => button(
                    Button::new("sign-in-again").label("Sign in").primary(),
                    "sign-in-again",
                    Self::show_sign_in,
                ),
                false => button(
                    Button::new("sync-now")
                        .label("Sync now")
                        .busy(matches!(self.online.state, None | Some(State::Syncing))),
                    "sync-now",
                    |diary, _, _| diary.ask(Ask::Sync),
                ),
            };
            let leave = button(
                Button::new("leave-icloud").label("Disconnect"),
                "leave-icloud",
                |diary, _, _| diary.show_dialog(Open::Disconnect),
            );
            rows = rows.row(icloud.suffix(does).build(style)).row(
                ActionRow::new("Stop using iCloud here")
                    .subtitle("Its calendars leave this device, and stay in iCloud")
                    .suffix(leave)
                    .build(style),
            );
        } else {
            let connect = button(
                Button::new("connect-icloud").label("Connect"),
                "connect-icloud",
                Self::show_sign_in,
            );
            rows = rows.row(
                icloud
                    .subtitle("See and change your iCloud calendars here")
                    .suffix(connect)
                    .build(style),
            );
        }
        rows
    }

    /// Asks whether to leave iCloud: coming back takes another password.
    fn disconnect_dialog(&self, phase: Phase, cx: &mut Context<Self>) -> AnyElement {
        let diary = cx.entity().downgrade();
        AlertDialog::new("disconnect-icloud", "Disconnect iCloud?")
            .body(match self.book.unsent.is_empty() {
                true => {
                    "Its calendars leave this device, and stay in iCloud. \
                     Connecting again needs an app-specific password."
                }
                false => {
                    "What you’ve changed hasn’t all been sent to iCloud, and that \
                     will be lost. Its calendars leave this device, and stay in iCloud."
                }
            })
            .response("cancel", "Cancel", ResponseAppearance::Default)
            .response("disconnect", "Disconnect", ResponseAppearance::Destructive)
            .close_response("cancel")
            .focus_ring(&self.ring)
            .phase(phase)
            .on_response(move |response, window, cx| {
                let _ = diary.update(cx, |diary, cx| {
                    if response.as_ref() == "disconnect" {
                        diary.sign_out();
                    }
                    diary.show_sources(window, cx);
                    cx.notify();
                });
            })
            .on_close(Self::act(cx, Self::show_sources))
            .into_any_element()
    }

    /// Shows where calendars come from, the keyboard on what's there for the
    /// account: its button is drawn anew, so nothing else would find it.
    pub(super) fn show_sources(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let button = match self.open {
            _ if self.book.accounts.is_empty() => "connect-icloud",
            Some(Open::Disconnect) => "leave-icloud",
            _ if self.signed_out() => "sign-in-again",
            _ => "sync-now",
        };
        self.ring.handle(button.into(), cx).focus(window);
        self.show_settings(Page::Sources);
    }

    /// What's in the dialog, coming in as a page does if it was turned to.
    pub(super) fn turned(&self, page: impl IntoElement) -> AnyElement {
        match self.online.turned {
            true => motion::appear("turned", (), page).rise().into_any_element(),
            false => page.into_any_element(),
        }
    }

    /// Whether calendars can be added and connected to: not while there's
    /// nowhere to keep them.
    pub(super) fn can_connect(&self) -> bool {
        self.asks.is_some() && matches!(self.kept, Kept::Saved | Kept::Unsaved)
    }
}
