//! How an event repeats: an RFC 5545 rule, kept as written so that one from
//! elsewhere goes back as it came. The `rrule` crate works out what it means.
//!
//! The rule is followed by the event's own clock, not in UTC: nine every
//! Monday stays nine when the clocks change. So the crate is only ever given
//! wall-clock times, dressed as UTC, and zones are left to `jiff`.

use jiff::ToSpan;
use jiff::civil::{Date, DateTime, Time, Weekday};
use jiff::tz::TimeZone;
use rrule::{RRule, RRuleSet, Tz, Unvalidated};
use serde::{Deserialize, Serialize};

/// The most of a series that's worked out at once.
const MOST: u16 = 20_000;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("“{rule}” isn’t a repeat rule: {why}")]
pub struct RepeatError {
    pub rule: String,
    pub why: String,
}

/// How often the plain rules repeat: those there's a choice of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Often {
    Daily,
    Weekly,
    Fortnightly,
    Monthly,
    Yearly,
}

impl Often {
    pub const ALL: [Often; 5] = [
        Often::Daily,
        Often::Weekly,
        Often::Fortnightly,
        Often::Monthly,
        Often::Yearly,
    ];

    fn rule(self) -> &'static str {
        match self {
            Often::Daily => "FREQ=DAILY",
            Often::Weekly => "FREQ=WEEKLY",
            Often::Fortnightly => "FREQ=WEEKLY;INTERVAL=2",
            Often::Monthly => "FREQ=MONTHLY",
            Often::Yearly => "FREQ=YEARLY",
        }
    }
}

/// What a repeat counts in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Day,
    Week,
    Month,
    Year,
}

impl Unit {
    pub const ALL: [Unit; 4] = [Unit::Day, Unit::Week, Unit::Month, Unit::Year];

    fn rule(self) -> &'static str {
        match self {
            Unit::Day => "DAILY",
            Unit::Week => "WEEKLY",
            Unit::Month => "MONTHLY",
            Unit::Year => "YEARLY",
        }
    }
}

/// Which day of its month a monthly repeat is on, going by its first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonthDay {
    /// The 25th.
    Date,
    /// The fourth Friday.
    Nth,
    /// The last Friday.
    Last,
}

impl MonthDay {
    /// Those that `date` can be said to be. A fifth Friday is only a last
    /// one: most months have none.
    pub fn of(date: Date) -> Vec<MonthDay> {
        let mut all = vec![MonthDay::Date];
        all.extend((nth(date) < 5).then_some(MonthDay::Nth));
        all.extend(is_last(date).then_some(MonthDay::Last));
        all
    }
}

/// Which of its weekday in the month a day is, from 1.
pub fn nth(date: Date) -> i8 {
    (date.day() - 1) / 7 + 1
}

fn is_last(date: Date) -> bool {
    date.day() + 7 > date.days_in_month()
}

/// A repeat put together by hand. Its days are told from the first event's,
/// so it's always one of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Custom {
    pub every: u32,
    pub unit: Unit,
    /// By the week, the days it's on, from Monday.
    pub days: Vec<Weekday>,
    /// By the month, which day of it.
    pub on: MonthDay,
    /// What a week is, where it's not every one.
    pub week_starts: Weekday,
}

const DAYS: [(Weekday, &str); 7] = [
    (Weekday::Monday, "MO"),
    (Weekday::Tuesday, "TU"),
    (Weekday::Wednesday, "WE"),
    (Weekday::Thursday, "TH"),
    (Weekday::Friday, "FR"),
    (Weekday::Saturday, "SA"),
    (Weekday::Sunday, "SU"),
];

fn day_rule(day: Weekday) -> &'static str {
    DAYS[day.to_monday_zero_offset() as usize].1
}

fn day_of(rule: &str) -> Option<Weekday> {
    let found = DAYS.iter().find(|(_, name)| *name == rule);
    found.map(|(day, _)| *day)
}

impl Custom {
    /// Every week on `start`'s day, to begin with.
    pub fn new(start: Date, week_starts: Weekday) -> Custom {
        Custom {
            every: 1,
            unit: Unit::Week,
            days: vec![start.weekday()],
            on: MonthDay::Date,
            week_starts,
        }
    }

    /// Has it be on `day` of the week, or not. It's always on one.
    pub fn set_day(&mut self, day: Weekday, on: bool) {
        if !on && self.days == [day] {
            return;
        }
        self.days.retain(|other| *other != day);
        if on {
            self.days.push(day);
        }
        self.days.sort_by_key(|day| day.to_monday_zero_offset());
    }

    /// Goes by a first event on `to`, where it was on `from`.
    pub fn follow(&mut self, from: Date, to: Date) {
        if !self.days.contains(&to.weekday()) {
            self.days.retain(|day| *day != from.weekday());
            self.set_day(to.weekday(), true);
        }
        if !MonthDay::of(to).contains(&self.on) {
            self.on = match self.on {
                MonthDay::Nth => MonthDay::Last,
                _ => MonthDay::Nth,
            };
        }
    }

    /// The first day from `date` that it's on by the week.
    pub fn next_day(&self, date: Date) -> Date {
        let days = (0..7).map(|on| date.saturating_add(on.days()));
        let mut days = days.filter(|day| self.days.contains(&day.weekday()));
        days.next().unwrap_or(date)
    }
}

/// An RFC 5545 rule (`FREQ=WEEKLY;BYDAY=MO`). Its `UNTIL` may be a day, or a
/// time by the event's own clock, or as elsewhere one in UTC (`Z`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Repeat(String);

impl TryFrom<String> for Repeat {
    type Error = RepeatError;

    fn try_from(rule: String) -> Result<Self, RepeatError> {
        Repeat::new(&rule)
    }
}

impl From<Repeat> for String {
    fn from(repeat: Repeat) -> String {
        repeat.0
    }
}

impl Repeat {
    /// `rule`, if it is one.
    pub fn new(rule: &str) -> Result<Self, RepeatError> {
        let rule = rule.trim();
        let repeat = Repeat(rule.strip_prefix("RRULE:").unwrap_or(rule).to_uppercase());
        // Any start will do to find out. Not its end, though, which may be
        // before this start: that's only read.
        let start = Date::constant(2000, 1, 1).at(0, 0, 0, 0);
        repeat.without("UNTIL").set(start, &TimeZone::UTC)?;
        if let Some(until) = repeat.until()
            && until_by_clock(until, &TimeZone::UTC).is_none()
        {
            return Err(RepeatError {
                why: format!("“{until}” isn’t a day or a time"),
                rule: repeat.0,
            });
        }
        Ok(repeat)
    }

    /// A plain rule, to `until` and that day too.
    pub fn often(often: Often, until: Option<Date>) -> Self {
        let rule = Repeat(often.rule().to_owned());
        match until {
            Some(day) => rule.with("UNTIL", &day.strftime("%Y%m%d").to_string()),
            None => rule,
        }
    }

    /// Which plain rule it is and the day it ends, if it's one of those.
    pub fn plain(&self) -> Option<(Often, Option<Date>)> {
        let until = match self.part("UNTIL") {
            Some(day) => Some(Date::strptime("%Y%m%d", day).ok()?),
            None => None,
        };
        let rest = self.without("UNTIL");
        let often = Often::ALL
            .into_iter()
            .find(|often| often.rule() == rest.0)?;
        Some((often, until))
    }

    /// The rule `custom` makes from a first event on `start`.
    pub fn custom(custom: &Custom, start: Date, until: Option<Date>) -> Self {
        let mut rule = format!("FREQ={}", custom.unit.rule());
        if custom.every > 1 {
            rule += &format!(";INTERVAL={}", custom.every);
        }
        match custom.unit {
            Unit::Week if custom.days != [start.weekday()] => {
                let days: Vec<_> = custom.days.iter().map(|day| day_rule(*day)).collect();
                rule += &format!(";BYDAY={}", days.join(","));
                if custom.every > 1 && custom.week_starts != Weekday::Monday {
                    rule += &format!(";WKST={}", day_rule(custom.week_starts));
                }
            }
            Unit::Month if custom.on != MonthDay::Date => {
                let which = match custom.on {
                    MonthDay::Last => -1,
                    _ => nth(start),
                };
                rule += &format!(";BYDAY={which}{}", day_rule(start.weekday()));
            }
            _ => {}
        }
        let rule = Repeat(rule);
        match until {
            Some(day) => rule.with("UNTIL", &day.strftime("%Y%m%d").to_string()),
            None => rule,
        }
    }

    /// What could be chosen by hand to make it, and the day it ends, for a
    /// series with one on `start`: none if it says more than that.
    pub fn as_custom(&self, start: Date) -> Option<(Custom, Option<Date>)> {
        let mut custom = Custom::new(start, Weekday::Monday);
        let mut until = None;
        let (mut days, mut place): (Vec<&str>, Option<&str>) = (Vec::new(), None);
        for part in self.0.split(';') {
            let (name, value) = part.split_once('=')?;
            match name {
                "FREQ" => {
                    let mut units = Unit::ALL.into_iter();
                    custom.unit = units.find(|unit| unit.rule() == value)?;
                }
                "INTERVAL" => custom.every = value.parse().ok().filter(|every| *every > 0)?,
                "UNTIL" => until = Some(Date::strptime("%Y%m%d", value).ok()?),
                "WKST" => custom.week_starts = day_of(value)?,
                "BYDAY" => days = value.split(',').collect(),
                "BYSETPOS" => place = Some(value),
                "BYMONTHDAY" if value.parse() == Ok(start.day()) => {}
                "BYMONTH" if value.parse() == Ok(start.month()) => {}
                _ => return None,
            }
        }
        let says = |name| self.part(name).is_some();
        let (by_date, by_month) = (says("BYMONTHDAY"), says("BYMONTH"));
        let fits = match custom.unit {
            Unit::Day | Unit::Week => !by_date && !by_month,
            Unit::Month => !by_month && !(by_date && !days.is_empty()),
            Unit::Year => days.is_empty(),
        };
        if !fits || (place.is_some() && custom.unit != Unit::Month) {
            return None;
        }
        match (custom.unit, &days[..]) {
            (_, []) if place.is_none() => {}
            (Unit::Week, days) => {
                custom.days = days.iter().map(|day| day_of(day)).collect::<Option<_>>()?;
                custom.days.sort_by_key(|day| day.to_monday_zero_offset());
                custom.days.dedup();
                if !custom.days.contains(&start.weekday()) {
                    return None;
                }
            }
            (Unit::Month, [day]) => {
                let (which, day) = day.split_at_checked(day.len().checked_sub(2)?)?;
                // "The last Friday" is written both ways.
                let which = match (which, place) {
                    ("", Some(place)) => place,
                    (which, None) => which,
                    _ => return None,
                };
                custom.on = match which.parse::<i8>().ok()? {
                    -1 if is_last(start) => MonthDay::Last,
                    which if which == nth(start) && which < 5 => MonthDay::Nth,
                    _ => return None,
                };
                if day_of(day)? != start.weekday() {
                    return None;
                }
            }
            _ => return None,
        }
        Some((custom, until))
    }

    pub fn rule(&self) -> &str {
        &self.0
    }

    /// Whether it says itself which days it's on, rather than going by the
    /// first.
    pub fn sets_days(&self) -> bool {
        self.0.split(';').any(|part| part.starts_with("BY"))
    }

    /// When it ends, as it's written, if it says.
    pub fn until(&self) -> Option<&str> {
        self.part("UNTIL")
    }

    /// The same, but ending at `until`.
    pub fn ending(&self, until: &str) -> Repeat {
        self.with("UNTIL", until)
    }

    fn part(&self, name: &str) -> Option<&str> {
        let mut parts = self.0.split(';').filter_map(|part| part.split_once('='));
        parts.find(|(key, _)| *key == name).map(|(_, value)| value)
    }

    fn without(&self, name: &str) -> Repeat {
        let named = |part: &&str| part.split('=').next() != Some(name);
        Repeat(
            self.0
                .split(';')
                .filter(named)
                .collect::<Vec<_>>()
                .join(";"),
        )
    }

    fn with(&self, name: &str, value: &str) -> Repeat {
        Repeat(format!("{};{name}={value}", self.without(name).0))
    }

    /// It ending before `at`, by the event's own clock.
    pub(crate) fn ending_before(&self, at: DateTime, all_day: bool) -> Repeat {
        let until = match all_day {
            true => at
                .date()
                .saturating_sub(1.day())
                .strftime("%Y%m%d")
                .to_string(),
            false => at
                .saturating_sub(1.second())
                .strftime("%Y%m%dT%H%M%S")
                .to_string(),
        };
        self.without("COUNT").with("UNTIL", &until)
    }

    /// What's left of it once `gone` have been: none if that's all of them.
    pub(crate) fn after(&self, gone: usize) -> Option<Repeat> {
        match self
            .part("COUNT")
            .and_then(|count| count.parse::<usize>().ok())
        {
            Some(count) if count <= gone => None,
            Some(count) => Some(self.with("COUNT", &(count - gone).to_string())),
            None => Some(self.clone()),
        }
    }

    /// When a series from `start` in `zone` has one, by its own clock, from
    /// `from` up to `to`, both included.
    pub(crate) fn between(
        &self,
        start: DateTime,
        zone: &TimeZone,
        from: DateTime,
        to: DateTime,
    ) -> Vec<DateTime> {
        // The first is there whatever the rule says, as a rule that ends
        // before it starts would otherwise leave an event nobody can reach.
        let first = || Vec::from_iter((from..=to).contains(&start).then_some(start));
        let Some((rule, near)) = self.near(start, from) else {
            return first();
        };
        let Ok(set) = rule.set(near, zone) else {
            return first();
        };
        let found = set.after(as_utc(from)).before(as_utc(to)).all(MOST);
        let found = found.dates.into_iter().filter_map(|at| from_utc(&at));
        found.filter(|at| (from..=to).contains(at)).collect()
    }

    /// The rule and a start for working out what's from `from` on. They're
    /// as given, but for a rule by the hour or less that began long before:
    /// the crate walks every time since the start, which for one a second
    /// since 1970 is billions. Such a rule is stepped forward by whole
    /// intervals. None when that can't be done, or when all it counts are
    /// over.
    fn near(&self, start: DateTime, from: DateTime) -> Option<(Repeat, DateTime)> {
        let unit: i64 = match self.part("FREQ") {
            Some("SECONDLY") => 1,
            Some("MINUTELY") => 60,
            Some("HOURLY") => 3600,
            _ => return Some((self.clone(), start)),
        };
        let interval = self.part("INTERVAL").and_then(|each| each.parse().ok());
        let step = unit.saturating_mul(interval.unwrap_or(1_i64).max(1));
        let gone = from.duration_since(start).as_secs() / step;
        if gone <= 0 {
            return Some((self.clone(), start));
        }
        let count = self.part("COUNT").and_then(|count| count.parse::<i64>().ok());
        // Which of them a count or a place in a set means depends on all
        // that came before.
        let plain = |part: &str| ["FREQ", "INTERVAL", "COUNT", "UNTIL", "WKST"].contains(&part);
        let plain = self.0.split(';').all(|part| plain(part.split('=').next().unwrap_or("")));
        if self.part("BYSETPOS").is_some() || (count.is_some() && !plain) {
            return None;
        }
        let near = start.checked_add(jiff::SignedDuration::from_secs(gone * step)).ok()?;
        match count {
            Some(count) if count <= gone => None,
            Some(count) => Some((self.with("COUNT", &(count - gone).to_string()), near)),
            None => Some((self.clone(), near)),
        }
    }

    /// The rule for the crate, from `start`: every time by the event's clock.
    fn set(&self, start: DateTime, zone: &TimeZone) -> Result<RRuleSet, RepeatError> {
        let wrong = |why: String| RepeatError {
            rule: self.0.clone(),
            why,
        };
        let rule = match self.part("UNTIL") {
            Some(until) => {
                let until = until_by_clock(until, zone)
                    .ok_or_else(|| wrong(format!("“{until}” isn’t a day or a time")))?;
                self.with("UNTIL", &until.strftime("%Y%m%dT%H%M%SZ").to_string())
            }
            None => self.clone(),
        };
        let rule: RRule<Unvalidated> = rule
            .0
            .parse()
            .map_err(|error: rrule::RRuleError| wrong(error.to_string()))?;
        rule.build(as_utc(start))
            .map_err(|error| wrong(error.to_string()))
    }
}

/// The last moment `UNTIL` allows, by a clock in `zone`.
fn until_by_clock(until: &str, zone: &TimeZone) -> Option<DateTime> {
    if let Some(utc) = until.strip_suffix('Z') {
        let at = DateTime::strptime("%Y%m%dT%H%M%S", utc).ok()?;
        return Some(
            at.to_zoned_datetime(TimeZone::UTC)
                .ok()?
                .with_time_zone(zone.clone())
                .datetime(),
        );
    }
    if until.contains('T') {
        return DateTime::strptime("%Y%m%dT%H%M%S", until).ok();
    }
    let day = Date::strptime("%Y%m%d", until).ok()?;
    Some(day.to_datetime(Time::constant(23, 59, 59, 0)))
}

fn as_utc(at: DateTime) -> chrono::DateTime<Tz> {
    let seconds = at
        .to_zoned_datetime(TimeZone::UTC)
        .map_or(0, |at| at.timestamp().as_second());
    chrono::DateTime::from_timestamp(seconds, 0)
        .unwrap_or_default()
        .with_timezone(&Tz::UTC)
}

fn from_utc(at: &chrono::DateTime<Tz>) -> Option<DateTime> {
    let at = jiff::Timestamp::from_second(at.timestamp()).ok()?;
    Some(at.to_zoned_datetime(TimeZone::UTC).datetime())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_rules_are_known_again_and_others_kept_as_written() {
        let until = Date::constant(2027, 3, 1);
        for often in Often::ALL {
            let ending = Repeat::often(often, Some(until));
            assert_eq!(Repeat::new(ending.rule()), Ok(ending.clone()));
            assert_eq!(ending.plain(), Some((often, Some(until))));
            assert_eq!(Repeat::often(often, None).plain(), Some((often, None)));
        }
        let rule = "FREQ=MONTHLY;BYDAY=-1FR;UNTIL=20270301T090000Z";
        let repeat = Repeat::new(rule).unwrap();
        assert_eq!((repeat.rule(), repeat.plain()), (rule, None));
        assert!(repeat.sets_days());
    }

    #[test]
    fn a_rule_by_the_second_from_long_ago_is_worked_out_at_once() {
        let start = Date::constant(1970, 1, 1).at(0, 0, 7, 0);
        let from = Date::constant(2026, 12, 29).at(12, 0, 0, 0);
        let to = from.saturating_add(30.seconds());
        let each = Repeat::new("FREQ=SECONDLY;INTERVAL=10").unwrap();
        let found = each.between(start, &TimeZone::UTC, from, to);
        // In step with its start, seven seconds past.
        let at = |second| Date::constant(2026, 12, 29).at(12, 0, second, 0);
        assert_eq!(found, [at(7), at(17), at(27)]);
        // Those it counts are over long before.
        let few = Repeat::new("FREQ=MINUTELY;COUNT=5").unwrap();
        assert_eq!(few.between(start, &TimeZone::UTC, from, to), []);
        let last = few.between(start, &TimeZone::UTC, start, start.saturating_add(1.hour()));
        assert_eq!(last.len(), 5);
        // Counted from part way, as many are left as there were.
        let later = start.saturating_add(3.minutes());
        let rest = few.between(start, &TimeZone::UTC, later, later.saturating_add(1.hour()));
        assert_eq!(rest.len(), 2);
    }

    #[test]
    fn a_rule_that_ends_before_it_starts_still_has_its_first() {
        let start = Date::constant(2026, 12, 29).at(9, 0, 0, 0);
        let rule = Repeat::new("FREQ=WEEKLY;UNTIL=20261201T090000Z").unwrap();
        let found = rule.between(start, &TimeZone::UTC, start, start.saturating_add(30.days()));
        assert_eq!(found, [start]);
        // One that ended before 2000 is a rule all the same.
        assert!(Repeat::new("FREQ=WEEKLY;UNTIL=19991231").is_ok());
    }

    #[test]
    fn whats_no_rule_is_refused() {
        for rule in ["", "FREQ=SOMETIMES", "INTERVAL=2", "FREQ=DAILY;UNTIL=soon"] {
            assert!(Repeat::new(rule).is_err(), "{rule}");
        }
    }

    #[test]
    fn a_custom_rule_says_what_was_chosen_and_is_read_back_as_it() {
        // The fourth and last Friday of December.
        let start = Date::constant(2026, 12, 25);
        let mut custom = Custom::new(start, Weekday::Sunday);
        let mut made = |change: &dyn Fn(&mut Custom), until| {
            change(&mut custom);
            let rule = Repeat::custom(&custom, start, until);
            assert!(Repeat::new(rule.rule()).is_ok());
            let (read, ends) = rule.as_custom(start).unwrap();
            assert_eq!(ends, until);
            assert_eq!(Repeat::custom(&read, start, until), rule);
            rule.0
        };
        assert_eq!(made(&|_| {}, None), "FREQ=WEEKLY");
        assert_eq!(made(&|c| c.every = 3, None), "FREQ=WEEKLY;INTERVAL=3");
        assert_eq!(
            made(&|c| c.set_day(Weekday::Monday, true), None),
            "FREQ=WEEKLY;INTERVAL=3;BYDAY=MO,FR;WKST=SU"
        );
        let monthly = |on| {
            move |c: &mut Custom| {
                (c.unit, c.every, c.on) = (Unit::Month, 1, on);
            }
        };
        assert_eq!(made(&monthly(MonthDay::Date), None), "FREQ=MONTHLY");
        assert_eq!(
            made(&monthly(MonthDay::Nth), None),
            "FREQ=MONTHLY;BYDAY=4FR"
        );
        let until = Some(Date::constant(2027, 6, 30));
        assert_eq!(
            made(&monthly(MonthDay::Last), until),
            "FREQ=MONTHLY;BYDAY=-1FR;UNTIL=20270630"
        );
        // And it falls where it says.
        let last = Repeat::new("FREQ=MONTHLY;BYDAY=-1FR").unwrap();
        let from = start.at(9, 0, 0, 0);
        let found = last.between(from, &TimeZone::UTC, from, from.saturating_add(70.days()));
        let days: Vec<_> = found.iter().map(|at| (at.month(), at.day())).collect();
        assert_eq!(days, [(12, 25), (1, 29), (2, 26)]);
    }

    #[test]
    fn rules_from_elsewhere_are_custom_only_if_that_says_all_of_them() {
        let start = Date::constant(2026, 12, 25);
        let custom = |rule: &str| Repeat::new(rule).unwrap().as_custom(start);
        for (rule, on) in [
            ("FREQ=MONTHLY;BYMONTHDAY=25", MonthDay::Date),
            ("FREQ=MONTHLY;BYDAY=FR;BYSETPOS=-1", MonthDay::Last),
            ("FREQ=MONTHLY;BYDAY=4FR", MonthDay::Nth),
        ] {
            assert_eq!(custom(rule).unwrap().0.on, on, "{rule}");
        }
        assert!(custom("FREQ=YEARLY;BYMONTH=12;BYMONTHDAY=25").is_some());
        for rule in [
            "FREQ=WEEKLY;COUNT=5",
            "FREQ=WEEKLY;BYDAY=MO",
            "FREQ=MONTHLY;BYMONTHDAY=10",
            "FREQ=MONTHLY;BYDAY=2FR",
            "FREQ=MONTHLY;BYDAY=FR",
            "FREQ=YEARLY;BYMONTH=11;BYDAY=4TH",
            "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1",
            "FREQ=HOURLY",
        ] {
            assert!(custom(rule).is_none(), "{rule}");
        }
    }

    #[test]
    fn a_custom_rule_follows_its_first_event_to_another_day() {
        let friday = Date::constant(2026, 12, 25);
        let mut custom = Custom::new(friday, Weekday::Monday);
        custom.set_day(Weekday::Monday, true);
        custom.on = MonthDay::Last;
        custom.follow(friday, Date::constant(2026, 12, 9));
        assert_eq!(custom.days, [Weekday::Monday, Weekday::Wednesday]);
        assert_eq!(custom.on, MonthDay::Nth);
        custom.follow(Date::constant(2026, 12, 9), Date::constant(2026, 12, 30));
        assert_eq!(custom.on, MonthDay::Last);
        // Never on no day at all, and the first is always one of them.
        custom.set_day(Weekday::Wednesday, false);
        custom.set_day(Weekday::Monday, false);
        assert_eq!(custom.days, [Weekday::Monday]);
        assert_eq!(custom.next_day(friday), Date::constant(2026, 12, 28));
    }
}
