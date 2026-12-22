# Henday

A calendar for Linux on Wayland, made with
[Skaera](https://github.com/Mars7x/skaera). It keeps calendars of its own on
your computer, and those in iCloud beside them. Its icon is a rooster, up with
the new day.

## Install it

Henday comes only as a Flatpak. You need `flatpak` and `git`; Rust and the rest
come from the Flatpak SDK.

```bash
scripts/install-flatpak.sh
```

It gets Skaera beside this folder (`../skaera`) if it isn't there, builds
Henday and installs it for you alone. Run it again to update. Then open it from
the app grid, or with `flatpak run io.github.Mars7x.Henday`.

It may use the network, the screen and the graphics card, and nothing else.
Files, notifications and the keyring are asked for through the desktop's
portals. Your calendars are in
`~/.var/app/io.github.Mars7x.Henday/data/henday/calendar.db`.

## Work on it

`rust-toolchain.toml` picks the Rust. It needs a C compiler too, for the SQLite
and the TLS that are built in.

```bash
cargo run -- --sample
```

shows a made-up December that's kept nowhere. Without `--sample` it's a real
one, in `$XDG_DATA_HOME/henday/calendar.db`, apart from the Flatpak's. `week`,
`month` or `agenda` opens on that view, whatever Settings says, and a file
(`trip.ics`) on what's in it, to be added.

```bash
cargo test --workspace -j2
```

No test touches the network, your keyring or your calendar. After changing
`Cargo.lock`, run `python3 scripts/sync-cargo-sources.py`, as the Flatpak builds
offline from `packaging/flatpak/cargo-sources.json`.

## iCloud

Settings, in the main menu, connects to iCloud under Sources. It asks for your Apple Account
and an **app-specific password**, which Apple needs two-factor authentication for. Make
one at [account.apple.com](https://account.apple.com), under Sign-In and
Security ([Apple's instructions](https://support.apple.com/en-us/102654)).

It reads your calendars over CalDAV from `caldav.icloud.com` when it opens and
every five minutes after, and sends what you change there. The password goes in
the desktop's keyring (the Secret Service) and is only sent over HTTPS to hosts
under `icloud.com`. Your account's name and its events are kept in the
calendar's own file, so they're there offline.

To try it without an account there's a made-up one, which debug builds can be
sent to:

```bash
cargo run -p henday-icloud --example server
```

```bash
CALENDAR_ICLOUD=http://127.0.0.1:8099 cargo run
```

It prints what to sign in with.

Calendars in iCloud can be added from the sidebar, and named and deleted from
their ⓘ. That's done there at once, or it says why not: it isn't kept to be
tried again. Those somebody else shares with you are only theirs to name and
delete. Colours chosen here stay here.

Apple documents CalDAV for reading and writing events, but neither managing
calendars nor answering invitations. Both are done as the standards have it (RFC 4918,
RFC 6638), and tried only against the made-up server, not yet a real account.

## Adding an event

The + at the top, or Ctrl+N, adds one on the day that's chosen, from the next
full hour; clicking a time adds one there. Either opens the same card, which
editing uses too: a title, when, and which calendar, with the rest added a line
at a time. Closed half written, it can be gone back to for a few seconds.

## Invitations

What you've been asked to and not answered is drawn as an outline, and listed
under Invitations in the sidebar. An answer changes only your own line of the
event, and iCloud is what tells whoever asked. Declining can be undone for a
few seconds, before anything's sent. What you've declined is out of sight, but
search still finds it, to change your mind.

## Files

The main menu imports a calendar file (`.ics`), showing what's in it first,
and each calendar's ⓘ exports it to one. Events that are in the calendar already
aren't added twice. Guests are left out, both ways: nobody's asked
to anything by your opening a file.

## Settings

General has the view it opens on, the day weeks start on, 24 or 12-hour time,
and the calendar, length and alert new events start with. Sources hides a whole
group of calendars, "My calendars" or iCloud, say: it's gone from the sidebar and every
view, isn't offered for new events and gives no alerts, but still syncs, and
each calendar's tick is as it was when it's back. They're kept in the
calendar's own file.

## How it's made

- `crates/henday-core`: what a calendar is, with no window and no provider.
  `event` is what's kept, `repeat` a rule (RFC 5545, as text),
  `occurrences` works out when an event happens, `book` adds, changes and
  removes, `unsent` is what's yet to be sent, and `store` keeps it all in SQLite.
- `crates/henday-icloud`: the provider. `client` asks what's changed, `read`
  makes the core's events out of iCalendar, `send` sends a change and `write`
  puts it in an event's file, `guests` is who's asked and what they say, and
  `files` reads and writes whole calendars. Another provider would be another crate like it.
- `src/keep.rs`: the only thing that touches the disk, on a thread of its own.
- `src/online.rs`: the only thing that touches the network, on another, with
  passwords from `src/secrets.rs`.
- `src/settings.rs`: what's chosen in Settings, and its words.
- `src/entries.rs`: the events as the window shows them, and their words.
- `src/diary/`: the window. `mod` is what it knows and what changes it, `page`
  what it looks like, `cards` what opens over it, `accounts` the calendars
  themselves and signing in, `editor` writing an event, `invitations` being asked to things, `files`
  importing and exporting, `settings` the Settings dialog, `draft` an event
  being edited.
- `docs/`: the first design audit, and the mockups each choice was made from.
- `src/reminders.rs`: alerts, through the desktop's notification portal.

An event keeps its times by its own time zone's clock. A weekly 09:00 stays at
09:00 there when the clocks change, and is worked out again for wherever you
are. Changing one of a series changes that one, or it and all later ones.

A sync asks for each calendar's tag, then for each event's, and fetches only
those that differ. What changed and how far that got are written together, so
one that breaks off starts again from where it was. Offline or refused, what's
here stays, the sidebar says so, and it's tried again after 20 seconds and then
less and less often. A password that's no longer accepted is asked for again.

A change to an event in iCloud shows at once, and is kept until it's been sent,
through closing the app too. Sending asks for the event's file as it is there,
changes only the lines the change is about, and has it taken only if nobody was
quicker; if somebody was, it starts over from theirs. So what's changed there
and here is kept beside each other, and where both changed the same thing,
what was changed here stays. One that was deleted there stays deleted, and one
deleted here but changed there stays; either is said, as is a change iCloud
won't take.

Deleting an event, or adding those in a file, can be undone for a few seconds. Until then it's done here
but isn't sent, so an event that's put back has lost nothing in iCloud.

If a save fails the change is held, tried again every few seconds, and the
sidebar says so. A file that can't be read is left as it is.

## What it doesn't do yet

- Change events with guests, beyond answering, or those that repeat in ways it
  can't follow. Nor invite anybody, or answer for one of a series alone.
- Connect to more than one account.
- iCloud's reminders, attachments, and all but the first
  of an event's alerts. Alerts at a set time, or after the start, are left out.
  Changing the alert of an event that has several leaves it with one.
- A time zone that's known neither to the system nor by its own file is taken
  as yours.
- Other online calendars.
- Repeats that end after so many times can be kept and shown, but not made.
- Opening a file while it's running opens a second window, which knows nothing
  of the first.
- Alerts come only while it's open.
- What couldn't be saved is lost if it's closed before a retry works.
