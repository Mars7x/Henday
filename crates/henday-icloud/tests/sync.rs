//! Syncing with a server that answers as iCloud does, and with one that
//! doesn't.

#[allow(dead_code)]
mod server;

use henday_core::{CalendarId, Change};
use henday_icloud::{Client, Error, Found, Password, Progress};
use server::{PASSWORD, Server, USER, december, file, said};

fn client(server: &Server) -> Client {
    let password = Password::new(PASSWORD);
    Client::at(server.address.parse().unwrap(), USER, &password)
}

fn id() -> CalendarId {
    CalendarId("family/".into())
}

fn family(client: &Client) -> Found {
    let all = client.calendars().unwrap();
    all.into_iter().find(|one| one.name == "Family").unwrap()
}

/// What changed, in a word each.
fn words(changes: Vec<Change>) -> Vec<String> {
    let mut words: Vec<_> = changes
        .into_iter()
        .map(|change| match change {
            Change::Put(event) => event.details.title,
            Change::Remove(id) => format!("not {}", id.0),
        })
        .collect();
    words.sort();
    words
}

#[test]
fn only_what_changed_is_asked_for_again() {
    let server = Server::start(0, december());
    let client = client(&server);
    let all = client.calendars().unwrap();
    let names: Vec<_> = all
        .iter()
        .map(|one| (one.name.as_str(), one.colour))
        .collect();
    // Reminders have no events.
    assert_eq!(
        names,
        [("Running club", Some(0x1badf8)), ("Family", Some(0xff2968))]
    );

    let mut progress = Progress::default();
    let first = client.changes(&family(&client), &id(), &mut progress);
    assert_eq!(
        words(first.unwrap()),
        ["At Gran's", "Choir", "Train to York"]
    );

    server.state().asked.clear();
    let nothing = client.changes(&family(&client), &id(), &mut progress);
    assert!(nothing.unwrap().is_empty());
    let asked = std::mem::take(&mut server.state().asked);
    assert!(
        asked.iter().all(|(method, ..)| method == "PROPFIND"),
        "{asked:?}"
    );

    {
        let mut state = server.state();
        let files = &mut state.calendars.get_mut("family").unwrap().files;
        files.remove("away.ics");
        let day = "DTSTART;VALUE=DATE:20261231\n";
        files.insert(
            "train.ics".into(),
            file(&format!("SUMMARY:Later train\n{day}")),
        );
        files.insert("party.ics".into(), file(&format!("SUMMARY:Party\n{day}")));
    }
    let changes = client.changes(&family(&client), &id(), &mut progress);
    let expected = ["Later train", "Party", "not family/away.ics"];
    assert_eq!(words(changes.unwrap()), expected);
    let fetched: usize = server.state().asked.iter().map(|(.., files)| files).sum();
    assert_eq!(fetched, 2);
}

#[test]
fn a_sync_that_breaks_off_starts_again_from_where_it_was() {
    let server = Server::start(0, december());
    let client = client(&server);
    let found = family(&client);
    let mut progress = Progress::default();
    server.state().instead = Some(("family", said("503 Service Unavailable", "")));
    let refused = client.changes(&found, &id(), &mut progress);
    assert!(matches!(refused, Err(Error::Refused(503))));
    assert_eq!(progress, Progress::default());
    server.state().instead = Some(("family", said("207 Multi-Status", "<multistatus")));
    let garbled = client.changes(&found, &id(), &mut progress);
    assert!(matches!(garbled, Err(Error::Unexpected(_))));
    server.state().instead = None;
    let all = client.changes(&found, &id(), &mut progress).unwrap();
    assert_eq!(all.len(), 3);
}

#[test]
fn a_wrong_password_and_no_server_are_told_apart() {
    let server = Server::start(0, december());
    let wrong = Password::new("not it");
    let wrong = Client::at(server.address.parse().unwrap(), USER, &wrong);
    assert!(matches!(wrong.calendars(), Err(Error::SignedOut)));
    // Nothing listens on the discard port.
    let nobody = Client::at(
        "http://127.0.0.1:9".parse().unwrap(),
        USER,
        &Password::new(""),
    );
    assert!(matches!(nobody.calendars(), Err(Error::Offline(_))));
}

#[test]
fn a_server_elsewhere_isnt_sent_the_password() {
    let (server, other) = (Server::start(0, december()), Server::start(0, december()));
    // Its name isn't the one the password's for.
    let elsewhere = other.address.replace("127.0.0.1", "localhost");
    let moved = format!(
        "HTTP/1.1 301 Moved Permanently\r\nLocation: {elsewhere}/77/principal/\r\n\
         Content-Length: 0\r\n\r\n"
    );
    server.state().instead = Some(("principal", moved.clone()));
    assert!(matches!(
        client(&server).calendars(),
        Err(Error::Unexpected(_))
    ));
    assert!(other.state().asked.is_empty());
    // One of the server's own is gone to.
    let near = moved.replace(&elsewhere, &other.address);
    server.state().instead = Some(("principal", near));
    assert_eq!(client(&server).calendars().unwrap().len(), 2);
}

#[test]
fn one_event_that_cant_be_read_is_left_out_alone() {
    let mut state = december();
    let family_there = state.calendars.get_mut("family").unwrap();
    let lost = file("SUMMARY:Some time\n");
    family_there.files.insert("lost.ics".into(), lost);
    let server = Server::start(0, state);
    let client = client(&server);
    let changes = client.changes(&family(&client), &id(), &mut Progress::default());
    assert_eq!(changes.unwrap().len(), 3);
}
