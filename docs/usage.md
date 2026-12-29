# Using Henday

How to use Henday, from adding an event to connecting iCloud.

- [Getting started](#getting-started)
- [The window](#the-window)
- [Events](#events)
- [Calendars](#calendars)
- [Connect iCloud](#connect-icloud)
- [Invitations](#invitations)
- [Calendar files](#calendar-files)
- [Settings](#settings)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [Touch](#touch)
- [Files and privacy](#files-and-privacy)
- [Known limits](#known-limits)

## Getting started

You can use Henday straight away, with no account. Press + at the top, or click
a time in the week, to add your first event. To see your iCloud calendars too,
[connect iCloud](#connect-icloud).

## The window

There are three views. Pick one at the top of the window.

| View | What it shows |
| --- | --- |
| Month | Whole weeks, with a line for each event |
| Week | Seven days, with events at their times |
| Agenda | A list of what's coming up in the next month |

Scroll or swipe to go on to other days. The arrows at the foot of the window go
one month or week at a time, and Today brings you back.

The sidebar lists your calendars. In a narrow window it's behind the button at
the top left, and the week view shows two days at a time.

The magnifying glass searches the titles, places and notes of your events.

## Events

### Add an event

1. Press + or Ctrl+N, or click a time in the week.
2. Write a title and choose the day and times.
3. Add a location, notes, an alert, a repeat or a time zone if you want them.
4. Press Add.

### Change or delete an event

Click an event to see its details, then press Edit or Delete. After deleting,
you can undo for a few seconds, with the button that appears or with Ctrl+Z.

### Unfinished events

If you close an event before saving it, a message offers Continue for a few
seconds. Ctrl+Z does the same. If you quit Henday with an event unfinished, it
offers to continue when you open it again.

### Repeating events

An event can repeat every day, week, month or year, or in a way you choose under
Custom. When you change or delete one, Henday asks whether you mean only that
one, or that one and all the later ones.

### Time zones

An event keeps the time of its own time zone. A call at 09:00 in Paris is shown
at your local time, and stays at 09:00 in Paris when the clocks change.

### Alerts

An alert is a notification. On a computer, alerts come only while Henday is open. An iPhone
gives them by itself.

## Calendars

- Tick or untick a calendar in the sidebar to show or hide it.
- Press + beside a group to add a calendar to it.
- Press the button beside a calendar to change its colour, export it, or, if
  it's yours, rename or delete it.

Colours you choose stay in Henday. They don't change in iCloud.

## Connect iCloud

Henday needs an app-specific password. This is a password Apple makes for one
app, so you never give Henday your usual one.

1. Turn on two-factor authentication for your Apple Account, if it isn't on.
2. Go to [account.apple.com](https://account.apple.com). Under Sign-In and
   Security, choose App-Specific Passwords, and make one.
   [Apple's instructions](https://support.apple.com/en-us/102654) show each
   step.
3. In Henday, open the main menu, then Settings, Sources, and press Connect.
4. Enter your Apple Account and the new password.

Henday syncs when it opens and every five minutes after. Your changes are sent
as you make them. If you're offline, they wait and are sent later.

If you change your Apple Account password, Apple cancels every app-specific
password. Henday then asks you to sign in again with a new one.

To stop using iCloud in Henday, press Disconnect in the same place. Your
calendars stay in iCloud.

## Invitations

Events you're invited to are outlined until you answer. The sidebar shows how
many are waiting. Open one and choose Accept, Maybe or Decline.

## Calendar files

On Linux you can open a calendar file from another app while Henday is running.
Henday waits until you finish editing before showing the import preview.

- To import an `.ics` file, open the main menu and choose Import a file. Henday
  shows what's in it, and you choose the calendar it goes in.
- To export a calendar, press the button beside it in the sidebar, then Export.

## Settings

Settings is at the end of the main menu.

| Setting | What it does |
| --- | --- |
| Open on | The view Henday starts with |
| Week starts on | Monday, Saturday or Sunday |
| Time | 24-hour or 12-hour times |
| New events | The calendar, length and alert a new event starts with |
| Sources | Connects iCloud, and hides whole groups of calendars |

A hidden group still syncs, but gives no alerts.

## Keyboard shortcuts

These work anywhere in the window. They do nothing to the page while a dialog, a
menu or an event is open over it.

| Keys | What they do |
| --- | --- |
| Ctrl+N | Add an event |
| Ctrl+Z | Undo deleting or declining, or go on with an event you left |
| Ctrl+1 | Month |
| Ctrl+2 | Week |
| Ctrl+3 | Agenda |
| Ctrl+T | Today |
| Page Up | The month or week before |
| Page Down | The month or week after |
| Alt+Left | Back to Month, from a day you opened there |
| Alt+Right | On to that day again |
| Ctrl+F | Search, or close it from its field |
| Ctrl+B | Show or hide the sidebar |
| Ctrl+, | Settings |
| Ctrl+? | Keyboard shortcuts |
| Tab, Shift+Tab | The next or previous part of the window |
| Escape | Close what's open, or go back one step |
| Ctrl+W | Close the window |
| Ctrl+Q | Quit |

In the sidebar, Page Up and Page Down move only its small month or its list.

The arrow keys move within a part of the window. Enter or Space opens an event.
In an event's notes, Enter starts a new line and Ctrl+Enter saves.

| Keys | In Month | In Week |
| --- | --- | --- |
| Left, Right | The day before or after | The day before or after, at about the same time |
| Up, Down | The week before or after, or through a day's events | Through a day's events |
| Home, End | The start or end of the week | The day's first or last event |
| Shift+Page Up, Shift+Page Down | The year before or after | |
| Enter on a day | Into its events, or opens its week if it has none | Adds an event |
| Escape on an event | Back to its day | Back to its day |

In search, Enter or Down goes to the first event found. Escape goes back to the
field, then empties it, then closes the search.

## Touch

Swipe sideways in the week to go to other days, and up or down to other hours.
Swipe a sheet down to close it.

## Files and privacy

- Everything Henday keeps is in `~/.var/app/io.github.Mars7x.Henday/`, or in the app on an
  iPhone.
- Your iCloud password is kept in your desktop's keyring, or the iPhone's Keychain, and sent
  only to Apple.
- On a computer Henday can use the network, the screen and the graphics card. It asks your
  desktop for files, notifications and the keyring.

## Known limits

- iCloud is the only online calendar, with one account.
- You can answer an invitation, but not invite people or change an event that
  has guests. You can't answer for one event of a series.
- Reminders and attachments in iCloud aren't shown.
- Only the alert closest to the event is shown. Editing it keeps any others in iCloud.
- You can't make a repeat that ends after a number of times, though one made
  elsewhere is shown.
- Some unusual repeats can be seen but not changed.
- If a change can't be saved, Henday stays open and keeps trying. Forcing it to
  quit before the save succeeds can lose the change.
- Adding, renaming and deleting iCloud calendars, and answering invitations,
  haven't been tried with a real Apple account.
