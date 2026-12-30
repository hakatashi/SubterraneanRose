//! Analyzes an event log. The format is defined in `packages/event-format/README.md`.
//!
//! The same log must always give the same result, so this uses no I/O, no clock and no unordered collections.

mod ffi;
mod log;

use log::{Error, Row};
use serde::Serialize;

/// Version of the definitions. 0 is the provisional analysis, which only counts rows.
pub const VERSION: u32 = 0;

#[derive(Debug, Serialize)]
pub struct Analysis {
    pub version: u32,
    #[serde(flatten)]
    pub outcome: Outcome,
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Outcome {
    Ok { summary: Summary, detail: Detail },
    Invalid,
    UnsupportedVersion,
}

/// Goes into the database.
#[derive(Debug, Default, Serialize)]
pub struct Summary {
    /// Number of rows that could not be read.
    pub skipped: u32,
    pub credits: u32,
    /// `None` if the game ended abnormally.
    pub end: Option<String>,
    pub misses: u32,
    pub bombs: u32,
    /// The first and the last frame.
    pub frames: Option<[i64; 2]>,
    pub previous: Option<String>,
}

/// Goes into the object storage.
#[derive(Debug, Default, Serialize)]
pub struct Detail {
    /// In the order of play.
    pub stages: Vec<Stage>,
}

#[derive(Debug, Serialize)]
pub struct Stage {
    pub stage: i64,
    pub frames: [i64; 2],
    pub misses: u32,
    pub bombs: u32,
}

pub fn analyze(data: &[u8]) -> Analysis {
    let outcome = match run(data) {
        Ok((summary, detail)) => Outcome::Ok { summary, detail },
        Err(Error::Invalid) => Outcome::Invalid,
        Err(Error::UnsupportedVersion) => Outcome::UnsupportedVersion,
    };
    Analysis {
        version: VERSION,
        outcome,
    }
}

fn run(data: &[u8]) -> Result<(Summary, Detail), Error> {
    let (header, mut rows) = log::read(data)?;
    let mut summary = Summary {
        previous: header.previous,
        ..Summary::default()
    };
    let mut stages: Vec<Stage> = Vec::new();
    for row in &mut rows {
        match row {
            Row::Frame { tick, stage } => {
                summary.frames = Some([summary.frames.map_or(tick, |f| f[0]), tick]);
                match stages.last_mut() {
                    Some(last) if last.stage == stage => last.frames[1] = tick,
                    _ => stages.push(Stage {
                        stage,
                        frames: [tick, tick],
                        misses: 0,
                        bombs: 0,
                    }),
                }
            }
            Row::Miss => {
                summary.misses += 1;
                if let Some(s) = stages.last_mut() {
                    s.misses += 1;
                }
            }
            Row::Bomb => {
                summary.bombs += 1;
                if let Some(s) = stages.last_mut() {
                    s.bombs += 1;
                }
            }
            Row::Credit => summary.credits += 1,
            Row::End(reason) => summary.end = Some(reason.to_owned()),
            Row::Other => {}
        }
    }
    summary.skipped = rows.skipped;
    Ok((summary, Detail { stages }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::{fs, path::Path};

    fn samples() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../event-format/samples")
    }

    fn result(data: &[u8]) -> Value {
        serde_json::to_value(analyze(data)).unwrap()
    }

    #[test]
    fn reads_every_sample_as_expected() {
        let text = fs::read_to_string(samples().join("expected.json")).unwrap();
        let expected: serde_json::Map<String, Value> = serde_json::from_str(&text).unwrap();
        assert!(!expected.is_empty());
        for (name, mut want) in expected {
            let got = result(&fs::read(samples().join(&name)).unwrap());
            let status = want.as_object_mut().unwrap().remove("status").unwrap();
            assert_eq!(got["status"], status, "{name}");
            if status == "ok" {
                assert_eq!(got["summary"], want, "{name}");
            }
        }
    }

    #[test]
    fn reads_a_log_that_ends_anywhere() {
        let data = fs::read(samples().join("gameover-continue.log")).unwrap();
        let header = data.iter().position(|&b| b == b'\n').unwrap() + 1;
        for n in header..data.len() {
            let got = result(&data[..n]);
            assert_eq!(
                (&got["status"], &got["summary"]["skipped"]),
                (&json!("ok"), &json!(0)),
                "{n}"
            );
        }
    }

    #[test]
    fn counts_per_stage() {
        let mut data = fs::read(samples().join("continued.log")).unwrap();
        data.truncate(data.iter().position(|&b| b == b'\n').unwrap() + 1);
        data.extend(b"f\t1\t1\t1\nmiss\tlives=2>1\nf\t9\t1\t9\nbomb\tpower=40>20\nf\t10\t2\t1\nmiss\tlives=1>0\n");
        assert_eq!(
            result(&data)["detail"]["stages"],
            json!([
                { "stage": 1, "frames": [1, 9], "misses": 1, "bombs": 1 },
                { "stage": 2, "frames": [10, 10], "misses": 1, "bombs": 0 },
            ])
        );
    }
}
