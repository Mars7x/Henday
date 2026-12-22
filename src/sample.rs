//! A made-up December to look at, kept nowhere: `calendar --sample`.

use henday_core::{
    Alert, Answer, Book, Calendar, CalendarId, Colour, Details, Event, EventId, Guest, Repeat, When,
};
use skaera::widgets::calendar::{Date, DateTime};

/// When it is, in the sample.
pub const NOW: DateTime = DateTime::constant(2026, 12, 21, 16, 15, 0, 0);

pub fn book() -> Book {
    let mut book = Book::default();
    let calendars = [
        ("Home", 8),
        ("Work", 0),
        ("Family", 3),
        ("Training", 5),
        ("UK holidays", 9),
    ];
    for (name, accent) in calendars {
        book.calendars.push(Calendar {
            id: CalendarId(name.into()),
            name: name.into(),
            colour: Colour::Accent(accent),
            shown: true,
            read_only: name == "UK holidays",
            account: None,
            shared: false,
        });
    }
    let mut add = |calendar: &str, title: &str, when: When, place: &str| {
        book.events.push(Event {
            locked: false,
            guests: match title {
                "Team drinks" => asked(),
                _ => Vec::new(),
            },
            id: EventId(format!("{title} {}", when.start())),
            calendar: CalendarId(calendar.into()),
            details: Details {
                title: title.into(),
                when,
                place: place.into(),
                notes: String::new(),
                alert: None,
                tentative: false,
            },
            repeat: None,
            exceptions: Vec::new(),
        });
    };
    let date = |month: i8, day| Date::constant(if month == 1 { 2027 } else { 2026 }, month, day);
    let days = |first, last| When::AllDay { first, last };
    // On a day in December, from one time to another (hours, minutes).
    let at = |day: i8, from: (i8, i8), to: (i8, i8)| When::Timed {
        start: date(12, day).at(from.0, from.1, 0, 0),
        end: date(12, day).at(to.0, to.1, 0, 0),
        zone: None,
    };
    add("Work", "Stand-up", at(1, (9, 0), (9, 30)), "");
    add(
        "Work",
        "Offsite in Leeds",
        days(date(12, 8), date(12, 10)),
        "",
    );
    add(
        "Family",
        "Nadia visiting",
        days(date(12, 21), date(12, 23)),
        "",
    );
    add(
        "Work",
        "Office closed",
        days(date(12, 24), date(12, 24)),
        "",
    );
    add(
        "UK holidays",
        "Christmas Day",
        days(date(12, 25), date(12, 25)),
        "",
    );
    add(
        "UK holidays",
        "Boxing Day",
        days(date(12, 26), date(12, 26)),
        "",
    );
    add("Home", "Annual leave", days(date(12, 28), date(12, 31)), "");
    add(
        "UK holidays",
        "New Year’s Day",
        days(date(1, 1), date(1, 1)),
        "",
    );

    add("Work", "Hiring sync", at(2, (14, 0), (15, 0)), "");
    add("Training", "Swim", at(2, (12, 30), (13, 30)), "Lido");
    add("Home", "Haircut", at(4, (17, 0), (18, 0)), "");
    add("Home", "Parcel due", at(8, (11, 0), (12, 0)), "");
    add("Family", "Parents’ evening", at(10, (18, 0), (19, 0)), "");
    add("Training", "Long run", at(12, (10, 0), (12, 0)), "Canal");
    add("Work", "Demo day", at(15, (15, 0), (16, 0)), "");
    add("Work", "Retro", at(18, (16, 0), (17, 0)), "");
    add("Home", "Cinema", at(18, (20, 0), (22, 0)), "");
    add("Family", "Tree shopping", at(19, (11, 0), (12, 0)), "");

    add(
        "Work",
        "Roadmap review",
        at(21, (10, 0), (11, 30)),
        "Room 1",
    );
    add("Home", "Call the dentist", at(21, (10, 30), (11, 0)), "");
    add("Work", "1:1 with Priya", at(21, (11, 0), (12, 0)), "Room 2");
    add(
        "Family",
        "Lunch with Nadia",
        at(21, (13, 0), (14, 0)),
        "Towpath",
    );
    add(
        "Training",
        "Climbing",
        at(21, (17, 30), (18, 30)),
        "The Arch",
    );
    add(
        "Work",
        "Design critique",
        at(22, (9, 30), (11, 30)),
        "Studio",
    );
    add("Work", "Release check", at(22, (10, 0), (11, 0)), "Online");
    add(
        "Home",
        "Boiler service",
        at(22, (10, 30), (12, 0)),
        "Kitchen",
    );
    add("Work", "Planning 2027", at(22, (14, 0), (15, 0)), "Room 4");
    add("Family", "Food shop", at(23, (15, 0), (16, 30)), "");
    add("Work", "Team drinks", at(23, (16, 0), (18, 0)), "The Eagle");
    add(
        "Family",
        "Collect the turkey",
        at(24, (11, 0), (12, 0)),
        "Market",
    );
    add(
        "Family",
        "Carol service",
        at(24, (18, 0), (19, 30)),
        "St Mark’s",
    );
    add(
        "Family",
        "Christmas lunch",
        at(25, (13, 0), (16, 0)),
        "Mum’s",
    );
    add(
        "Home",
        "Film at the Rio",
        at(27, (15, 0), (16, 30)),
        "Screen 1",
    );
    add("Home", "Optician", at(29, (10, 30), (11, 0)), "");
    add("Family", "New Year’s Eve", at(31, (20, 0), (23, 59)), "");

    for event in &mut book.events {
        let rule = match event.details.title.as_str() {
            "Stand-up" => "FREQ=WEEKLY;BYDAY=MO,TU,WE;UNTIL=20261223",
            "Swim" => "FREQ=WEEKLY;UNTIL=20261223",
            "Long run" => "FREQ=WEEKLY;INTERVAL=2",
            "Design critique" => {
                event.details.notes =
                    "Bring the two booking flows. Sam presents first, then open discussion.".into();
                event.details.alert = Some(Alert { minutes_before: 10 });
                continue;
            }
            _ => continue,
        };
        event.repeat = Repeat::new(rule).ok();
    }
    book
}
/// Who Priya has asked for drinks: the reader's yet to answer.
fn asked() -> Vec<Guest> {
    let guest = |name: &str, answer, me| Guest {
        name: name.into(),
        address: format!("{}@example.com", name.to_lowercase().replace(' ', ".")),
        answer,
        organiser: name == "Priya Shah",
        me,
    };
    vec![
        guest("Priya Shah", Answer::Going, false),
        guest("Me", Answer::None, true),
        guest("Tom Okafor", Answer::Maybe, false),
        guest("Lena Fischer", Answer::Going, false),
    ]
}
