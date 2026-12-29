//! Henday: months, weeks and what's coming, for Linux desktops and phones.
//!
//! `calendar [week|month|agenda] [--sample] [file.ics]`: opens on what’s set unless
//! told, with `--sample` on a made-up December that's kept nowhere, and with
//! a file on what's in it, to be added.
//!
//! What a calendar is and how it's kept is in `henday-core`. Here: the
//! window (`diary`), the calendar as it's shown (`entries`), the thread that
//! keeps it (`keep`), the one that fetches others from online (`online`, with
//! their passwords in `secrets`) and saying what's coming (`reminders`).

mod diary;
mod entries;
mod keep;
mod online;
mod reminders;
mod sample;
mod secrets;
mod settings;

use diary::{Diary, From, View};
use henday_icloud::{Client, Password};
use keep::Keeper;
use skaera::widgets::Style;
use skaera::{
    App, Application, AssetSource, Bounds, SharedString, WindowBackgroundAppearance, WindowBounds,
    WindowDecorations, WindowOptions, prelude::*, px, size,
};
use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;

/// What the desktop knows it by: its `.desktop` file's name.
const APP_ID: &str = "io.github.Mars7x.Henday";

/// Its own icon, for its About dialog.
const APP_ICON: &str = "io.github.Mars7x.Henday.svg";

/// Skaera's icons, some by the calendar's own names.
struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> skaera::Result<Option<Cow<'static, [u8]>>> {
        if path == APP_ICON {
            return Ok(Some(Cow::Borrowed(include_bytes!(
                "../data/icons/hicolor/scalable/apps/io.github.Mars7x.Henday.svg"
            ))));
        }
        skaera::widgets::icons::Assets.load(match path {
            "clock" => "document-open-recent",
            "document-edit" => "pencil",
            "info" => "help-about",
            "sidebar-show" => "sidebar",
            "user-trash" => "trash",
            "view-agenda" => "list",
            path => path,
        })
    }

    fn list(&self, _: &str) -> skaera::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

/// A way to an iCloud account.
fn icloud(user: &str, password: &Password) -> Client {
    // Debug builds can be tried on a made-up one: henday-icloud's `server`
    // example.
    #[cfg(debug_assertions)]
    if let Some(server) = std::env::var("CALENDAR_ICLOUD")
        .ok()
        .and_then(|server| server.parse().ok())
    {
        return Client::at(server, user, password);
    }
    Client::icloud(user, password)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    skaera::sandbox::dispatch();
    env_logger::init();
    let mut view = None;
    let mut sample = false;
    let mut file = None;
    for word in std::env::args().skip(1) {
        match word.as_str() {
            "week" => view = Some(View::Week),
            "month" => view = Some(View::Month),
            "agenda" => view = Some(View::Agenda),
            "--sample" => sample = true,
            path if file.is_none() && path.to_lowercase().ends_with(".ics") => {
                file = Some(std::path::PathBuf::from(path));
            }
            _ => {
                return Err(format!(
                    "“{word}”: it’s henday [week|month|agenda] [--sample] [file.ics]"
                )
                .into());
            }
        }
    }
    // Asked for first, to be answered while the GPU starts.
    let desktop = skaera::widgets::Desktop::request();
    let (keeper, from) = match sample {
        true => (None, From::Sample),
        false => {
            let folder = dirs::data_dir().ok_or("There’s no home folder to keep it in")?;
            let (send, news) = async_channel::unbounded();
            let calendar = folder.join("henday/calendar.db");
            #[cfg(target_os = "linux")]
            if let Some(path) = &file
                && keep::forward(&calendar, path)
            {
                return Ok(());
            }
            let keeper = Keeper::start(calendar, send)?;
            let tasks = keeper.tasks();
            let (send, heard) = async_channel::unbounded();
            let asks = online::start(secrets::Keyring, icloud, send)?;
            let kept = From::Kept {
                tasks,
                news,
                asks,
                heard,
            };
            (Some(keeper), kept)
        }
    };
    let keeper = Rc::new(Cell::new(keeper));
    Application::new()
        .with_assets(Icons)
        .run(move |cx: &mut App| {
            skaera::widgets::init(cx, desktop.wait());
            let bounds = Bounds::centered(None, size(px(1240.), px(800.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(360.), px(420.))),
                window_background: WindowBackgroundAppearance::Transparent,
                window_decorations: Some(WindowDecorations::Client),
                app_id: Some(APP_ID.into()),
                ..Default::default()
            };
            let opened = cx.open_window(options, |window, cx| {
                cx.new(|cx| {
                    cx.observe_window_appearance(window, |_, window, cx| {
                        Style::follow_window(window, cx);
                    })
                    .detach();
                    Diary::new(from, view, file, window, cx)
                })
            });
            if let Err(error) = opened {
                log::error!("Couldn’t open a window: {error:?}");
                cx.quit();
            }
            // The last thing changed is written before it's gone. After the
            // window's own, which keeps what was being written.
            cx.on_app_quit(move |_| {
                if let Some(keeper) = keeper.take() {
                    keeper.finish();
                }
                async {}
            })
            .detach();
        });
    Ok(())
}
