//! The files on this PC. The recorder writes the logs and the replays, and everything else belongs to the sender. See README.md.

use crate::api::ReplayState;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

pub enum Mark {
    /// With the public ID of the run
    Sent,
    /// With the code of the reason
    Refused,
    /// Never offered to the server, with the kind of the run
    Skipped,
}

impl Mark {
    fn extension(&self) -> &'static str {
        match self {
            Mark::Sent => "sent",
            Mark::Refused => "refused",
            Mark::Skipped => "skipped",
        }
    }
}

pub struct Store {
    local: PathBuf,
    roaming: PathBuf,
}

impl Store {
    /// `local` holds the logs and `roaming` the token.
    pub fn open(local: &Path, roaming: &Path) -> io::Result<Self> {
        fs::create_dir_all(local.join("runs"))?;
        fs::create_dir_all(roaming)?;
        Ok(Self {
            local: local.to_owned(),
            roaming: roaming.to_owned(),
        })
    }

    /// Waits for other senders. The lock ends when the file is dropped, or when the process dies.
    pub fn lock(&self) -> io::Result<File> {
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.local.join("sender.lock"))?;
        file.lock()?;
        Ok(file)
    }

    /// The runs without a mark, the oldest first, because their IDs begin with the time.
    pub fn unsent(&self) -> io::Result<Vec<String>> {
        let mut runs = self.files()?;
        runs.retain(|_, files| {
            files.contains("log")
                && !["sent", "refused", "skipped"]
                    .iter()
                    .any(|mark| files.contains(*mark))
        });
        Ok(runs.into_keys().collect())
    }

    /// The replays without a mark whose log is on the server, in the same order. A partial one only counts if there is
    /// no complete one. But a complete one counts even if the partial one was sent before, so that it is up to the
    /// server whether it wants both.
    pub fn unsent_replays(&self, partial: bool) -> io::Result<Vec<(String, ReplayState)>> {
        let replay = |files: &HashSet<String>| {
            let state = if files.contains("rpy") {
                ReplayState::Complete
            } else if partial && files.contains("partial.rpy") {
                ReplayState::Partial
            } else {
                return None;
            };
            let marked = ["sent", "refused"]
                .iter()
                .any(|mark| files.contains(&format!("{}.{mark}", extension(state))));
            (files.contains("sent") && !marked).then_some(state)
        };
        Ok(self
            .files()?
            .into_iter()
            .filter_map(|(run, files)| replay(&files).map(|state| (run, state)))
            .collect())
    }

    /// The extensions of the files of each run
    fn files(&self) -> io::Result<BTreeMap<String, HashSet<String>>> {
        let mut runs: BTreeMap<String, HashSet<String>> = BTreeMap::new();
        for entry in fs::read_dir(self.local.join("runs"))? {
            let name = entry?.file_name();
            let Some((id, extension)) = name.to_str().and_then(|n| n.split_once('.')) else {
                continue;
            };
            if is_run_id(id) {
                runs.entry(id.to_owned())
                    .or_default()
                    .insert(extension.to_owned());
            }
        }
        Ok(runs)
    }

    /// None if it cannot be read now.
    pub fn read_replay(&self, run: &str, state: ReplayState) -> Option<Vec<u8>> {
        let replay = fs::read(self.run(run, extension(state))).ok()?;
        (!replay.is_empty()).then_some(replay)
    }

    /// None while a game is still writing the log, or if it is empty because the game ended at once.
    pub fn read(&self, run: &str) -> Option<Vec<u8>> {
        let mut log = Vec::new();
        self.open_finished(run)?.read_to_end(&mut log).ok()?;
        (!log.is_empty()).then_some(log)
    }

    pub fn is_finished(&self, run: &str) -> bool {
        self.open_finished(run).is_some()
    }

    fn open_finished(&self, run: &str) -> Option<File> {
        // The recorder does not let others open the file for writing. This is how to know that it is finished.
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(self.run(run, "log"))
            .ok()
    }

    /// The existence of the file is what counts. The text is only for people.
    pub fn mark(&self, run: &str, mark: Mark, text: &str) -> io::Result<()> {
        fs::write(self.run(run, mark.extension()), format!("{text}\n"))
    }

    /// Apart from that of the log, so that the replay of a run that was sent before is still sent.
    pub fn mark_replay(
        &self,
        run: &str,
        state: ReplayState,
        mark: Mark,
        text: &str,
    ) -> io::Result<()> {
        let extension = format!("{}.{}", extension(state), mark.extension());
        fs::write(self.run(run, &extension), format!("{text}\n"))
    }

    fn run(&self, run: &str, extension: &str) -> PathBuf {
        self.local.join("runs").join(format!("{run}.{extension}"))
    }

    /// Only a token of this server, so that no other one ever gets to see it.
    pub fn token(&self, server: &str) -> Option<String> {
        let saved: Value = serde_json::from_slice(&fs::read(self.token_path()).ok()?).ok()?;
        if saved["server"] != server {
            return None;
        }
        saved["token"].as_str().map(str::to_owned)
    }

    /// Call this with the lock.
    pub fn save_token(&self, server: &str, token: &str) -> io::Result<()> {
        let new = self.roaming.join("token.json.new");
        let mut file = File::create(&new)?;
        file.write_all(
            json!({ "server": server, "token": token })
                .to_string()
                .as_bytes(),
        )?;
        file.sync_all()?;
        drop(file);
        fs::rename(new, self.token_path())
    }

    /// Call this with the lock.
    pub fn delete_token(&self) -> io::Result<()> {
        fs::remove_file(self.token_path())
    }

    fn token_path(&self) -> PathBuf {
        self.roaming.join("token.json")
    }
}

/// Of the file that the recorder writes
fn extension(state: ReplayState) -> &'static str {
    match state {
        ReplayState::Complete => "rpy",
        ReplayState::Partial => "partial.rpy",
    }
}

/// The form that the server accepts: a UUID in lowercase.
fn is_run_id(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => matches!(b, b'0'..=b'9' | b'a'..=b'f'),
        })
}
