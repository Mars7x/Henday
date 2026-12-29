# Engineering

How to build, test and change Henday, and how it works inside.

## Building and testing

You need [Rust](https://rustup.rs) and a C compiler (for SQLite and
encryption). `rust-toolchain.toml` picks the Rust version.

| Command | What it does |
| --- | --- |
| `cargo run -- --sample` | Opens Henday with made-up events, and saves nothing |
| `cargo run -- week` | Opens on `week`, `month` or `agenda` |
| `cargo run -- trip.ics` | Opens a calendar file to import |
| `cargo test --workspace --locked` | Runs every test |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | Checks the code |

Without `--sample`, a copy run this way keeps its calendar in
`~/.local/share/henday/calendar.db`, apart from the installed app's.

The tests never use the network, your keyring or your calendar.

### Try iCloud without an account

A made-up iCloud server comes with the code. It prints what to sign in with.
Only debug builds can use it.

```sh
cargo run -p henday-icloud --example server
```

Then, in another terminal:

```sh
CALENDAR_ICLOUD=http://127.0.0.1:8099 cargo run
```

### The Flatpak

The commands that build and install it are in the [README](../README.md#build-it-yourself).
They leave out `rofiles-fuse`, whose `fusermount` fails inside the builder on Ubuntu. It only
guards the builder's cache.

The Flatpak is built from this folder as it is, including changes that aren't
committed, and Skaera at the release `Cargo.toml` names. It builds offline, so run
this after `Cargo.lock` changes:

```sh
flatpak-sources
```

It's a tool of Skaera's. Install it with
`cargo install --git https://github.com/Mars7x/Skaera flatpak-sources`.

### Skaera

Henday uses a release of [Skaera](https://github.com/Mars7x/Skaera), its UI toolkit.
To move to a newer one, change the tag in `Cargo.toml`, twice, run `cargo check`, then
`flatpak-sources`.

To try a change to Skaera here before it's released, add this to the end of
`Cargo.toml`, with Skaera checked out beside this repository. Don't commit it, or the
`Cargo.lock` it changes:

```toml
[patch."https://github.com/Mars7x/Skaera"]
skaera = { path = "../skaera/crates/skaera" }
```

### Releasing

A pushed tag such as `v2026.12.27` builds both Flatpaks and the iPhone's `.ipa` on GitHub and
publishes them. Skaera's `tools/release-notes` writes the page, from the release's entry in
`CHANGELOG.md`: a first paragraph that sums it up, then `### Added`, `### Changed`,
`### Removed` and `### Fixed`, `### Moving to this release` and `### Known problems`.
Anything under another heading stays in the changelog. There's no release if the entry has
nothing new.

## How the code is organised

| Part | What it does |
| --- | --- |
| `crates/henday-core` | Events, repeats, time zones and the database. It has no window and no network. |
| `crates/henday-icloud` | Talks to iCloud, and reads and writes calendar files |
| `src/diary/` | The window and everything in it |
| `src/entries.rs` | Events as the window shows them, and their words |
| `src/settings.rs` | The choices in Settings |
| `src/keep.rs` | Saving, on a thread of its own. Nothing else touches the disk. |
| `src/online.rs` | Syncing, on another thread. Nothing else uses the network. |
| `src/secrets.rs` | The password, in the desktop's keyring or iOS's Keychain |
| `src/reminders.rs` | Alerts, as notifications. iOS is given them ahead of time |

Another online calendar would be a crate beside `henday-icloud`. The core
doesn't know which one an event came from.

## Times and repeats

- An event keeps its times by its own time zone's clock. It's worked out for
  your local time when it's shown.
- An all-day event is kept as dates, not as midnights.
- A repeat is kept as a rule in the standard calendar format (RFC 5545).
- Changing one event of a series keeps that one apart. Changing the later ones
  too ends the old series and starts a new one.

## Syncing with iCloud

Henday uses CalDAV, the standard way to share calendars, at
`caldav.icloud.com`. The password is sent only over HTTPS, and only to
addresses under `icloud.com`.

### Getting changes

1. Henday asks for each calendar's tag, a short mark that differs when
   something changed.
2. Where it differs, Henday asks for each event's tag, and fetches only the
   events that changed.
3. The events and how far the sync got are saved together, so a sync that's
   cut off carries on from there.

### Sending changes

1. A change shows at once, and is kept until it has been sent, even if Henday is
   closed.
2. To send it, Henday fetches the event as it is in iCloud and changes only the
   lines it needs to.
3. iCloud takes it only if nobody changed the event meanwhile. If somebody did,
   Henday starts again from their version.

### When both sides changed

| What happened | What's kept |
| --- | --- |
| Different parts of an event changed | Both changes |
| The same part changed | The change made in Henday |
| Deleted in iCloud, changed in Henday | It stays deleted, and Henday says so |
| Deleted in Henday, changed in iCloud | It stays, and Henday says so |

### When something goes wrong

- Offline, or if iCloud refuses, everything stays as it is here. Henday tries
  again after 20 seconds, then less and less often.
- If the password is no longer accepted, Henday asks for a new one.
- A deletion is sent only once it can no longer be undone.

## Saving

If a save fails, the change is held and tried again every five seconds, and the
sidebar says so. A database that can't be read is left untouched.
Closing the window queues a check after the last edit. If a sync or another
edit arrived in the meantime, the window waits for that write as well.

On Linux the database lock holder listens on a Unix datagram socket next to
the database. Another launch can pass it a calendar file's absolute path.
The window queues import previews behind any open editor or other preview.
If a socket can't be used, the database lock still prevents a second writer.

## Dependencies

| Crate | What it's for |
| --- | --- |
| Skaera | The window and its widgets |
| `jiff` | Dates and time zones |
| `oo7` | The keyring |
| `ashpd` | Notifications and files, through the desktop's portals |

Henday's own code has no `unsafe` Rust. SQLite and the encryption library are
written in C and built in.

## Known limits and workarounds

- Apple documents reading and writing events, but not managing calendars or
  answering invitations. Those follow the standards (RFC 4918 and RFC 6638), and
  have been tried only against the made-up server.
- Calendar changes retry once after a connection failure or temporary server error.
  Creating a calendar reuses the same path and checks for a lost reply first.
  These requests aren't queued across restarts.
- The Flatpak is built without `rofiles-fuse`, which fails on Ubuntu. It only
  protects the builder's cache.
