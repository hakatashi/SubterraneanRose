//! Sends the finished logs, and then the replays. The files stay on this PC in any case.

use crate::api::{Api, ReplayState, Upload};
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
    /// Like `Wait`, but all logs have been sent, and only replays are left.
    WaitWithReplays(Duration),
    Failed(String),
}

#[derive(Debug, Default, PartialEq)]
pub struct Count {
    pub sent: usize,
    pub refused: usize,
}

#[derive(Debug, PartialEq)]
pub struct Report {
    pub logs: Count,
    pub replays: Count,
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
    /// The same as `done` and `failures`, for the replays
    replays_done: HashSet<(String, ReplayState)>,
    replay_failures: HashMap<(String, ReplayState), u32>,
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
            replays_done: HashSet::new(),
            replay_failures: HashMap::new(),
        }
    }

    /// Tries every finished log and replay once. While the game is running, a partial replay can still be replaced by
    /// another one, and the server only keeps the first one of a run.
    pub fn round(&mut self, partial_replays: bool) -> Report {
        let mut report = Report {
            logs: Count::default(),
            replays: Count::default(),
            next: Next::Done,
        };
        report.next = self
            .send_all(partial_replays, &mut report)
            .unwrap_or_else(|e| Next::Failed(e.to_string()));
        report
    }

    fn send_all(&mut self, partial_replays: bool, report: &mut Report) -> std::io::Result<Next> {
        // Only for the round, so that the senders of two games take turns.
        let _lock = self.store.lock()?;
        let Some(token) = self.store.token(self.api.server()) else {
            return Ok(Next::Unpaired);
        };
        let (next, gave_up) = self.send_logs(&token, &mut report.logs)?;
        // The server is probably down, but it may also be that only these logs are broken.
        let tries = if gave_up { 1 } else { FAILURES_PER_ROUND };
        // The logs come first, because they are what counts. If one failed, it is tried again earlier than a replay
        // that has to wait for the limit of the day.
        match next {
            Next::Done | Next::Failed(_) => {
                match self.send_replays(&token, partial_replays, tries, &mut report.replays)? {
                    Next::Done => Ok(next),
                    Next::WaitWithReplays(_) | Next::Failed(_) if next != Next::Done => Ok(next),
                    other => Ok(other),
                }
            }
            _ => Ok(next),
        }
    }

    /// Also returns whether it stopped because too many logs failed.
    fn send_logs(&mut self, token: &str, count: &mut Count) -> std::io::Result<(Next, bool)> {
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
            match self.api.upload(token, &run, &log) {
                Upload::Stored(id) => {
                    count.sent += 1;
                    self.finish_run(run, Mark::Sent, &id)?;
                }
                Upload::Refused(code) => {
                    count.refused += 1;
                    self.finish_run(run, Mark::Refused, &code)?;
                }
                Upload::Revoked => {
                    self.store.delete_token()?;
                    return Ok((Next::Revoked, false));
                }
                Upload::NotAllowed => return Ok((Next::NotAllowed, false)),
                Upload::Wait(time) => return Ok((Next::Wait(time), false)),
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
        Ok((next, failures == FAILURES_PER_ROUND))
    }

    fn send_replays(
        &mut self,
        token: &str,
        partial: bool,
        tries: u32,
        count: &mut Count,
    ) -> std::io::Result<Next> {
        let mut replays = self.store.unsent_replays(partial)?;
        replays.retain(|replay| !self.replays_done.contains(replay));
        replays.sort_by_key(|replay| self.replay_failures.get(replay).copied().unwrap_or(0));
        let mut next = Next::Done;
        let mut failures = 0;
        for (run, state) in replays {
            let Some(replay) = self.store.read_replay(&run, state) else {
                continue;
            };
            let (mark, text) = match self.api.upload_replay(token, &run, state, &replay) {
                Upload::Stored(id) => {
                    count.sent += 1;
                    (Mark::Sent, id)
                }
                Upload::Refused(code) => {
                    count.refused += 1;
                    (Mark::Refused, code)
                }
                Upload::Revoked => {
                    self.store.delete_token()?;
                    return Ok(Next::Revoked);
                }
                Upload::NotAllowed => return Ok(Next::NotAllowed),
                Upload::Wait(time) => return Ok(Next::WaitWithReplays(time)),
                Upload::Failed(reason) => {
                    *self.replay_failures.entry((run, state)).or_default() += 1;
                    next = Next::Failed(reason);
                    failures += 1;
                    if failures == tries {
                        break;
                    }
                    continue;
                }
            };
            let marked = self.store.mark_replay(&run, state, mark, &text);
            self.replays_done.insert((run, state));
            marked?;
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

    /// Sends files until the game has ended, and then the rest. `ended` waits for the given time at most.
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
            match self.round(false).next {
                // The user may pair the PC while the game is running.
                Next::Done | Next::Unpaired | Next::Revoked => retry = RETRY,
                Next::NotAllowed => return,
                Next::Wait(time) => {
                    resume = Instant::now() + time;
                    limited = true;
                }
                Next::WaitWithReplays(time) => resume = Instant::now() + time,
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
            logs: Count::default(),
            replays: Count::default(),
            next: Next::Done,
        };
        let mut tries = 0;
        loop {
            let round = self.round(true);
            let mut progress = false;
            for (total, round) in [
                (&mut total.logs, round.logs),
                (&mut total.replays, round.replays),
            ] {
                progress |= round.sent + round.refused > 0;
                total.sent += round.sent;
                total.refused += round.refused;
            }
            total.next = round.next;
            tries = if progress { 1 } else { tries + 1 };
            let pause = match total.next {
                Next::Wait(time) | Next::WaitWithReplays(time) if time <= LAST_WAIT => time,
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
