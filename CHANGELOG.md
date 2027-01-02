# Changelog

What changed in Henday, newest first.

## 2027.1.2

### Changed

- Event cards, sheets and the agenda now share time formatting. The calendar colour chooser uses the popover’s spacing.

- The event preview follows your clock format and keeps short events visible. Event editing and account actions now share Skaera controls.
- Menus and floating actions use solid backgrounds. Floating view tabs keep their blur.

### Fixed

- The highlight on a notification’s close button now follows the circular countdown.

## 2027.1.1

### Changed

- Menus open beside their buttons on both phones and desktops. The button stays visible while the menu is open.

## 2026.12.31

### Fixed

- Keyboard focus no longer lingers over a dialog as it opens.
- Links keep the arrow cursor. Scrolling during a page transition puts the moving picture back in its scroll area.
- A finger sliding a control in one window no longer blocks swiping in another.

## 2026.12.30

### Changed

- Settings tabs sit in the title bar on desktop and stay at the bottom on phones.

### Fixed

- Header buttons keep desktop-sized mouse highlights in narrow windows.
- Switching back to a view with vector artwork reuses drawing textures.
- Full-window dialogs no longer leave a gap around the edges when the desktop draws the window frame.
- Toolbar highlights keep the same rounded corners when the window narrows or a button is pressed.
- Settings cards slide between tabs without cutting off controls at their resting edges.
- Dragging across a row or tile and back no longer opens it when you let go.
- Switching back to a tab quickly keeps rows and tiles moving individually.
- On iPhone, Search can start moving while the keyboard opens. Closing it avoids repeated changes to the calendar's height.
- In Days, hour labels continue below the floating tabs without a dark strip cutting them off.

## 2026.12.29

### Added

- On an iPhone, buttons, tabs, days, switches, sliders and wheels are felt as you use them
- About has What’s new, and a way to report a problem

### Changed

- At phone width the top buttons sit directly on the page and light up when pressed. Menus pick up colour from the page. Switches stretch as they slide.
- System details in About includes the Skaera version when you view or copy it.
- On iPhone, Search starts moving with the keyboard.
- Closing Search at phone width no longer makes the calendar jump in height.
- At narrow widths, menus stay clear of Close and labels appear in sequence as the menu grows.
- Switching tabs brings rows and tiles into view in a short sequence, with each heading beside its group.
- Header shadows fade smoothly. Floating pills sit directly on the content without shading the page.
- At phone width the menu grows from its button and folds back into it.

- Floating tabs pick up a little colour from the page. The highlight stays translucent as the pointer moves over the tabs.

- The pages of Settings slide past each other as you change tabs
- A pill with one button in it, such as Today, darkens and shrinks whole. Pushed past an
  edge, a pill stretches and springs back.
- An event’s sheet on a phone has no Close button, as no other sheet does: swipe it down

### Fixed

- Location and Notes scroll into view above the iPhone keyboard. Typing can show up sooner.
- The faintest dates at either end of a wheel are no longer cut off.

- On a touchscreen the scrollbar widens as soon as you touch it. You can drag it
  straight away, with one pulse when you take hold.

- The small calendar in the sidebar finishes turning when you swipe into another month
- Two windows can no longer write over each other’s calendars. Opening a calendar file on Linux brings it to the window you have open.
- Henday waits for your last changes to be saved before closing. If it can’t save, it stays open, keeps the offer to continue a draft and tries again.
- Changing or removing an alert in iCloud leaves the event’s other alerts in place
- If the connection breaks while adding, renaming or deleting an iCloud calendar, Henday tries once more
- A calendar file can no longer stop Henday or its syncing with an event of endless length, parts nested thousands deep, or a rule that repeats every second since long ago
- A series whose rule ends before it starts shows its first day. It showed nowhere.
- A series that ended before 2000 repeats. It was read as one event.
- One iCloud calendar that can’t be read no longer keeps the others from syncing
- Signing in again with another address still works after Henday is opened again
- The password leaves the sign-in form once you’re signed in
- After the computer sleeps, only reminders from the last ten minutes show, not all that were missed
- Your calendar’s folder can be read by you alone
- Search opens and closes smoothly
- The number of a day no longer blinks as you swipe to another
- Tapping between tabs quickly shows one highlight, not several
- Settings has a scrollbar where it’s longer than the window
- The count of invitations is grey like any other, and in line with the calendars
- Going back to the tab just left always slides the highlight there. It could jump.
- The scrollbar stops above the pill at the foot of a phone. It faded away under it.

## 2026.12.28

Henday runs on iPhones too, and is much better by touch.

### Added

- Henday for iPhones, as an `.ipa` you sign yourself. It isn’t in the App Store.
- On a phone, times are turned to with wheels. Press a month’s name to turn to a far-off
  month and year.
- A new event can be added from a phone’s sheet

### Changed

- Days and times open under what they change, and the sheet makes room
- On a phone the views float over the page in a pill, with Today in one of its own, and the
  header’s buttons share another
- A whole month fits on a phone, with up to three events a day
- The months stay where you leave them
- Swiping past several days at once is easier
- Another view grows or fades in, and an event that moves glides to its new time
- Search lists what’s coming first. Choosing a view or Today leaves the search.
- A new app icon: a white hen in the shape of a 2, on a chestnut calendar page

### Fixed

- A long calendar name or repeat fits a phone’s width
- The sidebar scrolls to its end on a phone on its side

### Known problems

- VoiceOver can’t read Henday on an iPhone yet.
- Another program on your computer could cut Henday off from the desktop with a malformed
  message ([RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724)).

## 2026.12.27

The first release: your iCloud calendars and ones kept on your computer, side by side, on a
desktop, a laptop or a phone-sized screen.

- Month, week and agenda views
- iCloud calendars you can read and change
- Calendars of your own, with no account needed
- Works offline, and sends your changes when you’re back online
- Repeating events, where you can change one or all the later ones
- Time zones, for events somewhere else
- Alerts, as notifications
- Invitations you can accept or decline
- Search by title, place or notes
- Importing and exporting calendar files (`.ics`)
- Light and dark styles and an accent colour that follow the desktop
- Works by touch, touchpad, mouse or keyboard, and with a screen reader
- Flatpaks for Intel, AMD and 64-bit ARM computers

### Known problems

- Another program on your computer could cut Henday off from the desktop with a malformed
  message ([RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724)).
