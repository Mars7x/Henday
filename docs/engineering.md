# Engineering

How Henday is built, tested and put together.

## Building and testing

The Flatpak is the only way Henday is installed
([README](../README.md#install)). To work on it you can also run it straight
from the checkout. You need [Rust](https://rustup.rs) (`rust-toolchain.toml`
picks the version), a C compiler for the SQLite and the TLS that are built in,
and Skaera in `../skaera`.

```sh
cargo run -- --sample                    # a made-up December, kept nowhere
cargo run -- week                        # opens on week, month or agenda
cargo run -- trip.ics                    # shows what's in a file, to be added
cargo test --workspace --locked -j2      # everything
cargo clippy --workspace --all-targets --locked -- -D warnings
```

Without `--sample` it's a real calendar, in `$XDG_DATA_HOME/henday/calendar.db`,
apart from the Flatpak's. No test touches the network, your keyring or your
calendar.

After changing `Cargo.lock`, run `python3 scripts/sync-cargo-sources.py`: the
Flatpak builds offline from `packaging/flatpak/cargo-sources.json`. It builds
from the working trees of this repository and of `../skaera`, so uncommitted
changes are included.

### iCloud without an account

There's a made-up server, which debug builds can be sent to. It prints what to
sign in with.

```sh
cargo run -p henday-icloud --example server
CALENDAR_ICLOUD=http://127.0.0.1:8099 cargo run     # in another terminal
```

## How the code is split

- `crates/henday-core`: what a calendar is, with no window and no provider.
  `event` is what's kept, `repeat` a rule (RFC 5545, as text), `occurrences`
  works out when an event happens, `book` adds, changes and removes, `unsent` is
  what's yet to be sent, and `store` keeps it all in SQLite.
- `crates/henday-icloud`: the provider. `client` asks what's changed, `read`
  makes the core's events out of iCalendar, `send` sends a change and `write`
  puts it in an event's file, `guests` is who's asked and what they say, and
  `files` reads and writes whole calendars. Another provider would be another
  crate like it.
- `src/keep.rs`: the only thing that touches the disk, on a thread of its own.
- `src/online.rs`: the only thing that touches the network, on another, with
  passwords from `src/secrets.rs`.
- `src/settings.rs`: what's chosen in Settings, and its words.
- `src/entries.rs`: the events as the window shows them, and their words.
- `src/diary/`: the window. `mod` is what it knows and what changes it, `page`
  what it looks like, `cards` what opens over it, `accounts` the calendars
  themselves and signing in, `editor` writing an event, `invitations` being
  asked to things, `files` importing and exporting, `settings` the Settings
  dialog, `draft` an event being edited.
- `docs/`: the first design audit, and the mockups each choice was made from.
- `src/reminders.rs`: alerts, through the desktop's notification portal.

## Times and repeats

An event keeps its times by its own time zone's clock. A weekly 09:00 stays at
09:00 there when the clocks change, and is worked out again for wherever you
are. Changing one of a series changes that one, or it and all later ones.

## Syncing with iCloud

Henday talks CalDAV to `caldav.icloud.com`, when it opens and every five minutes
after. The password goes in the desktop's keyring and is only sent over HTTPS to
hosts under `icloud.com`.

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

Deleting an event, or adding those in a file, can be undone for a few seconds.
Until then it's done here but isn't sent, so an event that's put back has lost
nothing in iCloud.

Apple documents CalDAV for reading and writing events, but neither managing
calendars nor answering invitations. Both are done as the standards have it
(RFC 4918, RFC 6638), and tried only against the made-up server, not yet a real
account. Adding, naming or deleting a calendar is done there at once, or it says
why not; it isn't kept to be tried again.

## When saving fails

If a save fails the change is held, tried again every few seconds, and the
sidebar says so. A file that can't be read is left as it is.
