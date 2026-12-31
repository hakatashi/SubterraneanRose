//! Sends the finished logs. The log stays on this PC in any case.

use crate::api::{Api, Upload};
use crate::store::{Mark, Store};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// How often to look for finished logs.
const POLL: Duration = Duration::from_secs(5);
/// After a failure while the game is running. Doubles each time.
const RETRY: Duration = Duration::from_secs(30);
const LONGEST_RETRY: Duration = Duration::from_secs(600);
/// After the game has ended, nobody expects a program to run for long.
const LAST_RETRY: Duration = Duration::from_secs(5);
const LAST_TRIES: u32 = 3;
/// Covers the limit per minute, but not the one per day.
const LAST_WAIT: Duration = Duration::from_secs(120);
/// The server is probably down.
const FAILURES_PER_ROUND: u32 = 3;

#[derive(Debug, PartialEq)]
pub enum Next {
    /// Everything that is finished has been sent.
    Done,
    /// This PC is not paired, so nothing was sent.
    Unpaired,
    /// The token was revoked, and has been deleted.
    Revoked,
    NotAllowed,
    Wait(Duration),
    Failed(String),
}

#[derive(Debug, PartialEq)]
pub struct Report {
    pub sent: usize,
    pub refused: usize,
    pub next: Next,
}

pub struct Sender<'a> {
    api: &'a Api,
    store: &'a Store,
    sleep: fn(Duration),
    /// Runs that need nothing more, even if the mark could not be written.
    done: HashSet<String>,
    /// Runs that failed go last, so that a few broken ones cannot hold up the others.
    failures: HashMap<String, u32>,
    /// Finished runs that were there in an earlier round.
    seen: HashSet<String>,
}

impl<'a> Sender<'a> {
    pub fn new(api: &'a Api, store: &'a Store, sleep: fn(Duration)) -> Self {
        Self {
            api,
            store,
            sleep,
            done: HashSet::new(),
            failures: HashMap::new(),
            seen: HashSet::new(),
        }
    }

    /// Tries every finished log once.
    pub fn round(&mut self) -> Report {
        let mut report = Report {
            sent: 0,
            refused: 0,
            next: Next::Done,
        };
        report.next = self
            .send_all(&mut report)
            .unwrap_or_else(|e| Next::Failed(e.to_string()));
        report
    }

    fn send_all(&mut self, report: &mut Report) -> std::io::Result<Next> {
        // Only for the round, so that the senders of two games take turns.
        let _lock = self.store.lock()?;
        let Some(token) = self.store.token(self.api.server()) else {
            return Ok(Next::Unpaired);
        };
        let mut runs = self.store.unsent()?;
        runs.retain(|run| !self.done.contains(run));
        self.seen.extend(self.new_runs(&runs));
        runs.sort_by_key(|run| self.failures.get(run).copied().unwrap_or(0));
        let mut next = Next::Done;
        let mut failures = 0;
        for run in runs {
            let Some(log) = self.store.read(&run) else {
                continue;
            };
            if is_replay(&log) {
                self.finish_run(run, Mark::Skipped, "replay")?;
                continue;
            }
            match self.api.upload(&token, &run, &log) {
                Upload::Stored(id) => {
                    report.sent += 1;
                    self.finish_run(run, Mark::Sent, &id)?;
                }
                Upload::Refused(code) => {
                    report.refused += 1;
                    self.finish_run(run, Mark::Refused, &code)?;
                }
                Upload::Revoked => {
                    self.store.delete_token()?;
                    return Ok(Next::Revoked);
                }
                Upload::NotAllowed => return Ok(Next::NotAllowed),
                Upload::Wait(time) => return Ok(Next::Wait(time)),
                Upload::Failed(reason) => {
                    *self.failures.entry(run).or_default() += 1;
                    next = Next::Failed(reason);
                    failures += 1;
                    if failures == FAILURES_PER_ROUND {
                        break;
                    }
                }
            }
        }
        Ok(next)
    }

    fn new_runs(&self, runs: &[String]) -> Vec<String> {
        runs.iter()
            .filter(|run| !self.seen.contains(*run) && self.store.is_finished(run))
            .cloned()
            .collect()
    }

    fn finish_run(&mut self, run: String, mark: Mark, text: &str) -> std::io::Result<()> {
        let marked = self.store.mark(&run, mark, text);
        self.done.insert(run);
        marked
    }

    /// Sends logs until the game has ended, and then the rest. `ended` waits for the given time at most.
    pub fn watch(&mut self, mut ended: impl FnMut(Duration) -> bool) {
        let mut resume = Instant::now();
        let mut limited = false;
        let mut retry = RETRY;
        while !ended(POLL) {
            // After a failure, a log that was just finished is still worth a try. The failure may only concern the others.
            let is_new = || {
                self.store
                    .unsent()
                    .is_ok_and(|runs| !self.new_runs(&runs).is_empty())
            };
            if Instant::now() < resume && (limited || !is_new()) {
                continue;
            }
            limited = false;
            match self.round().next {
                // The user may pair the PC while the game is running.
                Next::Done | Next::Unpaired | Next::Revoked => retry = RETRY,
                Next::NotAllowed => return,
                Next::Wait(time) => {
                    resume = Instant::now() + time;
                    limited = true;
                }
                Next::Failed(_) => {
                    resume = Instant::now() + retry;
                    retry = (retry * 2).min(LONGEST_RETRY);
                }
            }
        }
        self.finish();
    }

    /// Sends what is left, with a few tries. The next start of a game continues with the rest.
    pub fn finish(&mut self) -> Report {
        let mut total = Report {
            sent: 0,
            refused: 0,
            next: Next::Done,
        };
        let mut tries = 0;
        loop {
            let round = self.round();
            let progress = round.sent + round.refused > 0;
            total.sent += round.sent;
            total.refused += round.refused;
            total.next = round.next;
            tries = if progress { 1 } else { tries + 1 };
            let pause = match total.next {
                Next::Wait(time) if time <= LAST_WAIT => time,
                Next::Failed(_) => LAST_RETRY,
                _ => return total,
            };
            if tries >= LAST_TRIES {
                return total;
            }
            (self.sleep)(pause);
        }
    }
}

/// Whether the log is the playback of a replay, which may be someone else's, or a run that has been sent already.
/// A log with an unreadable header is not: the server keeps those too.
fn is_replay(log: &[u8]) -> bool {
    let header = log.split(|&b| b == b'\n').next().unwrap_or_default();
    let mut columns = header.split(|&b| b == b'\t');
    columns.next() == Some(b"throse-log")
        && columns
            .nth(1)
            .and_then(|json| serde_json::from_slice::<Value>(json).ok())
            .is_some_and(|header| header["kind"] == "replay")
}
