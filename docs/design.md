# Design

How Henday looks and behaves. It follows Skaera's
[design guidelines](https://github.com/Mars7x/Skaera/blob/main/docs/hig.md), and
this page lists only the choices that are Henday's own.

## Principles

- One way to do each thing. A second button for the same job isn't added.
- Events come first. Buttons, lines and labels stay quiet.
- Every part is one of Skaera's widgets. If one is missing, it's added to
  Skaera, so other apps can use it too.
- A change to the interface is drawn as a few mockups first, and one is chosen.

## The window

- The header has the month, the views, Search and Add event.
- The foot has Today, with the way back and on beside it.
- The sidebar lists calendars in groups: on this computer, and iCloud. Its foot
  says when things were last saved or synced, and what's wrong if they weren't.
- The main menu ends with Keyboard shortcuts, About Henday, then Settings.

In a narrow window the sidebar covers the page, the views move to the foot, and
the week becomes a strip of days over two days' hours.

## Views

- Month and week go on without end, by scrolling or swiping.
- Words that don't fit fade out at the end. They aren't cut with dots.
- An event that overlaps another is set in over it, clear of its title.
- An all-day event is a bar across the days it covers.
- An invitation that isn't answered is an outline. A filled event is one you're
  going to, or your own.
- The agenda has a heading for each day, and its events on a card.

## Adding and changing events

- The editor starts with a title, a calendar and times. Location, notes, alert,
  repeat and time zone are added only when wanted.
- Clicking an event shows its details beside it. In a narrow window they're a
  sheet from the foot.
- Deleting an event can be undone, so it isn't asked about. Deleting one of a
  series, or a whole calendar, is asked about first.

## Colour

- Red means today, and nothing else in the calendar.
- A calendar's colour marks its events and its tick in the sidebar. Its name is
  always given in the event's details, so colour is never the only clue.
- Colours from iCloud are matched to the nearest of Skaera's, so they stay
  readable in light and dark.

## Type and words

- Labels never end in dots.
- Problems are said in plain words, with what happens next: "Offline, 2 changes
  waiting".
- Times follow the 24-hour or 12-hour choice in Settings everywhere.

## Motion

- Views follow the fingers and settle on a whole day, week or month.
- Everything else moves as Skaera's widgets do, with its times. Going between
  Settings and signing in fades, as a page does.

## Keyboard and touch

- Everything works from the keyboard, without the F keys.
- The window opens with the keyboard on the events: the day in Month and Week,
  and the first event in Agenda.
- Page Up and Page Down do what the buttons beside the title do.
- Home and End go to the ends of the week in Month, and to the day's first and
  last event in Week.
- A day opened from Month can be gone back from, with Alt+Left or Escape.
- Sheets close with a swipe down.

## Accessibility

- Screen readers hear each event with its title, time and calendar.
- Saving and syncing are announced only when they go wrong. Henday syncs every
  five minutes, and saying so each time would be noise.
- A search says how many events it found.
- Colour is never the only clue to which calendar an event is in.
- Text grows with the desktop's large text setting, and animations stop with
  its reduced motion setting.

## Calendar content and shared controls

The coloured bar in `src/diary/page.rs` and the miniature timetable in
`src/diary/cards.rs` are calendar content. They identify a calendar or
show the duration of an event. Keep them passive. The surrounding ActionRow
or event card handles interaction. Use the calendar clock and WeekView
minimum displayed duration even in the miniature timetable. Move this
drawing into Skaera if a second application needs an event preview.

The two-day layout below 700 points and the persistent sidebar from 940
points are calendar layout decisions. Settings and About follow Skaera’s
sheet breakpoint. Both draft presentations use the same fields, labels,
validation and save command. The desktop popover keeps its title and
action in place around a bounded ScrolledWindow.

`tests/ui_boundaries.rs` checks for direct painting, control hover, raw
mouse presses, scrolling and pointing-hand cursors in the diary.

### Event details and compact controls

The event card and sheet use the same dates, hours, time zone, recurrence,
alert and editing permission. The agenda uses the same clock formatter and
can split start and end across two lines. Keep multi-day dates together so
the time range is unambiguous on either surface.

Use Skaera's compact label spacing for adjacent editor choices. Weekdays
divide the available width evenly and keep the small button's own corners.
A colour chooser in a popover inherits the popover's padding. In a settings
group it retains the normal row insets.

Calendar navigation stays together on the desktop footer because Today and
date movement act on the visible calendar. The calendar list keeps its
secondary menu visible on touch, while focused and while open. Both controls
use Skaera for activation and feedback.
