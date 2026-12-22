//! What a time zone means, as iCalendar has files say it (`VTIMEZONE`).

use jiff::civil::{DateTime, Weekday};
use jiff::tz::{Offset, TimeZone};

/// How many changes of the clocks are written out where they keep to no
/// yearly rule: twenty years of them.
const CHANGES: usize = 40;

/// A change of the clocks.
struct Turn {
    /// When, by the clock before it.
    at: DateTime,
    from: Offset,
    to: Offset,
    summer: bool,
    name: String,
}

impl Turn {
    /// The day of the year it's on: which weekday of the month, counted from
    /// its start and, if it's the last, as that.
    fn day(&self) -> (i8, Weekday, i8, bool) {
        let date = self.at.date();
        let last = date.day() + 7 > date.days_in_month();
        (date.month(), date.weekday(), (date.day() - 1) / 7 + 1, last)
    }
}

/// The zone called `name`, from around `from` on.
pub fn describe(name: &str, from: DateTime) -> Option<String> {
    let zone = TimeZone::get(name).ok()?;
    let start = from.to_zoned_datetime(zone.clone()).ok()?.timestamp();
    let mut turns = Vec::new();
    // The two before it, for what the clocks say as it starts.
    let mut before: Vec<_> = zone.preceding(start).take(2).collect();
    before.reverse();
    for turn in before
        .into_iter()
        .chain(zone.following(start).take(CHANGES))
    {
        let at = turn.timestamp();
        let from = zone.to_offset(at.checked_sub(jiff::SignedDuration::from_secs(1)).ok()?);
        turns.push(Turn {
            at: from.to_datetime(at),
            from,
            to: turn.offset(),
            summer: turn.dst().is_dst(),
            name: turn.abbreviation().to_owned(),
        });
    }
    let mut lines = format!("BEGIN:VTIMEZONE\nTZID:{name}\n");
    let mut part = |turn: &Turn, rule: &str| {
        let kind = if turn.summer { "DAYLIGHT" } else { "STANDARD" };
        lines += &format!(
            "BEGIN:{kind}\nDTSTART:{}\nTZOFFSETFROM:{}\nTZOFFSETTO:{}\nTZNAME:{}\n{rule}END:{kind}\n",
            turn.at.strftime("%Y%m%dT%H%M%S"),
            offset(turn.from),
            offset(turn.to),
            turn.name,
        );
    };
    let yearly = |turns: &[&Turn]| {
        let (month, weekday, count, _) = turns.first()?.day();
        let same = |turn: &&&Turn| {
            let (first, day) = (turns[0], turn.day());
            (day.0, day.1) == (month, weekday)
                && turn.at.time() == first.at.time()
                && (turn.from, turn.to, turn.summer) == (first.from, first.to, first.summer)
        };
        if turns.iter().filter(same).count() != turns.len() {
            return None;
        }
        let count = match turns.iter().all(|turn| turn.day().3) {
            true => -1,
            false if turns.iter().all(|turn| turn.day().2 == count) => count,
            false => return None,
        };
        let day = &weekday_name(weekday);
        Some(format!(
            "RRULE:FREQ=YEARLY;BYMONTH={month};BYDAY={count}{day}\n"
        ))
    };
    let each = |first: usize| turns.iter().skip(first).step_by(2).collect::<Vec<_>>();
    let (one, other) = (each(0), each(1));
    if turns.len() == CHANGES + 2
        && let (Some(first), Some(second)) = (yearly(&one), yearly(&other))
    {
        part(one[0], &first);
        part(other[0], &second);
    } else {
        // Where they've never changed, or haven't yet.
        let now = zone.to_offset(start);
        if turns.first().is_none_or(|turn| turn.at > from) {
            let always = Turn {
                at: DateTime::constant(1970, 1, 1, 0, 0, 0, 0),
                from: now,
                to: now,
                summer: false,
                name: name.rsplit('/').next().unwrap_or(name).to_owned(),
            };
            part(&always, "");
        }
        turns.iter().for_each(|turn| part(turn, ""));
    }
    lines += "END:VTIMEZONE\n";
    Some(lines)
}

fn weekday_name(day: Weekday) -> &'static str {
    match day {
        Weekday::Monday => "MO",
        Weekday::Tuesday => "TU",
        Weekday::Wednesday => "WE",
        Weekday::Thursday => "TH",
        Weekday::Friday => "FR",
        Weekday::Saturday => "SA",
        Weekday::Sunday => "SU",
    }
}

/// As `+0100`, with seconds where there are any.
fn offset(offset: Offset) -> String {
    let seconds = offset.seconds();
    let sign = if seconds < 0 { '-' } else { '+' };
    let all = seconds.abs();
    let (hours, minutes, seconds) = (all / 3600, all / 60 % 60, all % 60);
    match seconds {
        0 => format!("{sign}{hours:02}{minutes:02}"),
        _ => format!("{sign}{hours:02}{minutes:02}{seconds:02}"),
    }
}
