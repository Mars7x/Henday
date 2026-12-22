//! The made-up iCloud the tests use, to try the app on:
//!
//! ```sh
//! cargo run -p henday-icloud --example server &
//! CALENDAR_ICLOUD=http://127.0.0.1:8099 cargo run
//! ```

#[allow(dead_code)]
#[path = "../tests/server/mod.rs"]
mod server;

fn main() {
    let mut state = server::december();
    server::invited(&mut state);
    // As when the password's been taken back.
    if std::env::args().any(|word| word == "--signed-out") {
        state.instead = Some(("/", server::said("401 Unauthorized", "")));
    }
    // As when a calendar's only for reading, and doesn't say so.
    if std::env::args().any(|word| word == "--refuse") {
        state.instead = Some((".ics", server::said("403 Forbidden", "")));
    }
    let server = server::Server::start(8099, state);
    println!(
        "{}: {} with {}",
        server.address,
        server::USER,
        server::PASSWORD
    );
    loop {
        std::thread::park();
    }
}
