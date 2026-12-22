//! Those asked to an event, and the reader's answer. What's known of them is
//! in parameters of their lines, which are read and changed as text: only the
//! answer is ever touched.

use crate::write::{Part, Unwritable, value};
use henday_core::{Answer, Guest};

/// A line's parameters, between its property and its value.
fn parameters(line: &str) -> Vec<(&str, &str)> {
    let head = &line[..line.len() - value(line).len()];
    let head = head.strip_suffix(':').unwrap_or(head);
    let (mut parts, mut quoted, mut from) = (Vec::new(), false, 0);
    for (at, c) in head.char_indices() {
        quoted ^= c == '"';
        if c == ';' && !quoted {
            parts.push(&head[from..at]);
            from = at + 1;
        }
    }
    parts.push(&head[from..]);
    let parts = parts.into_iter().skip(1);
    parts.filter_map(|part| part.split_once('=')).collect()
}

/// A parameter's words, out of quotes (RFC 6868).
fn parameter(line: &str, name: &str) -> Option<String> {
    let all = parameters(line);
    let (_, value) = all.iter().find(|(key, _)| key.eq_ignore_ascii_case(name))?;
    let value = value.trim_matches('"');
    Some(
        value
            .replace("^'", "\"")
            .replace("^n", " ")
            .replace("^^", "^"),
    )
}

/// An address as it's compared: `mailto:` says nothing of whose it is.
pub(crate) fn address(text: &str) -> String {
    let text = text.trim().to_lowercase();
    text.strip_prefix("mailto:").unwrap_or(&text).to_owned()
}

/// Whether a line is about somebody called any of `mine`.
fn is_mine(line: &str, mine: &[String]) -> bool {
    let email = parameter(line, "EMAIL").map(|email| address(&email));
    let own = Some(address(value(line)));
    [own, email]
        .into_iter()
        .flatten()
        .any(|one| mine.contains(&one))
}

fn answer_of(line: &str) -> Answer {
    match parameter(line, "PARTSTAT").as_deref() {
        Some("ACCEPTED") => Answer::Going,
        Some("TENTATIVE") => Answer::Maybe,
        Some("DECLINED") => Answer::NotGoing,
        _ => Answer::None,
    }
}

/// Everybody asked to the event in `text`, whoever asked them first. The
/// reader's any of `mine`.
pub(crate) fn guests(text: &str, mine: &[String]) -> Vec<Guest> {
    let Ok(file) = Part::parse(text) else {
        return Vec::new();
    };
    let events = || file.parts().filter(|part| part.name == "VEVENT");
    // One asked to only some of a series isn't asked to it.
    let whole = events().find(|part| part.line("RECURRENCE-ID").is_none());
    let Some(event) = whole.or_else(|| events().next()) else {
        return Vec::new();
    };
    let guest = |line: &str| {
        let own = address(value(line));
        let address = match own.contains('@') {
            true => own,
            false => parameter(line, "EMAIL").map_or(own, |email| address(&email)),
        };
        let name = parameter(line, "CN").filter(|name| !name.trim().is_empty());
        Guest {
            name: name.unwrap_or_else(|| address.clone()),
            address,
            answer: answer_of(line),
            organiser: false,
            me: whole.is_some() && is_mine(line, mine),
        }
    };
    let mut all: Vec<Guest> = Vec::new();
    for line in event.lines("ATTENDEE") {
        let one = guest(line);
        if !all.iter().any(|other| other.address == one.address) {
            all.push(one);
        }
    }
    if let Some(line) = event.line("ORGANIZER").filter(|_| !all.is_empty()) {
        let mut one = guest(line);
        one.answer = Answer::Going;
        if let Some(at) = all.iter().position(|other| other.address == one.address) {
            let there = all.remove(at);
            one.answer = there.answer;
            one.me |= there.me;
        }
        one.organiser = true;
        all.insert(0, one);
    }
    all
}

/// The file `text` with the reader's answer in it, and nothing else changed.
/// It's the server that tells whoever asked (RFC 6638).
pub(crate) fn answer(text: &str, mine: &[String], answer: Answer) -> Result<String, Unwritable> {
    let mut file = Part::parse(text)?;
    let status = match answer {
        Answer::None => "NEEDS-ACTION",
        Answer::Going => "ACCEPTED",
        Answer::Maybe => "TENTATIVE",
        Answer::NotGoing => "DECLINED",
    };
    let mut found = false;
    for event in file.parts_mut().filter(|part| part.name == "VEVENT") {
        for line in event.lines_mut("ATTENDEE") {
            if !is_mine(line, mine) {
                continue;
            }
            let value = value(line);
            let kept = parameters(line).into_iter();
            let kept = kept.filter(|(name, _)| !name.eq_ignore_ascii_case("PARTSTAT"));
            let kept: String = kept.map(|(name, what)| format!(";{name}={what}")).collect();
            *line = format!("ATTENDEE{kept};PARTSTAT={status}:{value}");
            found = true;
        }
    }
    if !found {
        return Err(Unwritable);
    }
    Ok(file.text())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:1\r\n\
        ORGANIZER;CN=\"Carter; Sam\";EMAIL=sam@example.com:/12/principal/\r\n\
        ATTENDEE;CN=\"Carter; Sam\";PARTSTAT=ACCEPTED;EMAIL=sam@example.com:/12/princi\r\n pal/\r\n\
        ATTENDEE;CN=Me: myself;RSVP=TRUE;PARTSTAT=NEEDS-ACTION:mailto:Me@Example.com\r\n\
        ATTENDEE:mailto:alex@example.com\r\nSUMMARY:Dinner\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn guests_are_read_with_who_asked_first() {
        let file = FILE.replace("CN=Me: myself", "CN=\"Me: myself\"");
        let guests = guests(&file, &["me@example.com".into()]);
        let said: Vec<_> = guests
            .iter()
            .map(|one| (&*one.name, &*one.address, one.answer, one.organiser, one.me))
            .collect();
        assert_eq!(
            said,
            [
                ("Carter; Sam", "sam@example.com", Answer::Going, true, false),
                ("Me: myself", "me@example.com", Answer::None, false, true),
                (
                    "alex@example.com",
                    "alex@example.com",
                    Answer::None,
                    false,
                    false
                ),
            ]
        );
    }

    #[test]
    fn an_answer_changes_only_the_readers_own_line() {
        let file = FILE.replace("CN=Me: myself", "CN=\"Me: myself\"");
        let mine = ["me@example.com".to_owned()];
        let said = answer(&file, &mine, Answer::Maybe).unwrap();
        assert_eq!(guests(&said, &mine)[1].answer, Answer::Maybe);
        let changed = |text: &str| -> Vec<String> {
            let text = text.replace("\r\n ", "");
            text.lines().map(str::to_owned).collect()
        };
        let (was, now) = (changed(&file), changed(&said));
        let others = was.iter().zip(&now).filter(|(was, now)| was != now);
        assert_eq!((others.count(), was.len()), (1, now.len()));
        assert!(now.iter().any(|line| line
            == "ATTENDEE;CN=\"Me: myself\";RSVP=TRUE;PARTSTAT=TENTATIVE:mailto:Me@Example.com"));
        // Not asked, there's no answering.
        assert!(answer(&file, &["else@example.com".into()], Answer::Going).is_err());
    }
}
