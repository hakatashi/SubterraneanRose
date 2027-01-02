//! Analyzes an event log. The format is defined in `packages/event-format/README.md`.
//!
//! The same log must always give the same result, so this uses no I/O, no clock and no unordered collections.

mod category;
mod cheats;
mod consistency;
mod ffi;
mod hits;
mod life_pieces;
mod log;
mod lost_bombs;
mod sections;
mod stage;

use cheats::Cheats;
use consistency::{Checker, Inconsistency};
use hits::HitCounts;
use log::{Error, Header, Power, Row};
use sections::Table;
use serde::Serialize;
use stage::{LostPieces, Settings, Stage, StageLog};

/// Version of the definitions. **Raise it with every change of the results**, including those of the section table,
/// because the details of each version are stored in a place of their own, and support for a newer log format, because
/// only results of older versions are analyzed again. `ANALYSIS_VERSION` in `apps/web` must be the same.
pub const VERSION: u32 = 5;

#[derive(Debug, Serialize)]
pub struct Analysis {
    pub version: u32,
    #[serde(flatten)]
    pub outcome: Outcome,
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Outcome {
    // Boxed, because it is much larger than the others.
    Ok(Box<Success>),
    Invalid,
    UnsupportedVersion,
}

#[derive(Debug, Serialize)]
pub struct Success {
    pub summary: Summary,
    pub detail: Detail,
}

/// Goes into the database.
#[derive(Debug, Default, Serialize)]
pub struct Summary {
    /// Number of rows that could not be read.
    pub skipped: u32,
    /// How often frames are missing. What happened in them is not counted.
    pub gaps: u32,
    pub kind: Option<String>,
    pub credits: u32,
    /// `None` if the game ended abnormally.
    pub end: Option<String>,
    #[serde(flatten)]
    pub counts: Counts,
    /// Of the stages with a table. `None` if there is no such stage.
    pub life_pieces: Option<LostPieces>,
    /// How often the player got a life. Like the counts, without what happened in the gaps.
    pub extends: u32,
    pub reached: Option<Reached>,
    /// Whether the run went without a bomb. `None` if this is not judged for the game, the kind of run, or a run with
    /// cheats.
    pub nb: Option<Streak>,
    /// The same, without any hit either.
    pub nmnb: Option<Streak>,
    /// What thprac did to the game. `None` if the recorder did not look for it. **A run with cheats does not belong into
    /// statistics and achievements**, but one for which it is unknown does.
    pub cheats: Option<Cheats>,
    /// The number of those in the details. `None` if the game is not checked.
    pub inconsistencies: Option<u32>,
    /// The first and the last frame.
    pub frames: Option<[i64; 2]>,
    pub previous: Option<String>,
    pub game: Option<String>,
    /// The numbers that the game uses.
    pub difficulty: Option<i64>,
    pub character: Option<i64>,
    /// The equipment.
    pub shot: Option<i64>,
    /// `None` if it is not known.
    pub category: Option<String>,
    /// As the PC wrote it, in its local time.
    pub started: Option<String>,
}

/// This is about the play until the end of the run, whatever that was.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Streak {
    Kept,
    Broken {
        /// What broke it first, as far as the log tells.
        at: Moment,
        /// Something before this is missing in the log.
        maybe_earlier: bool,
    },
    /// Something is missing in the log, and the rest does not break it.
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Moment {
    /// Counts the screen updates since the start of the game.
    pub tick: i64,
    pub stage: i64,
    /// Within the stage.
    pub frame: i64,
    /// `None` if it is not known.
    pub section: Option<String>,
}

/// Where the run ended, as far as the log tells.
#[derive(Debug, Serialize)]
pub struct Reached {
    pub stage: i64,
    /// `None` if it is not known.
    pub section: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    pub misses: u32,
    pub bombs: u32,
    pub lost_bombs: LostBombs,
    /// `None` if it is not known how the game shows them.
    pub hits: Option<HitCounts>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct LostBombs {
    /// The sum over the misses for which it is known.
    pub known: u32,
    /// The number of misses for which it is not.
    pub unknown_misses: u32,
}

impl Counts {
    fn new(knows_hits: bool) -> Self {
        Self {
            hits: knows_hits.then(HitCounts::default),
            ..Self::default()
        }
    }

    fn miss(&mut self, lost_bombs: Option<u32>) {
        self.misses += 1;
        match lost_bombs {
            Some(n) => self.lost_bombs.known += n,
            None => self.lost_bombs.unknown_misses += 1,
        }
    }
}

/// Goes into the object storage.
#[derive(Debug, Serialize)]
pub struct Detail {
    /// Version of the section table. `None` if there is none for this game.
    pub sections_version: Option<u32>,
    /// The unit of the power below.
    pub power: Option<Power>,
    /// In the order of play.
    pub stages: Vec<Stage>,
    pub misses: Vec<Miss>,
    pub bombs: Vec<Bomb>,
    /// Those that were not misses.
    pub hits: Vec<Hit>,
    pub inconsistencies: Vec<Inconsistency>,
}

#[derive(Debug, Serialize)]
pub struct Hit {
    #[serde(flatten)]
    pub at: Moment,
    pub outcome: hits::Outcome,
}

#[derive(Debug, Serialize)]
pub struct Bomb {
    /// Counts the screen updates since the start of the game.
    pub tick: i64,
    pub stage: i64,
    /// Within the stage.
    pub frame: i64,
    /// `None` if it is not known.
    pub section: Option<String>,
    /// Before the bomb.
    pub power: Option<i64>,
    /// Whether the player was already hit. `None` if it is not known.
    pub deathbomb: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct Miss {
    /// Counts the screen updates since the start of the game.
    pub tick: i64,
    pub stage: i64,
    /// Within the stage.
    pub frame: i64,
    /// `None` if it is not known.
    pub section: Option<String>,
    /// Before the miss.
    pub power: Option<i64>,
    /// After the miss.
    pub lives: Option<i64>,
    pub lost_bombs: Option<u32>,
}

pub fn analyze(data: &[u8]) -> Analysis {
    let outcome = match run(data) {
        Ok((summary, detail)) => Outcome::Ok(Box::new(Success { summary, detail })),
        Err(Error::Invalid) => Outcome::Invalid,
        Err(Error::UnsupportedVersion) => Outcome::UnsupportedVersion,
    };
    Analysis {
        version: VERSION,
        outcome,
    }
}

/// `None` if it is not known.
fn lost_bombs(header: &Header, miss: &log::Miss) -> Option<u32> {
    match header.game.as_deref() {
        Some("th11") => lost_bombs::th11(header.power?, miss),
        _ => None,
    }
}

/// Whether the run went without the events for which `first` looks.
fn streak(stages: &[StageLog], first: impl Fn(&StageLog) -> Option<stage::Break>) -> Streak {
    let mut missing = false;
    for s in stages {
        if let Some(b) = first(s) {
            return Streak::Broken {
                at: b.at,
                maybe_earlier: missing || b.maybe_earlier,
            };
        }
        missing |= s.unseen;
    }
    if missing || stages.is_empty() {
        Streak::Unknown
    } else {
        Streak::Kept
    }
}

/// Extra is stage 7.
fn is_first_stage(stage: i64) -> bool {
    matches!(stage, 1 | 7)
}

/// Whether the run began with a new game. Nobody claims an achievement for practice or after a continue.
fn is_judged(header: &Header, stages: &[StageLog]) -> bool {
    match header.kind.as_deref() {
        Some("full") => true,
        // Those of a continued run begin later.
        Some("replay") => stages.first().is_some_and(|s| is_first_stage(s.stage)),
        _ => false,
    }
}

/// Without an end, the game may have gone on for any time. The recorder also writes "unknown" if it missed the end, but
/// for a replay this is the usual end.
fn ends_early(header: &Header, summary: &Summary) -> bool {
    match summary.end.as_deref() {
        None => true,
        Some(end) => end == "unknown" && header.kind.as_deref() != Some("replay"),
    }
}

fn run(data: &[u8]) -> Result<(Summary, Detail), Error> {
    let (header, mut rows) = log::read(data)?;
    let table = header.game.as_deref().and_then(Table::of);
    let th11 = header.game.as_deref() == Some("th11");
    let settings = Settings {
        knows_hits: th11,
        bomb_power: header.power.filter(|_| th11).map(|p| p.unit),
        difficulty: header.difficulty,
        character: header.character,
        shot: header.shot,
    };
    let mut summary = Summary::default();
    let mut stages: Vec<StageLog> = Vec::new();
    let mut misses: Vec<Miss> = Vec::new();
    let mut bombs: Vec<Bomb> = Vec::new();
    let mut hits: Vec<Hit> = Vec::new();
    let mut checker = header.power.filter(|_| th11).map(Checker::new);
    // Not only in the first stage, because practice and continued runs begin in any.
    let mut begins_late = false;
    let mut finder = cheats::Finder::new(&header);
    while let Some(row) = rows.next() {
        if rows.skipped > summary.skipped {
            summary.skipped = rows.skipped;
            if let Some(s) = stages.last_mut() {
                s.damage();
            }
            if let Some(c) = &mut checker {
                c.forget();
            }
        }
        if let Row::Frame { tick, stage, frame } = row {
            summary.frames = Some([summary.frames.map_or(tick, |f| f[0]), tick]);
            if let Some(s) = stages.last_mut() {
                s.finish_frame(&mut misses, &mut bombs, &mut hits);
                if s.stage != stage {
                    s.finish_hit(&mut hits);
                }
            }
            if let Some(c) = &mut checker {
                c.finish_frame();
                c.begin_frame(tick, stage, frame);
            }
            if stages.last().is_none_or(|s| s.stage != stage) {
                let first = stages.is_empty();
                let full = header.kind.as_deref() == Some("full");
                begins_late |= first && (frame != 1 || full && !is_first_stage(stage));
                let table = table.as_ref().and_then(|t| t.stage(stage));
                let mut new = StageLog::new(stage, tick, table, settings);
                // If the recorder lost the end of the run before this one, it does not say that the beginning is missing.
                new.unseen = first && !(is_first_stage(stage) && frame == 1);
                stages.push(new);
            }
            if let Some(s) = stages.last_mut() {
                s.begin_frame(tick, frame);
            }
            continue;
        }
        match &row {
            Row::Credit => {
                summary.credits += 1;
                finder.over = false;
            }
            Row::CreditEnd => finder.over = true,
            Row::Thprac(thprac) => finder.add(thprac),
            Row::End(reason) => summary.end = Some((*reason).to_owned()),
            Row::Bomb(_) => summary.counts.bombs += 1,
            Row::Gap => {
                summary.gaps += 1;
                // The end of the stage before is missing too, if this is the first frame of a stage.
                if let [.., before, now] = &mut stages[..]
                    && now.is_first_frame()
                {
                    before.lose_last_frames();
                }
            }
            _ => {}
        }
        let Some(s) = stages.last_mut() else { continue };
        if let Some(c) = &mut checker {
            match &row {
                Row::Gap => c.forget(),
                Row::Rewind => c.rewind(),
                Row::Lives(lives) => c.lives(*lives),
                Row::LifePieces(pieces) => c.life_pieces(*pieces),
                Row::Sample { power } => c.sample(*power),
                Row::Miss(miss) => c.miss(miss, s.after_gap()),
                Row::Bomb(bomb) => c.bomb(bomb, s.after_gap()),
                _ => {}
            }
        }
        match row {
            Row::Gap => s.gap(),
            Row::Rewind => s.rewind(),
            Row::Ecl { file, layout } => s.tracker.set_layout(file, layout),
            Row::Main(main) => s.tracker.set_main(main),
            Row::Boss { slot, boss } => s.tracker.set_boss(slot, boss),
            Row::Bomb(bomb) => s.bomb(&bomb),
            Row::Lives(lives) => s.lives(lives),
            Row::LifePieces(pieces) => s.life_pieces(pieces),
            Row::BossTimeout(timed_out) => s.timeout(timed_out),
            Row::Timer(rest) => s.timer(rest),
            Row::Spell(spell) => s.spell(spell),
            Row::Player(state) => s.hits.set_player(state),
            Row::Bombing(state) => s.hits.set_bombing(state),
            Row::Sample { power } => s.sample(power),
            Row::Miss(miss) => {
                // After a gap, the power may be that of long before the miss.
                let lost = lost_bombs(&header, &miss).filter(|_| !s.after_gap());
                summary.counts.miss(lost);
                s.miss(&miss, lost);
            }
            _ => {}
        }
    }
    if let Some(s) = stages.last_mut() {
        // Rows after the end are unreadable by definition, but nothing is missing then.
        if summary.end.is_none() && rows.skipped > summary.skipped {
            s.damage();
        }
        s.finish_frame(&mut misses, &mut bombs, &mut hits);
        s.finish_hit(&mut hits);
        if ends_early(&header, &summary) {
            s.lose_last_frames();
        }
    }
    if let Some(c) = &mut checker {
        c.finish_frame();
    }
    let inconsistencies = checker.map(|c| c.found);
    summary.inconsistencies = inconsistencies
        .as_ref()
        .map(|i| i.len().try_into().unwrap_or(u32::MAX));
    if th11 {
        let mut counts = HitCounts::default();
        for hit in &hits {
            counts.add(hit.outcome);
        }
        summary.counts.hits = Some(counts);
    }
    summary.cheats = finder.finish(
        begins_late || ends_early(&header, &summary) || summary.gaps > 0 || rows.skipped > 0,
    );
    let cheated = matches!(summary.cheats, Some(Cheats::Used { .. }));
    if th11 && !cheated && is_judged(&header, &stages) {
        summary.nb = Some(streak(&stages, |s| s.first_bomb.clone()));
        summary.nmnb = Some(streak(&stages, |s| s.first_hit_or_bomb()));
    }
    summary.skipped = rows.skipped;
    summary.reached = stages.last().map(|s| Reached {
        stage: s.stage,
        section: s.section(),
    });
    summary.extends = stages.iter().map(StageLog::extends).sum();
    let count = stages.len();
    let stages = stages.into_iter().enumerate();
    let stages: Vec<_> = stages.map(|(i, s)| s.result(i + 1 < count)).collect();
    summary.life_pieces = stages
        .iter()
        .filter_map(|s| s.life_pieces)
        .reduce(|a, b| LostPieces {
            timeout: a.timeout + b.timeout,
            uncollected: a.uncollected + b.uncollected,
            unknown: a.unknown + b.unknown,
        });
    let detail = Detail {
        sections_version: table.as_ref().map(|t| t.version),
        power: header.power,
        stages,
        misses,
        bombs,
        hits,
        inconsistencies: inconsistencies.unwrap_or_default(),
    };
    summary.category = category::of(&header);
    summary.game = header.game;
    summary.difficulty = header.difficulty;
    summary.character = header.character;
    summary.shot = header.shot;
    summary.started = header.started;
    summary.kind = header.kind;
    summary.previous = header.previous;
    Ok((summary, detail))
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
            // The samples only say what every reader has to find.
            for (key, want) in want.as_object().unwrap() {
                assert_eq!(got["summary"][key], *want, "{name}: {key}");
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

    /// A log of th11 on Normal with Reimu A, followed by these rows.
    fn log(rows: &str) -> Vec<u8> {
        let mut data = fs::read(samples().join("gameover-continue.log")).unwrap();
        data.truncate(data.iter().position(|&b| b == b'\n').unwrap() + 1);
        data.extend(rows.as_bytes());
        data
    }

    fn section<'a>(stage: &'a Value, id: &str) -> &'a Value {
        let all = stage["sections"].as_array().unwrap();
        all.iter().find(|s| s["id"] == id).unwrap()
    }

    const STAGE_1: &str = "f\t1\t1\t1\necl\t0\t6bc4608d\necl\t1\t052a4afc\nmain\t0\t68240\t1.000\n";

    #[test]
    fn tells_zero_not_passed_and_unknown_apart() {
        let rows = "f\t9\t1\t9\nmiss\tlives=2>1\tpower=45\nf\t20\t1\t20\nmain\t0\t68393\t1.000\nend\ttitle\n";
        let got = result(&log(&format!("{STAGE_1}{rows}")));
        let stage = &got["detail"]["stages"][0];
        assert_eq!(stage["complete"], true);
        assert_eq!(
            section(stage, "th11-1-chapter-1"),
            &json!({
                "id": "th11-1-chapter-1", "passed": true, "incomplete": false, "misses": 1, "bombs": 0,
                "lost_bombs": { "known": 2, "unknown_misses": 0 }, "visits": [[1, 19]], "hidden": [], "length": 19,
                "hits": { "deathbombs": 0, "shielded": 0, "unknown": 0 },
                "spell": null, "life_piece": null, "power_start": null, "power_gained": null,
            })
        );
        let second = section(stage, "th11-1-chapter-2");
        assert_eq!(
            (&second["passed"], &second["misses"]),
            (&json!(true), &json!(0))
        );
        assert_eq!(section(stage, "th11-1-boss-1")["passed"], false);
        // It only exists on Hard and Lunatic.
        let ids = stage["sections"].as_array().unwrap();
        assert!(ids.iter().all(|s| s["id"] != "th11-1-midboss-3-hl"));
    }

    #[test]
    fn does_not_assign_what_it_cannot_know() {
        let miss = "f\t9\t1\t9\nmiss\tlives=2>1\tpower=20\nf\t90\t1\t90\n";
        let scripts = "main\t0\t68240\t1.000\n";
        for (name, start) in [
            (
                "another file",
                "f\t1\t1\t1\necl\t0\t00000000\nmain\t0\t68240\t1.000\n",
            ),
            ("no file", "f\t1\t1\t1\nmain\t0\t68240\t1.000\n"),
            ("no script", "f\t1\t1\t1\necl\t0\t6bc4608d\n"),
            (
                "an unreadable row",
                &format!("f\t1\t1\t1\necl\t0\t6bc4608d\n{scripts}main\t0\n"),
            ),
            (
                "an unreadable boss",
                &format!("f\t1\t1\t1\necl\t0\t6bc4608d\n{scripts}boss\t0\t-\t-\n"),
            ),
        ] {
            let got = result(&log(&format!("{start}{miss}")));
            let stage = &got["detail"]["stages"][0];
            assert_eq!(got["detail"]["misses"][0]["section"], Value::Null, "{name}");
            assert_eq!(stage["unassigned"]["misses"], 1, "{name}");
            // The run and the stage still have it.
            assert_eq!(got["summary"]["misses"], 1, "{name}");
            assert_eq!(
                got["summary"]["lost_bombs"],
                json!({ "known": 1, "unknown_misses": 0 }),
                "{name}"
            );
            assert_eq!(
                (&stage["misses"], &stage["complete"]),
                (&json!(1), &json!(false))
            );
            assert_eq!(
                section(stage, "th11-1-boss-1")["passed"],
                Value::Null,
                "{name}"
            );
        }
    }

    #[test]
    fn does_not_assign_the_time_before_the_script_appears() {
        let start = STAGE_1.replace("0\t68240\t1.000", "-\t-\t-");
        let got = result(&log(&format!(
            "{start}f\t31\t1\t1\nrewind\t30\nmain\t0\t68240\t1.000\nf\t40\t1\t10\nend\ttitle\n"
        )));
        let stage = &got["detail"]["stages"][0];
        assert_eq!(stage["complete"], true);
        let first = section(stage, "th11-1-chapter-1");
        assert_eq!(
            (&first["visits"], &first["incomplete"]),
            (&json!([[1, 10]]), &json!(false))
        );
    }

    #[test]
    fn does_not_know_the_lost_bombs_of_some_misses() {
        for (name, rows) in [
            ("power", "f\t9\t1\t9\nmiss\tlives=2>1\tpower=-\n"),
            ("lives", "f\t9\t1\t9\nmiss\tlives=2>-\tpower=20\n"),
            ("no values", "f\t9\t1\t9\nmiss\n"),
            ("gap", "f\t9\t1\t9\ngap\t2\nmiss\tlives=2>1\tpower=20\n"),
        ] {
            let got = result(&log(&format!("{STAGE_1}{rows}")));
            assert_eq!(
                (&got["summary"]["misses"], &got["summary"]["lost_bombs"]),
                (&json!(1), &json!({ "known": 0, "unknown_misses": 1 })),
                "{name}"
            );
            assert_eq!(got["detail"]["misses"][0]["lost_bombs"], Value::Null);
        }
    }

    #[test]
    fn does_not_assign_what_may_have_happened_during_a_gap() {
        let rows = "f\t60\t1\t60\ngap\t9\nmain\t0\t68393\t1.000\nmiss\tlives=2>1\tpower=20\nbomb\nf\t70\t1\t70\nend\ttitle\n";
        let got = result(&log(&format!("{STAGE_1}{rows}")));
        let stage = &got["detail"]["stages"][0];
        assert_eq!(got["detail"]["misses"][0]["section"], Value::Null);
        for (key, want) in [("misses", 1), ("bombs", 1)] {
            assert_eq!(stage["unassigned"][key], want);
            assert_eq!(stage[key], want);
        }
    }

    #[test]
    fn does_not_know_what_follows_an_unfinished_log() {
        let play = format!("{STAGE_1}f\t90\t1\t90\n");
        for (name, kind, end, complete) in [
            ("no end", "full", "", false),
            ("an unreadable last row", "full", "main\t0\n", false),
            ("an end that was missed", "full", "end\tunknown\n", false),
            ("a normal end", "full", "end\ttitle\n", true),
            ("rows after the end", "full", "end\ttitle\nmain\t0\n", true),
            // Every replay ends like this, except for a game over.
            ("a replay", "replay", "end\tunknown\n", true),
        ] {
            let text = String::from_utf8(log(&format!("{play}{end}"))).unwrap();
            let text = text.replacen("\"full\"", &format!("\"{kind}\""), 1);
            let got = result(text.as_bytes());
            let stage = &got["detail"]["stages"][0];
            let next = &section(stage, "th11-1-chapter-2")["passed"];
            let want = if complete { json!(false) } else { Value::Null };
            assert_eq!(
                (&stage["complete"], next),
                (&json!(complete), &want),
                "{name}"
            );
        }
    }

    #[test]
    fn uses_the_power_before_the_miss() {
        for (power, lost) in [("45", 2), ("39>40", 2), ("40>0", 2), ("19", 0)] {
            let rows = format!("{STAGE_1}f\t9\t1\t9\nmiss\tlives=2>1\tpower={power}\n");
            let got = result(&log(&rows));
            assert_eq!(got["detail"]["misses"][0]["lost_bombs"], lost, "{power}");
        }
    }

    #[test]
    fn counts_other_games_without_sections() {
        let text = String::from_utf8(log("f\t1\t1\t1\nmiss\tlives=2>1\tpower=20\n")).unwrap();
        let got = result(text.replacen("\"th11\"", "\"th99\"", 1).as_bytes());
        let stage = &got["detail"]["stages"][0];
        assert_eq!(got["detail"]["sections_version"], Value::Null);
        assert_eq!(
            (&stage["sections"], &stage["misses"]),
            (&Value::Null, &json!(1))
        );
        assert_eq!(got["summary"]["lost_bombs"]["unknown_misses"], 1);
        for key in ["hits", "nb", "nmnb", "inconsistencies"] {
            assert_eq!(got["summary"][key], Value::Null);
        }
    }

    #[test]
    fn never_guesses_the_category() {
        let sample = String::from_utf8(log("")).unwrap();
        let category = |from: &str, to: &str| {
            assert!(sample.contains(from));
            let got = result(sample.replacen(from, to, 1).as_bytes());
            assert_eq!(got["status"], "ok");
            got["summary"]["category"].clone()
        };
        assert_eq!(category("", ""), "th11.normal.reimu-a");
        // Users' data refers to these.
        for (i, name) in ["easy", "normal", "hard", "lunatic", "extra"]
            .iter()
            .enumerate()
        {
            assert_eq!(
                category("\"difficulty\":1", &format!("\"difficulty\":{i}")),
                format!("th11.{name}.reimu-a")
            );
        }
        // A run that starts at a later stage belongs to the same one.
        assert_eq!(category("\"full\"", "\"continued\""), "th11.normal.reimu-a");
        for (from, to) in [
            ("\"th11\"", "\"th99\""),
            ("\"th11\"", "null"),
            ("\"difficulty\":1", "\"difficulty\":5"),
            ("\"difficulty\":1", "\"difficulty\":-1"),
            ("\"difficulty\":1", "\"difficulty\":null"),
            ("\"character\":0", "\"character\":2"),
            ("\"shot\":0", "\"shot\":3"),
        ] {
            assert_eq!(category(from, to), Value::Null, "{to}");
        }
    }

    /// A log of Marisa C or Reimu A with these rows after the first frame, in which nothing happens.
    fn with_state(character: &str, kind: &str, rows: &str) -> Value {
        let (character, shot) = if character == "marisa-c" {
            (1, 2)
        } else {
            (0, 0)
        };
        let text = log(&format!("{STAGE_1}player\t1\nbombing\t0\n{rows}"));
        let text = String::from_utf8(text).unwrap();
        let text = text
            .replacen("\"full\"", &format!("\"{kind}\""), 1)
            .replacen("\"character\":0", &format!("\"character\":{character}"), 1)
            .replacen("\"shot\":0", &format!("\"shot\":{shot}"), 1);
        result(text.as_bytes())
    }

    #[test]
    fn tells_what_became_of_a_hit() {
        const BOMB: &str = "f\t8\t1\t8\nbombing\t1\nbomb\tplayer=1\n";
        let hit = "f\t9\t1\t9\nplayer\t4\n";
        let next = "f\t10\t1\t10\n";
        for (name, character, rows, want) in [
            (
                "a miss",
                "marisa-c",
                format!("{hit}f\t17\t1\t17\nplayer\t2\nmiss\tplayer=4>2\n"),
                json!([]),
            ),
            (
                "a deathbomb",
                "reimu-a",
                format!("{hit}{next}player\t1\nbombing\t1\nbomb\tplayer=4>1\n"),
                json!([[9, "deathbomb"]]),
            ),
            (
                "a shield",
                "marisa-c",
                format!("{BOMB}{hit}{next}player\t1\n"),
                json!([[9, "shielded"]]),
            ),
            // This was no deathbomb, because the bomb came first.
            (
                "a hit in the frame of the bomb",
                "marisa-c",
                format!("f\t9\t1\t9\nplayer\t4\nbombing\t1\nbomb\tplayer=1>4\n{next}player\t1\n"),
                json!([[9, "shielded"]]),
            ),
            (
                "a hit in the frame of a deathbomb",
                "marisa-c",
                format!("{hit}{next}bombing\t1\nbomb\tplayer=4\nf\t11\t1\t11\nplayer\t1\n"),
                json!([[9, "deathbomb"], [10, "shielded"]]),
            ),
            (
                "a bomb without a shield",
                "reimu-a",
                format!("{BOMB}{hit}{next}player\t1\n"),
                json!([[9, "unknown"]]),
            ),
            (
                "no bomb",
                "marisa-c",
                format!("{hit}{next}player\t1\n"),
                json!([[9, "unknown"]]),
            ),
            (
                "the end of the run",
                "marisa-c",
                hit.to_owned(),
                json!([[9, "unknown"]]),
            ),
            (
                "the end of the stage",
                "marisa-c",
                format!("{hit}f\t10\t2\t1\nplayer\t1\nbombing\t0\n"),
                json!([[9, "unknown"]]),
            ),
            (
                "a gap",
                "marisa-c",
                format!("{BOMB}{hit}f\t12\t1\t12\ngap\t9\nplayer\t1\nbombing\t1\n"),
                json!([[9, "unknown"]]),
            ),
            (
                "an unreadable row",
                "marisa-c",
                format!("{BOMB}{hit}keys\n{next}player\t1\n"),
                json!([[9, "unknown"]]),
            ),
        ] {
            let got = with_state(character, "full", &format!("{rows}end\ttitle\n"));
            let found: Vec<_> = got["detail"]["hits"]
                .as_array()
                .unwrap()
                .iter()
                .map(|h| json!([h["frame"], h["outcome"]]))
                .collect();
            assert_eq!(json!(found), want, "{name}");
            // Every hit breaks it, whatever became of it.
            assert_eq!(got["summary"]["nmnb"]["state"], "broken", "{name}");
            let bombs = &got["detail"]["bombs"];
            let nb = if bombs == &json!([]) {
                "kept"
            } else {
                "broken"
            };
            if got["summary"]["gaps"] == 0 && got["summary"]["skipped"] == 0 {
                assert_eq!(got["summary"]["nb"]["state"], nb, "{name}");
            }
        }
    }

    #[test]
    fn judges_only_what_the_log_shows() {
        let kept = json!({ "state": "kept" });
        let unknown = json!({ "state": "unknown" });
        for (name, kind, rows, want) in [
            ("a full run", "full", "end\tclear\n", &kept),
            ("a replay", "replay", "end\tunknown\n", &kept),
            ("a continued run", "continued", "end\tclear\n", &Value::Null),
            ("practice", "practice", "end\tclear\n", &Value::Null),
            ("no end", "full", "", &unknown),
            (
                "a gap",
                "full",
                "f\t9\t1\t9\ngap\t2\nplayer\t1\nbombing\t0\nend\tclear\n",
                &unknown,
            ),
            ("an unreadable row", "full", "keys\nend\tclear\n", &unknown),
            (
                "an unreadable state",
                "full",
                "player\t-\nend\tclear\n",
                &unknown,
            ),
        ] {
            let got = with_state("reimu-a", kind, rows);
            assert_eq!(got["summary"]["nb"], *want, "{name}");
            assert_eq!(got["summary"]["nmnb"], *want, "{name}");
        }
        // The replay of a continued run.
        let text = "f\t1\t2\t1\nplayer\t1\nbombing\t0\nend\tunknown\n";
        let text = String::from_utf8(log(text)).unwrap();
        let got = result(text.replacen("\"full\"", "\"replay\"", 1).as_bytes());
        assert_eq!(got["summary"]["nb"], Value::Null);
        // The beginning is missing, although there is no gap in the log.
        for start in ["f\t1\t1\t3000\n", "f\t1\t3\t1\n"] {
            let got = result(&log(&format!("{start}player\t1\nbombing\t0\nend\tclear\n")));
            assert_eq!(got["summary"]["nb"], unknown, "{start}");
            assert_eq!(got["summary"]["nmnb"], unknown, "{start}");
        }
        // A bomb after a gap: there may have been another one before.
        let rows =
            "f\t9\t1\t9\ngap\t2\nplayer\t1\nbombing\t0\nf\t10\t1\t10\nbomb\tplayer=1\nend\tclear\n";
        let got = with_state("reimu-a", "full", rows);
        for key in ["nb", "nmnb"] {
            let got = &got["summary"][key];
            assert_eq!(got["at"]["frame"], 10);
            assert_eq!(got["maybe_earlier"], true);
        }
    }

    #[test]
    fn tells_whether_cheats_were_used() {
        let row = |version: &str, on: &str| {
            let all = cheats::NAMES.map(|n| {
                let value = on.split(' ').find_map(|o| o.strip_prefix(n));
                format!("\t{n}={}", value.map_or("0", |v| &v[1..]))
            });
            format!("tool\tthprac\tversion={version}{}\n", all.concat())
        };
        let later = "f\t9\t1\t9\n";
        let none = json!({ "state": "none" });
        let unknown = json!({ "state": "unknown" });
        let used = |names: &[&str]| json!({ "state": "used", "names": names });
        let good = row("2.3.1.1", "");
        for (name, detects, there, rows, want) in [
            ("an old recorder", false, false, String::new(), &Value::Null),
            (
                "an old recorder with thprac",
                false,
                true,
                String::new(),
                &Value::Null,
            ),
            ("no thprac", true, false, String::new(), &none),
            (
                "a gap without thprac",
                true,
                false,
                format!("{later}gap\t2\n"),
                &none,
            ),
            ("nothing used", true, true, good.clone(), &none),
            (
                "the oldest known version",
                true,
                true,
                row("2.2.0.0", ""),
                &none,
            ),
            (
                "an older version",
                true,
                true,
                row("2.0.0.102", ""),
                &unknown,
            ),
            ("a newer version", true, true, row("2.10.0.0", ""), &unknown),
            ("no version", true, true, row("-", ""), &unknown),
            (
                "unknown code",
                true,
                true,
                row("2.3.1.1", "time=-"),
                &unknown,
            ),
            (
                "a missing value",
                true,
                true,
                "tool\tthprac\tversion=2.3.1.1\n".into(),
                &unknown,
            ),
            (
                "a gap",
                true,
                true,
                format!("{good}{later}gap\t2\n"),
                &unknown,
            ),
            (
                "an unreadable row",
                true,
                true,
                format!("{good}keys\n"),
                &unknown,
            ),
            (
                "used for a while",
                true,
                true,
                format!("{}{later}{good}", row("2.3.1.1", "bomb=1 invincible=1")),
                &used(&["invincible", "bomb"]),
            ),
            (
                "used in the menu after the end",
                true,
                true,
                format!(
                    "{good}{later}credit_end\t1\tgameover\n{}",
                    row("2.3.1.1", "lives=1")
                ),
                &none,
            ),
            (
                "used after a continue",
                true,
                true,
                format!(
                    "{good}{later}credit_end\t1\tgameover\ncredit\t2\t1\n{}",
                    row("2.3.1.1", "lives=1")
                ),
                &used(&["lives"]),
            ),
            (
                "used with a newer version",
                true,
                true,
                row("3.0.0.0", "power=1"),
                &used(&["power"]),
            ),
            (
                "the same change without thprac",
                true,
                false,
                row("-", "lives=1"),
                &used(&["lives"]),
            ),
            (
                "another tool",
                true,
                false,
                "tool\tother\tlives=1\n".into(),
                &none,
            ),
        ] {
            let text = String::from_utf8(log(&format!("{STAGE_1}{rows}end\tclear\n"))).unwrap();
            let text = if detects {
                text.replacen("\"tools\"", "\"detects\":[\"thprac\"],\"tools\"", 1)
            } else {
                text
            };
            let tools = if there {
                "\"tools\":[\"thprac\"]"
            } else {
                "\"tools\":[]"
            };
            let got = result(text.replacen("\"tools\":[]", tools, 1).as_bytes());
            assert_eq!(got["summary"]["cheats"], *want, "{name}");
            // Nobody claims an achievement with cheats.
            let cheated = want["state"] == "used";
            assert_eq!(got["summary"]["nmnb"].is_null(), cheated, "{name}");
        }
    }

    #[test]
    fn does_not_know_the_cheats_if_the_start_or_the_end_is_missing() {
        let row = "tool\tthprac\tversion=2.3.1.1\tinvincible=0\tlives=0\tpower=0\ttime=0\tbomb=0\n";
        for (name, kind, start, end, want) in [
            ("complete", "full", "1\t1", "end\ttitle\n", "none"),
            (
                "practice of a later stage",
                "thprac",
                "4\t1",
                "end\ttitle\n",
                "none",
            ),
            (
                "a continued run",
                "continued",
                "2\t1",
                "end\ttitle\n",
                "none",
            ),
            ("a replay", "replay", "1\t1", "end\tunknown\n", "none"),
            ("a late start", "full", "1\t3000", "end\ttitle\n", "unknown"),
            (
                "a start in a later stage",
                "full",
                "3\t1",
                "end\ttitle\n",
                "unknown",
            ),
            ("no end", "full", "1\t1", "", "unknown"),
            (
                "an end that was missed",
                "full",
                "1\t1",
                "end\tunknown\n",
                "unknown",
            ),
        ] {
            for (row, want) in [(row, want), ("", "none")] {
                let text = String::from_utf8(log(&format!("f\t1\t{start}\n{row}{end}"))).unwrap();
                let text = text
                    .replacen("\"full\"", &format!("\"{kind}\""), 1)
                    .replacen("\"tools\"", "\"detects\":[\"thprac\"],\"tools\"", 1);
                let got = result(text.as_bytes());
                assert_eq!(got["summary"]["cheats"]["state"], want, "{name}");
            }
        }
    }

    #[test]
    fn reports_what_nothing_explains() {
        let rows = "lives\t2\nlife_pieces\t0\nf\t9\t1\t9\nlives\t1\nend\ttitle\n";
        let got = result(&log(&format!("{STAGE_1}{rows}")));
        assert_eq!(got["summary"]["inconsistencies"], 1);
        assert_eq!(
            got["detail"]["inconsistencies"],
            json!([{ "tick": 9, "stage": 1, "frame": 9, "kind": "lives_lost" }])
        );
    }

    #[test]
    fn keeps_the_lives_and_the_power_over_time() {
        let text = String::from_utf8(log(
            "f\t1\t1\t1\necl\t0\t6bc4608d\necl\t1\t052a4afc\nmain\t0\t68240\t1.000\nlives\t2\nlife_pieces\t4\n\
             sample\t50\n\
             f\t9\t1\t9\nbomb\tpower=52>32\nsample\t32\n\
             f\t19\t1\t19\nmiss\tlives=2>1\tpower=35\nlives\t1\n\
             f\t29\t1\t29\nsample\t7\n\
             f\t39\t1\t39\nlives\t2\nlife_pieces\t0\nsample\t7\n\
             f\t49\t1\t49\ngap\t39\nbomb\tpower=7>60\nlives\t2\nlife_pieces\t3\nsample\t60\n\
             end\ttitle\n",
        ))
        .unwrap();
        let header: Value =
            serde_json::from_str(text.split('\t').nth(2).unwrap().lines().next().unwrap()).unwrap();
        let columns = header["sample"].to_string();
        let got = result(text.replacen(&columns, "[\"power\"]", 1).as_bytes());
        let stage = &got["detail"]["stages"][0];
        assert_eq!(
            stage["lives"],
            json!([[1, 2, 4], [19, 1, 4], [39, 2, 0], [49, 2, 3]])
        );
        assert_eq!(stage["power"], json!([[1, 50], [9, 32], [29, 7], [49, 60]]));
        assert_eq!(
            (&stage["gaps"], &stage["lives_at_end"]),
            (&json!([[39, 49]]), &json!([2, 3]))
        );
        // What changed in the gap is not counted.
        assert_eq!(got["summary"]["extends"], 1);
        let bombs = &got["detail"]["bombs"];
        assert_eq!(
            [&bombs[0]["power"], &bombs[1]["power"], &bombs[1]["section"]],
            [&json!(52), &Value::Null, &Value::Null]
        );
        let first = section(stage, "th11-1-chapter-1");
        assert_eq!(first["power_gained"], Value::Null);
        // Without the gap: 2 before the bomb, 3 before the miss, and 7 after it.
        let text = text.split("f\t49").next().unwrap().to_owned() + "end\ttitle\n";
        let got = result(text.replacen(&columns, "[\"power\"]", 1).as_bytes());
        let first = section(&got["detail"]["stages"][0], "th11-1-chapter-1");
        assert_eq!(
            (&first["power_start"], &first["power_gained"]),
            (&json!(50), &json!(12))
        );
    }

    #[test]
    fn does_not_know_the_end_of_an_unfinished_stage() {
        let rows = "lives\t2\nlife_pieces\t0\nf\t90\t1\t90\n";
        let got = result(&log(&format!("{STAGE_1}{rows}")));
        assert_eq!(got["detail"]["stages"][0]["lives_at_end"], Value::Null);
        // All seven places may have been passed since.
        let lost = json!({ "timeout": 0, "uncollected": 0, "unknown": 7 });
        assert_eq!(got["summary"]["life_pieces"], lost);
        let got = result(&log(&format!("{STAGE_1}{rows}end\ttitle\n")));
        assert_eq!(got["detail"]["stages"][0]["lives_at_end"], json!([2, 0]));
        assert_eq!(got["summary"]["life_pieces"]["unknown"], 0);
        assert_eq!(
            got["summary"]["reached"],
            json!({ "stage": 1, "section": "th11-1-chapter-1" })
        );
    }

    /// The plays in `golden/`, whose results were checked by hand. See its README.
    fn golden() -> Vec<(String, String)> {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("golden");
        let mut found: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .map(|f| f.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "log"))
            .map(|p| {
                let name = p.file_stem().unwrap().to_str().unwrap().to_owned();
                (name, fs::read_to_string(p).unwrap())
            })
            .collect();
        found.sort();
        assert!(!found.is_empty());
        found
    }

    /// Checks all plays at the same time, because some tests analyze each of them hundreds of times.
    fn for_each_golden(check: impl Fn(&str, &str) + Sync) {
        std::thread::scope(|scope| {
            for (name, log) in golden() {
                let check = &check;
                scope.spawn(move || check(&name, &log));
            }
        });
    }

    /// All visits in the order of play: index of the stage, frames, section.
    fn visits(got: &Value) -> Vec<(usize, [i64; 2], String)> {
        let mut all = Vec::new();
        for (i, stage) in got["detail"]["stages"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
        {
            for s in stage["sections"].as_array().unwrap() {
                for v in s["visits"].as_array().unwrap() {
                    let frames = [v[0].as_i64().unwrap(), v[1].as_i64().unwrap()];
                    all.push((i, frames, s["id"].as_str().unwrap().to_owned()));
                }
            }
        }
        all.sort();
        all
    }

    /// The part of the result that a person can check.
    fn digest(got: &Value) -> Value {
        let stages = got["detail"]["stages"].as_array().unwrap();
        let bombs: serde_json::Map<_, _> = stages
            .iter()
            .flat_map(|s| s["sections"].as_array().unwrap())
            .filter(|s| s["bombs"] != 0)
            .map(|s| (s["id"].as_str().unwrap().to_owned(), s["bombs"].clone()))
            .collect();
        let misses = got["detail"]["misses"].as_array().unwrap().iter();
        let mut hits = std::collections::BTreeMap::<_, Vec<_>>::new();
        for hit in got["detail"]["hits"].as_array().unwrap() {
            let all = hits.entry(hit["outcome"].as_str().unwrap()).or_default();
            all.push(json!([hit["frame"], hit["section"]]));
        }
        let sections = || {
            stages
                .iter()
                .flat_map(|s| s["sections"].as_array().unwrap())
        };
        let mut pieces = std::collections::BTreeMap::<_, Vec<_>>::new();
        for s in sections() {
            if let Some(outcome) = s["life_piece"].as_str() {
                pieces.entry(outcome).or_default().push(&s["id"]);
            }
        }
        let spells = |captured: bool| -> Vec<_> {
            let found = sections().filter(|s| s["spell"]["captured"] == captured);
            found.map(|s| &s["spell"]["number"]).collect()
        };
        json!({
            "summary": got["summary"],
            "hits": hits,
            "life_pieces": pieces,
            "spells": { "captured": spells(true), "failed": spells(false) },
            "power": sections()
                .filter(|s| s["passed"] == true)
                .map(|s| json!([s["id"], s["power_start"], s["power_gained"]]))
                .collect::<Vec<_>>(),
            "ends": stages.iter().map(|s| &s["lives_at_end"]).collect::<Vec<_>>(),
            "misses": misses
                .map(|m| json!([m["frame"], m["section"], m["power"], m["lives"], m["lost_bombs"]]))
                .collect::<Vec<_>>(),
            "bombs": bombs,
            "not_passed": stages
                .iter()
                .flat_map(|s| s["sections"].as_array().unwrap())
                .filter(|s| s["passed"] != true)
                .map(|s| &s["id"])
                .collect::<Vec<_>>(),
            "sections": visits(got).into_iter().map(|(_, f, id)| json!([id, f[0]])).collect::<Vec<_>>(),
        })
    }

    #[test]
    fn matches_the_plays_checked_by_hand() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("golden/expected.json");
        let expected: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
        for (name, log) in golden() {
            let got = result(log.as_bytes());
            let digest = digest(&got);
            for (key, want) in expected[&name].as_object().unwrap() {
                assert_eq!(digest[key], *want, "{name}: {key}");
            }
            for stage in got["detail"]["stages"].as_array().unwrap() {
                assert_eq!(stage["complete"], true, "{name}");
                assert_eq!(stage["unassigned"], json!(Counts::new(true)), "{name}");
            }
        }
    }

    /// Nothing else can tell whether the place where misses begin to count is found in a real log.
    #[test]
    fn a_miss_before_the_first_attack_of_a_midboss_does_not_matter() {
        let all = golden();
        for (name, place, file, offset) in [
            ("normal-reimu-b", "th11-6-midboss-1", 2, 844),
            ("extra-marisa-a", "th11-ex-midboss-1", 2, 956),
        ] {
            let log = &all.iter().find(|g| g.0 == name).unwrap().1;
            let truth = result(log.as_bytes());
            let (stage, [from, to], _) = visits(&truth).into_iter().find(|v| v.2 == place).unwrap();
            let number = truth["detail"]["stages"][stage]["stage"].to_string();
            // The frames of the visit, and whether the attack has begun.
            let (mut inside, mut attacks) = (false, false);
            let mut seen = [0, 0];
            let lines: Vec<_> = log.lines().collect();
            for (i, line) in lines.iter().enumerate() {
                let c: Vec<_> = line.split('\t').collect();
                if c[0] == "f" {
                    let frame: i64 = c[3].parse().unwrap();
                    inside = c[2] == number && from <= frame && frame <= to;
                } else if inside && c[0] == "boss" {
                    attacks |= c[2] == file.to_string() && c[3].parse::<u32>().unwrap() >= offset;
                }
                if c[0] != "f" || !inside {
                    continue;
                }
                // Check where the attack begins in the rest of this frame.
                let next = lines[i + 1..].iter().take_while(|l| !l.starts_with("f\t"));
                let begins = next.clone().any(|l| {
                    let c: Vec<_> = l.split('\t').collect();
                    c[0] == "boss"
                        && c[2] == file.to_string()
                        && c[3].parse::<u32>().unwrap() >= offset
                });
                let counts = attacks || begins;
                let mut changed = lines.clone();
                changed.insert(i + 1, "miss\tlives=3>3");
                let got = result((changed.join("\n") + "\n").as_bytes());
                let got = &section(&got["detail"]["stages"][stage], place)["life_piece"];
                let want = if counts { "missed" } else { "got" };
                assert_eq!(got, want, "{name}: {line}");
                seen[usize::from(counts)] += 1;
            }
            assert!(seen[0] > 0 && seen[1] > 0, "{name}: {seen:?}");
        }
    }

    /// The game tells which spell card is active, so this is independent of the positions in the table.
    #[test]
    fn agrees_with_the_spell_cards() {
        let table: Value = serde_json::from_str(include_str!("../../sections/th11.json")).unwrap();
        let mut sections = std::collections::BTreeMap::new();
        for s in table["stages"].as_array().unwrap() {
            for s in s["sections"].as_array().unwrap() {
                sections.insert(s["id"].as_str().unwrap(), &s["spells"]);
            }
        }
        for (name, log) in golden() {
            let header: Value =
                serde_json::from_str(log.lines().next().unwrap().split('\t').nth(2).unwrap())
                    .unwrap();
            let difficulty = ["E", "N", "H", "L", "X"]
                [usize::try_from(header["difficulty"].as_u64().unwrap()).unwrap()];
            // Stage index, frame, and the active spell card.
            let mut spells: Vec<(usize, i64, Option<i64>)> = Vec::new();
            let (mut index, mut stage, mut frame) = (0, "", 0);
            for line in log.lines().skip(1) {
                let c: Vec<_> = line.split('\t').collect();
                if c[0] == "f" {
                    if !stage.is_empty() && stage != c[2] {
                        index += 1;
                    }
                    (stage, frame) = (c[2], c[3].parse().unwrap());
                } else if c[0] == "spell" {
                    let active = c[2].parse::<i64>().unwrap() & 1 == 1;
                    spells.push((index, frame, active.then(|| c[1].parse().unwrap())));
                }
            }
            let mut checked = 0;
            for (i, [from, to], id) in visits(&result(log.as_bytes())) {
                let want = sections[id.as_str()][difficulty].as_i64();
                // The spell card changes some frames after the section begins.
                let during = spells
                    .iter()
                    .filter(|s| s.0 == i && s.1 > from && s.1 <= to);
                let numbers: Vec<_> = during.filter_map(|s| s.2).collect();
                assert!(
                    numbers.iter().all(|n| Some(*n) == want),
                    "{name} {id} {numbers:?} {want:?}"
                );
                checked += usize::from(want.is_some() && !numbers.is_empty());
            }
            assert!(checked >= 4, "{name}: {checked}");
        }
    }

    /// Removes the frames in this range of lines. Like the recorder, writes all values again after that, and a miss
    /// or a bomb if it can still tell that there was one.
    fn cut(log: &str, from: usize, to: usize) -> String {
        let mut state = std::collections::BTreeMap::new();
        let (mut out, mut last, mut cut, mut stage) = (String::new(), "", false, "");
        let mut late = Vec::new();
        for (i, line) in log.lines().enumerate() {
            let c: Vec<_> = line.split('\t').collect();
            let new_stage = c[0] == "f" && c[2] != stage;
            if c[0] == "f" {
                stage = c[2];
            }
            // The recorder begins every stage with all values, or repeats them after "rewind".
            if new_stage || c[0] == "rewind" {
                state.clear();
            }
            let lost = (from..to).contains(&i) || (cut && c[0] != "f");
            match c[0] {
                "ecl" | "boss" | "boss_timeout" => {
                    state.insert(format!("{} {}", c[0], c[1]), line);
                }
                "main" | "lives" | "life_pieces" | "player" | "bombing" | "spell" | "sample" => {
                    state.insert(c[0].to_owned(), line);
                }
                "f" if !lost => last = c[3],
                _ => {}
            }
            cut |= lost;
            if lost {
                if matches!(c[0], "miss" | "bomb") {
                    late.push(line);
                }
                continue;
            }
            out += line;
            out += "\n";
            if std::mem::take(&mut cut) {
                out += &format!("gap\t{last}\n");
                for row in state.values().copied().chain(late.drain(..)) {
                    out += row;
                    out += "\n";
                }
            }
        }
        out
    }

    #[test]
    fn never_claims_a_wrong_section_after_a_gap() {
        for_each_golden(|name, log| {
            let truth = result(log.as_bytes());
            let known = visits(&truth);
            let lines = log.lines().count();
            for from in (30..lines).step_by(41) {
                // The recorder drops whole frames.
                let from = from
                    + log
                        .lines()
                        .skip(from)
                        .take_while(|l| !l.starts_with("f\t"))
                        .count();
                if from >= lines {
                    break;
                }
                for length in [2, 60, 700] {
                    let damaged = cut(log, from, (from + length).min(lines));
                    let got = result(damaged.as_bytes());
                    let context = format!("{name}, {length} lines from {from}");
                    let last = got["detail"]["stages"].as_array().unwrap().last().unwrap();
                    if got["summary"]["end"] == Value::Null {
                        assert_eq!(last["complete"], false, "{context}");
                    } else {
                        assert_eq!(got["summary"]["gaps"], 1, "{context}");
                    }
                    check_claims(&got, &known, &truth, &context);
                }
            }
        });
    }

    /// What is missing near a miss must not make the loss of the power look strange.
    #[test]
    fn explains_the_power_after_a_gap_near_a_miss() {
        for_each_golden(|name, log| {
            let lines: Vec<_> = log.lines().collect();
            let misses = (0..lines.len()).filter(|&i| lines[i].starts_with("miss\t"));
            for miss in misses {
                // The frames around it.
                let end = (miss + 25).min(lines.len());
                for from in (miss - 20..end).filter(|&i| lines[i].starts_with("f\t")) {
                    for length in [2, 8, 20] {
                        let damaged = cut(log, from, (from + length).min(lines.len()));
                        let got = result(damaged.as_bytes());
                        assert_eq!(
                            got["detail"]["inconsistencies"],
                            json!([]),
                            "{name}, {length} lines from {from}"
                        );
                    }
                }
                let mut broken = lines.clone();
                broken[miss] = "miss\tx";
                let got = result((broken.join("\n") + "\n").as_bytes());
                assert_eq!(got["summary"]["skipped"], 1);
                assert_eq!(
                    got["detail"]["inconsistencies"],
                    json!([]),
                    "{name}, {miss}"
                );
            }
        });
    }

    #[test]
    fn never_claims_a_wrong_section_after_an_unreadable_row() {
        for_each_golden(|name, log| {
            let truth = result(log.as_bytes());
            let known = visits(&truth);
            for (i, line) in log.lines().enumerate().skip(1).step_by(7) {
                let mut lines: Vec<_> = log.lines().collect();
                // Unlike this, an unknown kind of row would be ignored.
                let broken = format!("{}\tx", line.split('\t').next().unwrap());
                lines[i] = &broken;
                let got = result((lines.join("\n") + "\n").as_bytes());
                if got["summary"]["skipped"] != 0 {
                    check_claims(&got, &known, &truth, &format!("{name}, line {i}"));
                }
            }
        });
    }

    fn check_claims(
        got: &Value,
        known: &[(usize, [i64; 2], String)],
        truth: &Value,
        context: &str,
    ) {
        let number = |v: &Value, i: usize| v["detail"]["stages"][i]["stage"].clone();
        let stage_of = |v: &Value, i: usize| {
            let n = number(v, i);
            (0..known.last().unwrap().0 + 1)
                .find(|&k| number(truth, k) == n)
                .unwrap()
        };
        for (i, [from, to], id) in visits(got) {
            let k = stage_of(got, i);
            // It may leave something out, but what it says must be true.
            let real = known
                .iter()
                .find(|(j, [a, b], other)| *j == k && *a <= from && to <= *b && *other == id);
            assert!(real.is_some(), "{context}: {id} at {from}-{to}");
            if section(&got["detail"]["stages"][i], &id)["incomplete"] == false {
                assert_eq!(real.unwrap().1, [from, to], "{context}: {id}");
            }
        }
        for kind in ["misses", "bombs"] {
            for event in got["detail"][kind].as_array().unwrap() {
                if event["section"] != Value::Null {
                    let all = truth["detail"][kind].as_array().unwrap();
                    assert!(all.contains(event), "{context}: {event}");
                }
            }
        }
        let real_misses = truth["detail"]["misses"].as_array().unwrap();
        for hit in got["detail"]["hits"].as_array().unwrap() {
            if hit["section"] != Value::Null && hit["outcome"] != "unknown" {
                let all = truth["detail"]["hits"].as_array().unwrap();
                assert!(all.contains(hit), "{context}: {hit}");
            } else if hit["section"] != Value::Null {
                // There was a hit, and if it was a miss, that followed soon.
                let mut all = truth["detail"]["hits"].as_array().unwrap().iter();
                let miss = |m: &Value| {
                    (0..=20)
                        .contains(&(m["tick"].as_i64().unwrap() - hit["tick"].as_i64().unwrap()))
                };
                assert!(
                    all.any(|h| h["tick"] == hit["tick"]) || real_misses.iter().any(miss),
                    "{context}: {hit}"
                );
            }
        }
        for key in ["nb", "nmnb"] {
            let (got, real) = (&got["summary"][key], &truth["summary"][key]);
            if got["state"] == "kept" || got["maybe_earlier"] == false {
                assert_eq!(got, real, "{context}: {key}");
            } else if got["state"] == "broken" {
                assert_eq!(real["state"], "broken", "{context}: {key}");
                // Without the row of a frame, its events seem to belong to the one before.
                assert!(
                    got["at"]["section"].is_null()
                        || real["at"]["tick"].as_i64() <= got["at"]["tick"].as_i64(),
                    "{context}: {key}"
                );
            }
        }
        assert_eq!(got["detail"]["inconsistencies"], json!([]), "{context}");
        for (i, stage) in got["detail"]["stages"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
        {
            let k = stage_of(got, i);
            for s in stage["sections"].as_array().unwrap() {
                let real = section(&truth["detail"]["stages"][k], s["id"].as_str().unwrap());
                if s["life_piece"] != "unknown" {
                    assert_eq!(
                        s["life_piece"], real["life_piece"],
                        "{context}: {}",
                        s["id"]
                    );
                }
                for (got, real) in [
                    (&s["spell"]["captured"], &real["spell"]["captured"]),
                    (&s["length"], &real["length"]),
                    (&s["power_start"], &real["power_start"]),
                    (&s["power_gained"], &real["power_gained"]),
                ] {
                    assert!(got.is_null() || got == real, "{context}: {s} {real}");
                }
                if s["passed"] == false {
                    assert_eq!(real["passed"], false, "{context}: {}", s["id"]);
                }
                if s["incomplete"] == false && s["passed"] == true && stage["complete"] == true {
                    assert_eq!(s["misses"], real["misses"], "{context}: {}", s["id"]);
                    assert_eq!(s["bombs"], real["bombs"], "{context}: {}", s["id"]);
                    assert_eq!(s["hits"], real["hits"], "{context}: {}", s["id"]);
                }
            }
        }
    }
}
