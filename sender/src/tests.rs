//! Runs the sender against a small HTTP server in this process.

use crate::api::Api;
use crate::pair::{PairError, pair};
use crate::send::{Count, Next, Report, Sender};
use crate::store::{Mark, Store};
use flate2::read::GzDecoder;
use rust_i18n::t;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const TOKEN: &str = "throse_test";
const OK: (u16, &str) = (202, r#"{"id":"public"}"#);
/// Closes the connection without an answer.
const CUT: (u16, &str) = (0, "");

struct Request {
    line: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

impl Request {
    fn read(stream: &TcpStream) -> Self {
        let mut reader = BufReader::new(stream);
        let mut next = || {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            line.trim_end().to_owned()
        };
        let line = next();
        let headers: HashMap<_, _> = std::iter::from_fn(|| Some(next()).filter(|l| !l.is_empty()))
            .map(|l| {
                let (key, value) = l.split_once(": ").unwrap();
                (key.to_lowercase(), value.to_owned())
            })
            .collect();
        let mut body = vec![
            0;
            headers
                .get("content-length")
                .map_or(0, |l| l.parse().unwrap())
        ];
        reader.read_exact(&mut body).unwrap();
        Self {
            line,
            headers,
            body,
        }
    }

    /// With "/replay" if it is one
    fn run(&self) -> &str {
        let path = self.line.split(' ').nth(1).unwrap();
        path.strip_prefix("/v1/runs/").unwrap_or(path)
    }
}

/// Answers every request with `answer`, which gets the number of the request, and keeps the requests.
struct Server {
    api: Api,
    requests: Arc<Mutex<Vec<Request>>>,
}

impl Server {
    fn start(answer: impl Fn(usize, &Request) -> (u16, &'static str) + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = Api::new(&format!("http://{}", listener.local_addr().unwrap()));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&requests);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let request = Request::read(&stream);
                let mut kept = kept.lock().unwrap();
                let (status, body) = answer(kept.len(), &request);
                kept.push(request);
                drop(kept);
                if status > 0 {
                    // The text of a body before "|" is the value of Retry-After.
                    let (wait, body) = body.split_once('|').unwrap_or(("", body));
                    let wait = if wait.is_empty() {
                        String::new()
                    } else {
                        format!("retry-after: {wait}\r\n")
                    };
                    write!(
                        stream,
                        "HTTP/1.1 {status} x\r\n{wait}content-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .unwrap();
                }
            }
        });
        Self { api, requests }
    }

    fn runs(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.run().to_owned())
            .collect()
    }
}

/// A folder that is deleted at the end of the test.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "throse-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn store(&self) -> Store {
        Store::open(&self.0.join("local"), &self.0.join("roaming")).unwrap()
    }

    fn run(&self, name: &str) -> PathBuf {
        self.0.join("local/runs").join(name)
    }

    fn add_log(&self, n: u32) -> String {
        let id = id(n);
        fs::write(self.run(&format!("{id}.log")), format!("log {n}")).unwrap();
        id
    }
}

impl Folder {
    fn add_replay(&self, n: u32, extension: &str) -> String {
        let id = id(n);
        fs::write(
            self.run(&format!("{id}.{extension}")),
            format!("{extension} {n}"),
        )
        .unwrap();
        format!("{id}/replay")
    }

    fn has(&self, n: u32, extension: &str) -> bool {
        self.run(&format!("{}.{extension}", id(n))).exists()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn id(n: u32) -> String {
    format!("{n:08x}-0000-7000-8000-000000000000")
}

fn no_sleep(_: Duration) {}

fn paired(folder: &Folder, server: &Server) -> Store {
    let store = folder.store();
    store.save_token(server.api.server(), TOKEN).unwrap();
    store
}

fn report(sent: usize, refused: usize, next: Next) -> Report {
    Report {
        logs: Count { sent, refused },
        replays: Count::default(),
        next,
    }
}

#[test]
fn sends_each_log_once() {
    let folder = Folder::new();
    let server = Server::start(|_, _| OK);
    let store = paired(&folder, &server);
    let (first, second) = (folder.add_log(1), folder.add_log(2));
    fs::write(folder.run("notes.log"), "not a run").unwrap();

    assert_eq!(
        Sender::new(&server.api, &store, no_sleep).round(false),
        report(2, 0, Next::Done)
    );
    // As after a restart
    assert_eq!(
        Sender::new(&server.api, &store, no_sleep).round(false),
        report(0, 0, Next::Done)
    );

    assert_eq!(server.runs(), [first.clone(), second]);
    let requests = server.requests.lock().unwrap();
    let request = &requests[0];
    assert_eq!(request.line, format!("PUT /v1/runs/{first} HTTP/1.1"));
    assert_eq!(request.headers["authorization"], format!("Bearer {TOKEN}"));
    let hash: String = Sha256::digest(&request.body)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(request.headers["x-content-sha256"], hash);
    let mut log = String::new();
    GzDecoder::new(&request.body[..])
        .read_to_string(&mut log)
        .unwrap();
    assert_eq!(log, "log 1");
    assert_eq!(
        fs::read_to_string(folder.run(&format!("{first}.log"))).unwrap(),
        "log 1"
    );
    assert_eq!(
        fs::read_to_string(folder.run(&format!("{first}.sent"))).unwrap(),
        "public\n"
    );
}

#[test]
fn keeps_playbacks_of_replays_on_this_pc() {
    let folder = Folder::new();
    let server = Server::start(|_, _| OK);
    let store = paired(&folder, &server);
    let add = |n, log: &str| {
        let id = folder.add_log(n);
        fs::write(folder.run(&format!("{id}.log")), log).unwrap();
        id
    };
    let with_kind = |kind| format!("throse-log\t1\t{{\"kind\":\"{kind}\"}}\nend\tunknown\n");
    let replay = add(1, &with_kind("replay"));
    let mut others: Vec<String> = (2..)
        .zip(["full", "continued", "practice", "spell_practice", "thprac"])
        .map(|(n, kind)| add(n, &with_kind(kind)))
        .collect();
    // Only the header counts, and an unreadable one is for the server to judge.
    others.push(add(7, &(with_kind("full") + &with_kind("replay"))));
    others.push(add(8, "throse-log\t1\t{\"kind\":\"replay\""));

    assert_eq!(
        Sender::new(&server.api, &store, no_sleep).finish(),
        report(7, 0, Next::Done)
    );
    assert_eq!(server.runs(), others);
    assert!(store.unsent().unwrap().is_empty());
    assert_eq!(
        fs::read_to_string(folder.run(&format!("{replay}.log"))).unwrap(),
        with_kind("replay")
    );
    assert_eq!(
        fs::read_to_string(folder.run(&format!("{replay}.skipped"))).unwrap(),
        "replay\n"
    );
}

#[test]
fn sends_nothing_without_a_token_of_this_server() {
    let folder = Folder::new();
    let server = Server::start(|_, _| OK);
    let store = folder.store();
    folder.add_log(1);
    assert_eq!(
        Sender::new(&server.api, &store, no_sleep).finish(),
        report(0, 0, Next::Unpaired)
    );
    store.save_token("https://example.com", TOKEN).unwrap();
    assert_eq!(
        Sender::new(&server.api, &store, no_sleep).finish(),
        report(0, 0, Next::Unpaired)
    );
    assert!(server.runs().is_empty());
}

#[test]
fn stops_when_the_token_is_revoked() {
    let folder = Folder::new();
    let server = Server::start(|_, _| (401, r#"{"error":"unauthorized"}"#));
    let store = paired(&folder, &server);
    let run = folder.add_log(1);
    folder.add_log(2);
    assert_eq!(
        Sender::new(&server.api, &store, no_sleep).finish(),
        report(0, 0, Next::Revoked)
    );
    assert_eq!(
        Sender::new(&server.api, &store, no_sleep).finish(),
        report(0, 0, Next::Unpaired)
    );
    assert_eq!(server.runs(), [run]);
    assert_eq!(store.unsent().unwrap().len(), 2);
}

#[test]
fn stops_when_the_account_is_not_allowed() {
    let folder = Folder::new();
    let server = Server::start(|_, _| (403, r#"{"error":"not_allowed"}"#));
    let store = paired(&folder, &server);
    folder.add_log(1);
    folder.add_log(2);
    // Would never end if the sender went on.
    Sender::new(&server.api, &store, no_sleep).watch(|_| false);
    assert_eq!(server.runs().len(), 1);
    assert_eq!(store.token(server.api.server()).as_deref(), Some(TOKEN));
}

#[test]
fn does_not_repeat_refused_logs() {
    let folder = Folder::new();
    let server = Server::start(|n, _| match n {
        0 => (400, r#"{"error":"bad_run_id"}"#),
        1 => (400, r#"{"error":"digest_required"}"#),
        2 => (411, r#"{"error":"length_required"}"#),
        3 => (409, r#"{"error":"different_log"}"#),
        4 => (413, r#"{"error":"too_large"}"#),
        _ => OK,
    });
    let store = paired(&folder, &server);
    let runs: Vec<String> = (1..=6).map(|n| folder.add_log(n)).collect();
    assert_eq!(
        Sender::new(&server.api, &store, no_sleep).finish(),
        report(1, 5, Next::Done)
    );
    assert_eq!(server.runs(), runs);
    assert_eq!(
        fs::read_to_string(folder.run(&format!("{}.refused", runs[3]))).unwrap(),
        "different_log\n"
    );
    assert_eq!(
        fs::read_to_string(folder.run(&format!("{}.log", runs[3]))).unwrap(),
        "log 4"
    );
    assert!(store.unsent().unwrap().is_empty());
}

#[test]
fn keeps_logs_after_anything_unexpected() {
    // A success without our ID, and refusals without our codes, may come from something in between.
    for answer in [
        CUT,
        (200, r#"{"id":"public"}"#),
        (202, "<html>"),
        (302, ""),
        (400, r#"{"error":"bad_digest"}"#),
        (401, "<html>"),
        (403, "<html>"),
        (404, r#"{"error":"not_found"}"#),
        (413, "<html>"),
        (500, r#"{"error":"internal_error"}"#),
    ] {
        let folder = Folder::new();
        let server = Server::start(move |_, _| answer);
        let store = paired(&folder, &server);
        folder.add_log(1);
        let got = Sender::new(&server.api, &store, no_sleep).finish();
        assert!(matches!(got.next, Next::Failed(_)), "{answer:?}: {got:?}");
        assert_eq!(server.runs().len(), 3, "{answer:?}");
        assert_eq!(store.unsent().unwrap().len(), 1, "{answer:?}");
        assert!(store.token(server.api.server()).is_some(), "{answer:?}");
    }
}

#[test]
fn sends_the_rest_after_a_failure() {
    let folder = Folder::new();
    // The server stores the second log, but its answer is lost.
    let server = Server::start(|n, _| if n == 1 { CUT } else { OK });
    let store = paired(&folder, &server);
    let runs: Vec<String> = (1..=3).map(|n| folder.add_log(n)).collect();
    assert_eq!(
        Sender::new(&server.api, &store, no_sleep).finish(),
        report(3, 0, Next::Done)
    );
    assert_eq!(
        server.runs(),
        [&runs[0], &runs[1], &runs[2], &runs[1]].map(String::clone)
    );
    // Different bytes would be refused.
    let requests = server.requests.lock().unwrap();
    assert_eq!(requests[1].body, requests[3].body);
}

#[test]
fn broken_logs_do_not_hold_up_the_others() {
    let folder = Folder::new();
    let good = [id(6), id(7)];
    let server = Server::start({
        let good = good.clone();
        move |_, request| {
            if good.iter().any(|g| g == request.run()) {
                OK
            } else {
                (500, "")
            }
        }
    });
    let store = paired(&folder, &server);
    (1..=7).for_each(|n| drop(folder.add_log(n)));
    let got = Sender::new(&server.api, &store, no_sleep).finish();
    assert_eq!(
        got.logs,
        Count {
            sent: 2,
            refused: 0
        }
    );
    assert_eq!(store.unsent().unwrap(), [1, 2, 3, 4, 5].map(id));
}

#[test]
fn waits_for_the_limits() {
    static SLEPT: AtomicU32 = AtomicU32::new(0);
    fn sleep(time: Duration) {
        SLEPT.fetch_add(u32::try_from(time.as_secs()).unwrap(), Ordering::Relaxed);
    }
    let folder = Folder::new();
    let server = Server::start(|n, _| match n {
        1 => (429, r#"60|{"error":"rate_limited"}"#),
        3 => (429, r#"40000|{"error":"daily_limit"}"#),
        _ => OK,
    });
    let store = paired(&folder, &server);
    (1..=5).for_each(|n| drop(folder.add_log(n)));
    let got = Sender::new(&server.api, &store, sleep).finish();
    assert_eq!(got, report(2, 0, Next::Wait(Duration::from_secs(40000))));
    assert_eq!(SLEPT.load(Ordering::Relaxed), 60);
    assert_eq!(server.runs().len(), 4);
    assert_eq!(store.unsent().unwrap(), [3, 4, 5].map(id));
}

#[test]
fn sends_during_the_game_and_after_it() {
    let folder = Folder::new();
    let server = Server::start(|_, _| OK);
    let store = paired(&folder, &server);
    let mut polls = 0;
    Sender::new(&server.api, &store, no_sleep).watch(|_| {
        polls += 1;
        // Each log appears just before the sender looks again. The last one comes with the end of the game.
        assert_eq!(server.runs().len(), polls - 1);
        folder.add_log(polls as u32);
        polls == 3
    });
    assert_eq!(server.runs(), [1, 2, 3].map(id));
}

#[test]
fn waits_before_trying_again_during_the_game() {
    let folder = Folder::new();
    let server = Server::start(|_, _| (500, ""));
    let store = paired(&folder, &server);
    folder.add_log(1);
    let mut polls = 0;
    Sender::new(&server.api, &store, no_sleep).watch(|_| {
        polls += 1;
        assert_eq!(server.runs().len(), usize::from(polls > 1));
        polls == 10
    });
}

#[test]
fn a_new_log_does_not_wait_for_a_broken_one() {
    let folder = Folder::new();
    let server = Server::start(|_, request| {
        if request.run() == id(1) {
            (500, "")
        } else {
            OK
        }
    });
    let store = paired(&folder, &server);
    folder.add_log(1);
    let mut polls = 0;
    Sender::new(&server.api, &store, no_sleep).watch(|_| {
        polls += 1;
        match polls {
            // The first log has failed, and nothing is new.
            3 => {
                assert_eq!(server.runs(), [id(1)]);
                folder.add_log(2);
            }
            4 | 5 => assert_eq!(server.runs(), [1, 2, 1].map(id)),
            _ => {}
        }
        polls == 5
    });
}

#[test]
fn two_senders_send_each_log_once() {
    let folder = Folder::new();
    let server = Server::start(|_, _| OK);
    let store = paired(&folder, &server);
    (1..=20).for_each(|n| drop(folder.add_log(n)));
    thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| Sender::new(&server.api, &store, no_sleep).finish());
        }
    });
    assert_eq!(server.runs(), (1..=20).map(id).collect::<Vec<_>>());
}

#[test]
fn ignores_logs_that_are_not_ready() {
    let folder = Folder::new();
    let store = folder.store();
    fs::write(folder.run(&format!("{}.log", id(1))), "").unwrap();
    assert_eq!(store.read(&id(1)), None);

    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let run = folder.add_log(2);
        // As the recorder opens it: others may only read.
        let writer = fs::OpenOptions::new()
            .write(true)
            .share_mode(1)
            .open(folder.run(&format!("{run}.log")))
            .unwrap();
        assert_eq!(store.read(&run), None);
        drop(writer);
        assert_eq!(store.read(&run).as_deref(), Some(&b"log 2"[..]));
    }
}

#[test]
fn a_mark_survives_without_its_text() {
    let folder = Folder::new();
    let store = folder.store();
    let run = folder.add_log(1);
    store.mark(&run, Mark::Sent, "public").unwrap();
    // As if the process was killed in the middle.
    fs::write(folder.run(&format!("{run}.sent")), "").unwrap();
    assert!(store.unsent().unwrap().is_empty());
}

fn count(sent: usize, refused: usize) -> Count {
    Count { sent, refused }
}

#[test]
fn sends_replays_after_all_logs_and_only_once() {
    let folder = Folder::new();
    let server = Server::start(|_, _| OK);
    let store = paired(&folder, &server);
    let logs = [1, 2, 3].map(|n| folder.add_log(n));
    // The log of the first run was sent by a version that did not send replays.
    store.mark(&logs[0], Mark::Sent, "public").unwrap();
    let replays = [
        folder.add_replay(1, "rpy"),
        folder.add_replay(2, "rpy"),
        folder.add_replay(3, "partial.rpy"),
    ];
    // Left behind, because it could not be deleted.
    folder.add_replay(2, "partial.rpy");
    // Never read: one that is being written, one without a log, and one whose log was refused.
    folder.add_replay(1, "rpy.tmp");
    folder.add_replay(4, "rpy");
    folder.add_replay(5, "rpy");
    store
        .mark(&folder.add_log(5), Mark::Refused, "different_log")
        .unwrap();

    let got = Sender::new(&server.api, &store, no_sleep).finish();
    assert_eq!(
        (got.logs, got.replays, got.next),
        (count(2, 0), count(3, 0), Next::Done)
    );
    assert_eq!(
        Sender::new(&server.api, &store, no_sleep).finish(),
        report(0, 0, Next::Done)
    );
    assert_eq!(
        server.runs(),
        [&logs[1], &logs[2], &replays[0], &replays[1], &replays[2]].map(String::clone)
    );
    let requests = server.requests.lock().unwrap();
    let sent: Vec<_> = requests[2..]
        .iter()
        .map(|r| (r.headers["x-replay-state"].as_str(), &r.body[..]))
        .collect();
    assert_eq!(
        sent,
        [
            ("complete", &b"rpy 1"[..]),
            ("complete", b"rpy 2"),
            ("partial", b"partial.rpy 3"),
        ]
    );
    let hash: String = Sha256::digest(b"rpy 1")
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(requests[2].headers["x-content-sha256"], hash);
    assert_eq!(
        requests[2].headers["authorization"],
        format!("Bearer {TOKEN}")
    );
    assert!(folder.has(1, "rpy") && folder.has(1, "rpy.sent"));
}

#[test]
fn partial_replays_wait_for_the_end_of_the_game() {
    let folder = Folder::new();
    let server = Server::start(|_, _| OK);
    let store = paired(&folder, &server);
    folder.add_log(1);
    folder.add_replay(1, "partial.rpy");
    folder.add_log(2);
    folder.add_replay(2, "partial.rpy");
    let mut polls = 0;
    Sender::new(&server.api, &store, no_sleep).watch(|_| {
        polls += 1;
        if polls == 3 {
            assert_eq!(server.runs(), [1, 2].map(id));
            // The recorder was late.
            folder.add_replay(2, "rpy");
        }
        polls == 4
    });
    assert_eq!(
        server.runs()[2..],
        [2, 1].map(|n| format!("{}/replay", id(n)))
    );
}

#[test]
fn a_refused_replay_is_not_repeated() {
    let codes = [
        (404, r#"{"error":"run_not_found"}"#),
        (409, r#"{"error":"different_replay"}"#),
        (413, r#"{"error":"too_large"}"#),
        (400, r#"{"error":"bad_replay_state"}"#),
    ];
    let folder = Folder::new();
    let server = Server::start(move |n, request| {
        if request.run().ends_with("/replay") {
            codes[n - 4]
        } else {
            OK
        }
    });
    let store = paired(&folder, &server);
    for n in 1..=4 {
        folder.add_log(n);
        folder.add_replay(n, "rpy");
    }
    let got = Sender::new(&server.api, &store, no_sleep).finish();
    assert_eq!(
        (got.logs, got.replays, got.next),
        (count(4, 0), count(0, 4), Next::Done)
    );
    assert_eq!(
        Sender::new(&server.api, &store, no_sleep).finish(),
        report(0, 0, Next::Done)
    );
    assert!(folder.has(2, "sent") && folder.has(2, "rpy.refused") && folder.has(2, "rpy"));
}

#[test]
fn a_replay_is_sent_again_if_the_answer_was_lost() {
    let folder = Folder::new();
    // The second answer is that of a server that does not know replays yet.
    let server = Server::start(|n, _| match n {
        1 => CUT,
        2 => (404, r#"{"error":"not_found"}"#),
        _ => OK,
    });
    let store = paired(&folder, &server);
    let log = folder.add_log(1);
    let replay = folder.add_replay(1, "rpy");
    let got = Sender::new(&server.api, &store, no_sleep).finish();
    assert_eq!(
        (got.logs, got.replays, got.next),
        (count(1, 0), count(1, 0), Next::Done)
    );
    assert_eq!(
        server.runs(),
        [&log, &replay, &replay, &replay].map(String::clone)
    );
}

#[test]
fn logs_do_not_wait_for_replays() {
    let folder = Folder::new();
    let server = Server::start(|_, request| {
        if request.run().ends_with("/replay") {
            (429, r#"40000|{"error":"daily_limit"}"#)
        } else if request.run() == id(1) {
            (500, "")
        } else {
            OK
        }
    });
    let store = paired(&folder, &server);
    folder.add_log(2);
    let replay = folder.add_replay(2, "rpy");
    let mut polls = 0;
    let mut sender = Sender::new(&server.api, &store, no_sleep);
    sender.watch(|_| {
        polls += 1;
        match polls {
            // Nothing is new.
            3 => {
                assert_eq!(server.runs(), [id(2), replay.clone()]);
                folder.add_log(3);
            }
            4 => assert_eq!(server.runs()[2..], [id(3), replay.clone()]),
            _ => {}
        }
        polls == 4
    });
    // A log that failed is tried again soon, although the replays have to wait for a day.
    folder.add_log(1);
    let got = sender.round(true);
    assert!(matches!(got.next, Next::Failed(_)), "{got:?}");
}

#[test]
fn replays_add_little_when_the_server_is_down() {
    let folder = Folder::new();
    let server = Server::start(|_, _| (500, ""));
    let store = paired(&folder, &server);
    for n in 1..=6 {
        let log = folder.add_log(n);
        if n > 3 {
            store.mark(&log, Mark::Sent, "public").unwrap();
            folder.add_replay(n, "rpy");
        }
    }
    let got = Sender::new(&server.api, &store, no_sleep).round(true);
    assert!(matches!(got.next, Next::Failed(_)), "{got:?}");
    assert_eq!(server.runs().len(), 3 + 1);
}

#[test]
fn a_complete_replay_is_offered_after_a_partial_one() {
    // The server of today refuses it, and a later one may take it.
    for (answer, mark) in [
        ((409, r#"{"error":"different_replay"}"#), "rpy.refused"),
        (OK, "rpy.sent"),
    ] {
        let folder = Folder::new();
        let server = Server::start(move |n, _| if n == 2 { answer } else { OK });
        let store = paired(&folder, &server);
        folder.add_log(1);
        folder.add_replay(1, "partial.rpy");
        let mut sender = Sender::new(&server.api, &store, no_sleep);
        sender.finish();
        assert!(folder.has(1, "partial.rpy.sent") && !folder.has(1, "rpy.sent"));

        // The recorder deletes the partial one, but that can fail.
        folder.add_replay(1, "rpy");
        sender.finish();
        // As after a restart
        Sender::new(&server.api, &store, no_sleep).finish();
        assert!(folder.has(1, mark));
        let requests = server.requests.lock().unwrap();
        let states: Vec<_> = requests[1..]
            .iter()
            .map(|r| r.headers["x-replay-state"].as_str())
            .collect();
        assert_eq!(states, ["partial", "complete"]);
    }
}

#[test]
fn an_unreadable_complete_replay_is_not_replaced_by_a_partial_one() {
    let folder = Folder::new();
    let server = Server::start(|_, _| OK);
    let store = paired(&folder, &server);
    store
        .mark(&folder.add_log(1), Mark::Sent, "public")
        .unwrap();
    folder.add_replay(1, "partial.rpy");
    // Reading a folder fails, like a file that another program has locked.
    fs::create_dir(folder.run(&format!("{}.rpy", id(1)))).unwrap();
    assert_eq!(
        Sender::new(&server.api, &store, no_sleep).finish(),
        report(0, 0, Next::Done)
    );
    assert!(server.runs().is_empty());
}

const CODE: &str = r#"{"deviceCode":"secret","userCode":"ABCD","verificationUrl":"https://example.com","expiresIn":600,"interval":5}"#;

#[test]
fn pairs_after_the_approval() {
    static SLEPT: AtomicU32 = AtomicU32::new(0);
    fn sleep(time: Duration) {
        SLEPT.fetch_add(u32::try_from(time.as_secs()).unwrap(), Ordering::Relaxed);
    }
    let server = Server::start(|n, _| match n {
        0 => (200, CODE),
        1 => (400, r#"{"error":"authorization_pending"}"#),
        2 => (400, r#"{"error":"slow_down"}"#),
        3 => (429, r#"{"error":"rate_limited"}"#),
        4 => CUT,
        5 => (500, r#"{"error":"internal_error"}"#),
        _ => (200, r#"{"token":"throse_new"}"#),
    });
    let mut shown = String::new();
    let token = pair(
        &server.api,
        |code| shown = format!("{} {}", code.user_code, code.url),
        sleep,
    );
    assert_eq!(token.as_deref(), Ok("throse_new"));
    assert_eq!(shown, "ABCD https://example.com");
    // Two normal intervals, four longer ones, and the pause for the limit
    assert_eq!(SLEPT.load(Ordering::Relaxed), 2 * 5 + 4 * 10 + 60);
    let requests = server.requests.lock().unwrap();
    assert_eq!(requests[0].line, "POST /v1/device/code HTTP/1.1");
    assert!(requests[0].body.is_empty());
    assert_eq!(requests[1].line, "POST /v1/device/token HTTP/1.1");
    assert_eq!(requests[1].body, br#"{"deviceCode":"secret"}"#);
}

#[test]
fn pairing_ends_without_a_token() {
    for (body, expected) in [
        (r#"{"error":"access_denied"}"#, PairError::Denied),
        (r#"{"error":"expired_token"}"#, PairError::Expired),
        (
            r#"{"error":"invalid_grant"}"#,
            PairError::Failed("invalid_grant".into()),
        ),
    ] {
        let server = Server::start(move |n, _| if n == 0 { (200, CODE) } else { (400, body) });
        assert_eq!(pair(&server.api, |_| {}, no_sleep), Err(expected));
        assert_eq!(server.requests.lock().unwrap().len(), 2);
    }
    let server = Server::start(|_, _| (429, r#"{"error":"rate_limited"}"#));
    let got = pair(&server.api, |_| panic!("there is no code"), no_sleep);
    assert_eq!(got, Err(PairError::RateLimited));
}

#[test]
fn every_locale_has_its_own_text() {
    let text = |locale: &str| t!("send.sent", locale = locale, count = 3).into_owned();
    assert!(text("ja").contains("3 件"));
    assert!(text("en").contains("sent: 3"));
    assert!(text("zh-Hans").contains("3 条"));
}
