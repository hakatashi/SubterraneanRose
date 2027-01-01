//! Sends finished runs to the server.
//!
//! The recorder starts this with `--watch <process ID of the game>`, without a window. Opened by the user, it pairs
//! the PC if necessary, and sends what is left. See README.md.

mod api;
mod pair;
mod send;
mod store;
mod system;
#[cfg(test)]
mod tests;

use api::{Api, DeviceCode};
use pair::PairError;
use rust_i18n::t;
use send::{Next, Sender};
use std::env;
use std::path::PathBuf;
use std::process::ExitCode;
use std::thread::sleep;
use std::time::Duration;
use store::Store;

// `scripts/check_messages.py` checks that all languages have the same keys.
rust_i18n::i18n!("locales", fallback = "en");

/// The staging environment, until there is a production environment (issue #46).
const SERVER: &str = "https://throse-dev.hakatashi.com";
/// Windows may need a moment to close the files of a process that was killed.
const SETTLE: Duration = Duration::from_secs(1);

fn main() -> ExitCode {
    rust_i18n::set_locale(system::locale());
    let api = Api::new(&env::var("THROSE_SERVER").unwrap_or_else(|_| SERVER.to_owned()));
    let folder = |name| env::var_os(name).map(|f| PathBuf::from(f).join("throse"));
    let store = folder("LOCALAPPDATA")
        .zip(folder("APPDATA"))
        .and_then(|(local, roaming)| Store::open(&local, &roaming).ok());

    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["--watch", game] => {
            let (Some(store), Ok(game)) = (store, game.parse()) else {
                return ExitCode::FAILURE;
            };
            let game = system::Process::open(game);
            Sender::new(&api, &store, sleep).watch(|wait| {
                let ended = game.ended(wait);
                if ended {
                    sleep(SETTLE);
                }
                ended
            });
            ExitCode::SUCCESS
        }
        [] => {
            println!("throse-sender {}\n", env!("CARGO_PKG_VERSION"));
            let ok = match store {
                Some(store) => interactive(&api, &store),
                None => {
                    println!("{}", t!("error.no_folder"));
                    false
                }
            };
            // The window closes when the program ends.
            println!("\n{}", t!("console.close"));
            let _ = std::io::stdin().read_line(&mut String::new());
            if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        _ => {
            eprintln!("usage: throse-sender [--watch <process ID>]");
            ExitCode::FAILURE
        }
    }
}

fn interactive(api: &Api, store: &Store) -> bool {
    if store.token(api.server()).is_none() && !connect(api, store) {
        return false;
    }
    let mut sender = Sender::new(api, store, sleep);
    loop {
        println!("{}", t!("send.sending"));
        let report = sender.finish();
        println!("{}", t!("send.sent", count = report.logs.sent));
        if report.logs.refused > 0 {
            println!("{}", t!("send.refused", count = report.logs.refused));
        }
        if report.replays.sent > 0 {
            println!("{}", t!("send.replays_sent", count = report.replays.sent));
        }
        if report.replays.refused > 0 {
            println!(
                "{}",
                t!("send.replays_refused", count = report.replays.refused)
            );
        }
        match report.next {
            Next::Done => return true,
            Next::Wait(_) | Next::WaitWithReplays(_) => println!("{}", t!("send.limit")),
            Next::Failed(reason) => println!("{}", t!("send.failed", reason = reason)),
            Next::NotAllowed => println!("{}", t!("send.not_allowed")),
            Next::Revoked | Next::Unpaired => {
                println!("{}\n", t!("send.revoked"));
                if connect(api, store) {
                    continue;
                }
            }
        }
        return false;
    }
}

/// Pairs this PC, and saves the token.
fn connect(api: &Api, store: &Store) -> bool {
    println!("{}\n", t!("pair.explanation"));
    let show = |code: &DeviceCode| {
        println!("{}", t!("pair.code", code = code.user_code));
        println!("{}", t!("pair.instruction"));
        println!("\n    {}\n", code.url);
        // Nothing else may be started by the answer of a server.
        if code.url.starts_with("https://") || code.url.starts_with("http://localhost:") {
            system::open_in_browser(&code.url);
        }
        println!("{}", t!("pair.waiting"));
    };
    let error = match pair::pair(api, show, sleep) {
        Ok(token) => {
            let saved = store
                .lock()
                .and_then(|_lock| store.save_token(api.server(), &token));
            match saved {
                Ok(()) => {
                    println!("{}\n", t!("pair.done"));
                    return true;
                }
                Err(e) => t!("pair.not_saved", reason = e),
            }
        }
        Err(PairError::Denied) => t!("pair.denied"),
        Err(PairError::Expired) => t!("pair.expired"),
        Err(PairError::RateLimited) => t!("pair.rate_limited"),
        Err(PairError::Failed(reason)) => t!("pair.failed", reason = reason),
    };
    println!("{error}");
    false
}
