<p align="center">
  <img src="data/icons/hicolor/scalable/apps/io.github.Mars7x.Henday.svg" width="128" alt="">
</p>

<h1 align="center">Henday</h1>

<p align="center">A calendar for GNOME, for iCloud and your own calendars.</p>

![Henday](docs/images/henday.png)

Henday shows your days as a month, a week or an agenda. It keeps calendars of
its own on your computer, and shows the ones in iCloud beside them. It works
offline, and fits a desktop, a laptop or a phone-sized screen.

Henday is written in Rust, on the [Skaera](https://github.com/Mars7x/skaera)
UI toolkit. It runs on Linux with Wayland, and comes only as a Flatpak.

## Install

You need only `flatpak` and `git`. Rust and everything else come from the
Flatpak SDK.

```sh
git clone https://github.com/Mars7x/Henday
cd Henday
scripts/install-flatpak.sh
flatpak run io.github.Mars7x.Henday
```

The script:

1. clones Skaera beside Henday (into `../skaera`) the first time;
2. installs Flathub's builder (`org.flatpak.Builder`) if it's missing;
3. builds the Flatpak and installs it for your user.

The first build downloads the SDK and takes a while. Run the script again to
update.

You need a Wayland session, a Vulkan driver, and a keyring (GNOME Keyring,
KWallet or the Secret portal) to remember your iCloud sign-in.

## Features

- **Month, week and agenda views.** Swipe or scroll from one to the next.
- **Adding an event:** press **+** or Ctrl+N, or click a time. Location, notes,
  an alert, a repeat or a time zone are added only when you want them.
- **Repeating events.** Change one, or it and all later ones.
- **Time zones.** An event keeps its own zone's time when the clocks change.
- **Invitations.** Those you haven't answered are outlined, and listed in the
  sidebar.
- **Alerts**, as notifications, while Henday is open.
- **Calendar files.** Import an `.ics` file, after seeing what's in it, or
  export a calendar to one.
- **Undo** for a few seconds after deleting or declining.
- **Phone layout.** In a narrow window, Henday works like a phone's calendar.

### Keyboard shortcuts

| Key | What it does |
| --- | --- |
| Ctrl+N | Add an event |
| Enter | Open an event |
| Ctrl+1, Ctrl+2, Ctrl+3 | Month, week, agenda |
| Ctrl+T | Today |
| Page Up, Page Down | The month or week before, or after |
| Ctrl+F | Search |
| F9 | Sidebar |
| Ctrl+Z | Undo deleting or declining |
| Ctrl+, | Settings |
| Ctrl+W, Ctrl+Q | Close the window, quit |

## iCloud

Connect in the main menu, under Settings, Sources. Henday asks for your Apple
Account and an **app-specific password**, not your usual one:

1. Turn on two-factor authentication for your Apple Account, if it isn't on.
2. Make the password at [account.apple.com](https://account.apple.com), under
   Sign-In and Security
   ([Apple's instructions](https://support.apple.com/en-us/102654)).
3. Paste it into Henday.

- **Syncing** happens when Henday opens and every five minutes after. What you
  change is sent as you go, and offline changes wait until they can be.
- **Your password** is kept in the desktop's keyring, and sent only to Apple.
- **Calendars** can be added, renamed and deleted in iCloud from the sidebar.
  This, and answering invitations, hasn't been tried with a real account yet.
- **Colours** you choose in Henday stay in Henday.

## Good to know

- **Your files:** everything Henday keeps is under
  `~/.var/app/io.github.Mars7x.Henday/`.
- **Permissions:** Henday can use the network, the screen and the graphics
  card. It asks the desktop for files, notifications and the keyring.
- **Hiding calendars:** untick one in the sidebar, or hide a whole group in
  Settings, Sources. Hidden groups still sync, but give no alerts.

## What it doesn't do yet

- **Events with guests:** you can answer an invitation, but not invite anybody,
  change such an event, or answer for just one of a series.
- **Accounts:** one iCloud account, and no other online calendars.
- **From iCloud:** no reminders or attachments, and only the first of an event's
  alerts. Changing that alert removes the others.
- **Repeats** that end after a number of times are shown, but can't be made.
  Those Henday can't follow can't be changed.
- **Alerts** come only while Henday is open.
- **Opening a file** while Henday is running opens a second window, which
  doesn't share changes with the first.
- **If saving fails**, Henday says so and keeps trying. Closing it before that
  works loses the change.

## How Henday is made

- [Engineering](docs/engineering.md): how to build and test it, how the code is
  split, and how syncing works.
- [Design audit](docs/design-audit.md) and [mockups](docs/mockups): what the
  interface was designed from.

## Licence

MIT or Apache 2.0, at your choice. See [LICENSE-MIT](LICENSE-MIT) and
[LICENSE-APACHE](LICENSE-APACHE). The icons inside the app are Lucide's, under
[their own licence](src/icons/LICENSE-Lucide.txt).
