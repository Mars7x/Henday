# Design and widget audit

Status: the audit Henday was designed from, before any of it was built. The
mockups each choice was made from are in `mockups/`.

Audited: Skaera `2fed077adb5b909742c9586b0a6fdc4d953d615d` (main, 21 December
2026, 24 commits after `v0.1.0`). The local checkout in `~/src/skaera` is the
same commit and clean. No calendar project existed on this machine. References
read: `docs/hig.md`, `docs/widgets.md`, the widget source, Aera's design page
and its `check-nothing-custom.sh`, and Aera's and Skiff's screenshots.

## Where the docs and the code disagree

The HIG says the code wins, so the mockups follow the code.

| Subject | `hig.md` | Code |
| --- | --- | --- |
| Dark page, sidebar, surface | #101010, #171717, #191919 | #000000, #0c0c0c, #131313 (`style.rs`) |
| Settings row height | 44 | at least 60 (`preferences/mod.rs`, `ROW_HEIGHT`) |

## Reused as it is

| Part of the calendar | Skaera widgets |
| --- | --- |
| Window, sidebar, narrow pages | `OverlaySplitView` (narrow, it starts on the content), `ToolbarView`, `HeaderBar` |
| Today, previous, next, search, new event | `Button` (medium, and circular with tooltips) |
| Month, Week, Agenda | `ViewSwitcher`; `MenuButton` with radio items where the header is short; `ViewSwitcherBar` below 550 points |
| Calendar list | `CheckRow::inset`, the calendar's mark as its `suffix` |
| Sync status | `StatusIndicator` |
| Agenda | `PreferencesPage`, a `PreferencesGroup` per day, `ActionRow::on_click` |
| Event details | `Popover`; a `Dialog` sheet at phone width |
| Event editor | `Dialog` with `cancel` and `action`, `EntryRow`, `SwitchRow`, `ComboRow` with `PopoverMenu` |
| Delete, or this event or all events | `AlertDialog` |
| Search | `SearchBar`, `SearchEntry`, `SearchDelay` |
| Empty, offline, error | `StatusPage`; `Banner` (warning, error) |
| First sync, failed save | `Toast` with `progress`; `Toast::failed` with an action |
| Settings, shortcuts, about | `PreferencesDialog`, `ShortcutsDialog`, `AboutDialog` |

## Ordinary composition, not gaps

- **Time field**: `Entry` with its `error`. The app parses "9:30".
- **Date button**: `MenuButton::popover` holding the new `Calendar`.
- **Time zone**: a `Dialog` page with `SearchEntry` over a `ListView`.
- **Calendar colours**: `style::muted_accent` maps a server's colour to one of
  Skaera's ten named accents, with its light and dark shades.
- **App icons**: calendar, repeat, place, bell, bin and offline glyphs aren't
  in Skaera's shared set. The app's asset source supplies Lucide ones at the
  same stroke weight, as the HIG allows.

## Genuine gaps

| Gap | Why existing widgets don't do it | Recommended |
| --- | --- | --- |
| `Calendar` (after `GtkCalendar`) | On Skaera's roadmap, not built. `GridView` can lay out 7 columns, but its arrows stop at the last item, its page keys move by rows in view, and it has no column headers. | A, days |
| `MonthView` | `GridView` cells are separate: no bar across days, and only the whole cell can be activated. | A, event bars |
| `WeekView` | Nothing places items by time, shares width between overlaps, or resizes by dragging. | A, side by side |
| `TextView` | `TextInput` is one line and turns line breaks into spaces, which would damage notes. On the roadmap. | A, read-only notes for now |

`MonthView` and `WeekView` share one event block, which also draws the calendar
mark. It belongs in Skaera because the apps' own check fails on a rounded,
filled box in app code. Neither view has a GTK or libadwaita counterpart to be
named after, so those names need approval too.

Colour is never the only cue: each calendar has a mark (circle, square, diamond,
triangle, bar) shown in the list, on events and under dates. Details and screen
readers give its name. A tentative event has a dashed outline.
There are more calendars than marks in some accounts, so marks repeat with a
different colour, and the name stays the final word.

## Implementation plan

Each step ends in something that runs and is tested.

1. **Widgets, in Skaera.** `Calendar`, then the event block with `MonthView`,
   then `WeekView`, on a Skaera branch. Each gets an example, accessibility and
   keyboard tests, and entries in `docs/widgets.md`.
2. **Calendar core.** A crate with no UI or network: events, all-day dates kept
   as dates rather than midnights, recurrence with exceptions, time zones,
   overlap lanes. Tests cover both daylight-saving changes, `EXDATE`,
   `RECURRENCE-ID`, "this and following", and events across midnight.
3. **Sample-data app.** All views, the editor and every state, using an
   in-memory provider. First full review in a running window.
4. **Store and sync engine.** SQLite off the UI thread, a queue of unsent
   changes, typed errors. Provider failures are tested against a fake provider.
5. **iCloud, read-only.** CalDAV against fixtures and a mock server. A real
   account is used only when you choose to sign in.
6. **iCloud, writing.** Create, edit and delete with `If-Match`, and a visible
   choice when both sides changed. Only after step 5 is verified.
7. **Finish.** README, copied `check-nothing-custom.sh`, formatting, Clippy.

Layout: `calendar-core`, `calendar-store`, `calendar-caldav`, and the app. One
provider trait, because sample data and iCloud both need it from step 3.

Candidate crates, to be proven in a spike before they are fixed: `calcard`
(iCalendar parsing), `rrule` (recurrence), `libdav` (CalDAV), `rusqlite`
(storage), `oo7` (Secret Service, already used by Luma). `rusqlite` brings in
SQLite, which is C; that would be the one FFI boundary.

## iCloud: what is known

- Apple documents two ways in: authorising a *supported* third-party app, or an
  app-specific password, which needs two-factor authentication.
  (support.apple.com/en-us/121539 and /102654)
- Those pages don't say how an app becomes supported. The plan therefore uses
  an app-specific password, stored through the Secret Service only.
- Changing the Apple Account password revokes every app-specific password, so
  "Sign in again" is a normal state and has its own mockup.
- No Apple documentation was found for iCloud's CalDAV details, including
  whether it supports `sync-collection`. The adapter will discover addresses
  and capabilities, and fall back to comparing ETags.

## Not verified

- Nothing was compiled or run against Skaera in this pass. Widget claims come
  from reading its source.
- The mockups are HTML drawn from Skaera's token values, not Skaera output.
  They were checked with a substitute font; the canvas loads Inter.
- A `MenuButton` popover opened inside a `Dialog` needs an early test.
