<p align="center">
  <img src="data/icons/hicolor/scalable/apps/io.github.Mars7x.Henday.svg" width="128" height="128" alt="">
</p>

<h1 align="center">Henday</h1>

<p align="center">A calendar for Linux and iPhones.</p>

![Henday showing a week of events](docs/images/henday.png)

Henday shows your iCloud calendars and ones kept on your computer or phone, side by
side. It fits a desktop, a laptop or a phone.

Henday is written in Rust with the [Skaera](https://github.com/Mars7x/Skaera)
toolkit, and runs on Linux with Wayland and on iPhones.

## Features

- Month, week and agenda views
- iCloud calendars you can read and change
- Calendars of your own, with no account needed
- Works offline, and sends your changes when you're back online
- Repeating events, where you can change one or all the later ones
- Time zones, for events somewhere else
- Alerts, as notifications
- Invitations you can accept or decline
- Search by title, place or notes
- Importing and exporting calendar files (`.ics`)

## Install

### On Linux

You need:

- a Wayland desktop
- a graphics card with a Vulkan driver
- `flatpak`
- a keyring, such as GNOME Keyring or KWallet, to remember your iCloud sign-in

Then download the file for your computer from the
[latest release](https://github.com/Mars7x/Henday/releases/latest) and open it:

- `henday-x86_64.flatpak` for most PCs (Intel and AMD)
- `henday-aarch64.flatpak` for 64-bit ARM computers

To update, do the same with the new release.

### On an iPhone

Henday isn't in the App Store. The latest release has `Henday.ipa`, for iOS 15 or later,
which isn't signed. Install it with something that signs it with your own Apple account,
such as [iloader](https://github.com/nab138/iloader). With a free account it has to be
installed again every 7 days.

### Build it yourself

You also need `git`. Get Flathub's builder and the code:

```sh
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install --user flathub org.flatpak.Builder
git clone https://github.com/Mars7x/Henday
cd Henday
```

Then build Henday and add it to your app grid, for your user only:

```sh
flatpak run org.flatpak.Builder --user --install --force-clean --disable-rofiles-fuse \
  --state-dir=target/flatpak-state --install-deps-from=flathub \
  target/flatpak-build packaging/flatpak/io.github.Mars7x.Henday.yml
```

The first time, it also downloads the rest of the build tools, so it takes a while. To
update, run `git pull`, then build it again.

To uninstall:

```sh
flatpak uninstall io.github.Mars7x.Henday
```

## Good to know

- iCloud needs an app-specific password, not your usual one.
  [Using Henday](docs/usage.md#connect-icloud) shows how to make one.
- On a computer, alerts come only while Henday is open. An iPhone gives them by itself.
- Everything is kept in `~/.var/app/io.github.Mars7x.Henday/`, or in the app on an iPhone.
- Henday isn't on Flathub yet.

## Documentation

- [Using Henday](docs/usage.md): the user guide, with every keyboard shortcut
- [Design](docs/design.md): how Henday looks and behaves
- [Engineering](docs/engineering.md): how to build, test and change it
- [Changelog](CHANGELOG.md): what changed, newest first

## Licence

MIT or Apache 2.0, at your choice. See [LICENSE-MIT](LICENSE-MIT) and
[LICENSE-APACHE](LICENSE-APACHE). Henday's icons are Skaera's, based on
Lucide's (ISC).
