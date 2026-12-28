# Changelog

What changed in Henday, newest first.

## 2026.12.27

Dialogs, menus, switches and tabs move more calmly.

### Changed

- Dialogs, menus and switches settle with hardly any bounce. So does the highlight that
  slides between tabs.
- A tab's icon rocks only as the highlight runs into it, and as hard as that was going.

### Known problems

- Another program on your computer could cut Henday off from the desktop with a malformed
  message ([RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724)).

## 2026.12.26

### The window

- Dates put the month first: "Tuesday, December 22".
- The sidebar slides away as the window narrows, and back as it widens.
- The narrow window's page fades in over the wide one's, and back.
- Resizing the window no longer makes what's in it shake.
- Pages scroll more smoothly, and what's under the pointer lights up once they stop.
- The keyboard's focus ring hides after three seconds with no key pressed. The next key
  shows it again.
- The scroll bar is thinner and lighter, and squashes against its end as a page
  bounces.
- A menu too tall for the screen scrolls right to its edges, with the scroll bar
  showing.
- About Henday, in the main menu.
- A new app icon: a brown hen, its page showing today in red.
- The magnifying glass closes search as well as opening it.
- Every button says what it does, and its keys, when you rest the pointer on it.
- Search has no × in it. Escape empties it, and closing it no longer lights what's
  behind.
- The search bar drops into place without a bounce, and without shaking the page.
- Menus, dialogs, sheets and highlights move smoothly every time, even just after a
  pause.
- Menus and cards grow out of the pointer or the button that opens them.
- The chosen toggle or tab slides to the next one, and every highlight fades in and
  out.
- The accent keeps the hue you chose on your desktop. Yellow used to come out
  green.
- Highlights under the pointer are equally clear everywhere, quicker, and always
  rounded. What's chosen lights too.
- Dragging any button in the header moves the window, the menu's and Close too. Menus
  open as you let go.
- Everything that scrolls bounces at its ends, on a touchpad or a touchscreen.
- New icons, shared with Jellyfiche and Cubby.
- Closing Settings with Escape no longer lights the menu button.
- Nothing is blurred.
- Tooltips show for the pointer, not as you move with the keyboard.
- Settings and signing in to iCloud fade from one to the other, as pages do in
  the other apps.

### Keyboard and screen readers

- An arrow at the end of the sidebar no longer scrolls the page beside it.
- A page or sidebar that fits its window stays still under a swipe, where it bounced and
  hitched.
- In the small calendar, the focus ring is clear of the chosen day.
- Highlights fade in without a flash at the start.
- An item lights as the focus ring opens round it, not ahead of it.
- In Settings, the focus ring goes round a whole row, one with a switch too.
- The focus ring stands clear of its item, and is on the next one at once. A key with
  nowhere to go gives it a small nudge.
- Agenda starts on its first event, and every shortcut works there.
- Page Up and Page Down work in all three views, wherever you are on the page,
  and go as far as the arrow buttons do.
- Closing a dialog, a menu or an event puts you back where you opened it.
- Escape goes back one step at a time. When you connect iCloud from Settings, it
  goes back to Settings.
- In search, Enter or Down goes to the first event found, and Escape goes back to
  the search field.
- Alt+Left goes back to Month from a day you opened there, and Alt+Right goes to
  the day again.
- Hiding the sidebar while you're in it takes you to the events.
- Shortcuts do nothing to the page behind an open event or menu.
- An event that's deleted, declined or hidden no longer stays selected.
- Left and Right in Week keep to the same time from one week to the next.
- Keyboard shortcuts lists all of them.
- A screen reader can add an event from a day's heading in Week.
- Screen readers say when saving or syncing goes wrong, what's wrong with what
  you typed, and how many events a search found.
- Two calendars with the same name no longer get mixed up in menus.

### Events

- Quitting with an event unfinished no longer loses it. Henday offers to go on
  with it when you open it again.
- Henday opened again right after it closes waits for the last changes to be saved. It
  could open without them on a slow disk.
- Ctrl+Z goes back to an event you closed without saving.
- Pressing + opens the editor without putting an unnamed event in the week.

## 0.1.0, 2026-12-22

- The first version: month, week and agenda views, calendars on your computer
  and in iCloud, repeating events, time zones, alerts, invitations, search, and
  importing and exporting calendar files.
