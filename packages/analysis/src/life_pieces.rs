//! Finds out what became of each life piece of a stage.
//!
//! The log only tells when the number of pieces grew, which may be some seconds after the attack, during the next one.
//! So everything is collected first. At the end of the stage, the increases are matched with the attacks that left a
//! piece, in the order of both. See §6.2 of the design document.

use crate::log::Spell;
use crate::sections::{self, Kind, StageTable};
use serde::Serialize;

/// How long after the end of an attack its piece can be collected, in frames. In 1716 cases, it took 327 at most.
const LONGEST_FALL: i64 = 360;
/// The remaining time is written every 10 frames.
const TIMER_INTERVAL: i64 = 10;
const MAX_LIVES: i64 = 9;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LifePiece {
    Got,
    /// It did not appear because of a miss. This is not a loss.
    Missed,
    /// It did not appear because the time ran out.
    Timeout,
    /// The same, but it was the time of the attack before. This is a bug of the game.
    PreviousTimeout,
    /// It appeared, but the player did not collect it.
    Uncollected,
    /// It makes no difference, because the player had the most lives possible.
    Full,
    Unknown,
}

/// From the first frame until the next visit.
struct Visit {
    /// `None` if it is not known.
    section: Option<usize>,
    from: i64,
    /// Whether the time of the attack before ran out.
    timed_out: Option<bool>,
    /// The last frame with a remaining time before this visit, and that time.
    timer: Option<[i64; 2]>,
}

/// What happened in the stage so far. The frames are those of the stage.
#[derive(Default)]
pub struct Record {
    visits: Vec<Visit>,
    misses: Vec<i64>,
    /// When a piece was collected.
    gains: Vec<i64>,
    lives: Vec<(i64, Option<i64>)>,
    endurance: Vec<i64>,
    /// After the first frame and until the second one, anything may have happened.
    holes: Vec<[i64; 2]>,
    /// When `Tracker::has_started` became true.
    started: Option<i64>,
    /// The stage began again after a part of it was played.
    repeated: bool,

    timed_out: Option<bool>,
    timer: Option<[i64; 2]>,
    timer_before: Option<[i64; 2]>,
}

/// An attack that may have left a piece.
struct Candidate {
    section: usize,
    /// When the piece can have been collected.
    window: [i64; 2],
    /// It should not have appeared. Only considered if nothing else explains an increase.
    unlikely: bool,
    /// If it was not collected.
    otherwise: Option<LifePiece>,
}

impl Record {
    pub fn miss(&mut self, frame: i64) {
        self.misses.push(frame);
    }

    pub fn gain(&mut self, frame: i64, pieces: i64) {
        for _ in 0..pieces {
            self.gains.push(frame);
        }
    }

    pub fn lives(&mut self, frame: i64, lives: Option<i64>) {
        self.lives.push((frame, lives));
    }

    pub fn spell(&mut self, spell: Spell) {
        if spell.active && spell.endurance && !self.endurance.contains(&spell.number) {
            self.endurance.push(spell.number);
        }
    }

    pub fn timeout(&mut self, timed_out: Option<bool>) {
        self.timed_out = timed_out;
    }

    pub fn timer(&mut self, frame: i64, rest: Option<i64>) {
        self.timer = rest.map(|r| [frame, r]);
    }

    pub fn hole(&mut self, after: i64, until: i64) {
        self.holes.push([after, until]);
    }

    /// Nothing is certain from this frame on.
    pub fn lose(&mut self, frame: i64) {
        self.hole(frame - 1, i64::MAX);
    }

    pub fn rewind(&mut self, table: Option<&StageTable>) {
        let played = self.visits.iter().filter_map(|v| v.section);
        let repeated = self.repeated
            || table.is_some_and(|t| played.into_iter().any(|s| find(t, s).is_some()));
        *self = Self {
            repeated,
            ..Self::default()
        };
    }

    pub fn has_started(&self) -> bool {
        self.started.is_some()
    }

    /// Call this after all others of a frame.
    pub fn finish_frame(&mut self, frame: i64, section: Option<usize>, started: bool) {
        if self.visits.last().is_none_or(|v| v.section != section) {
            self.visits.push(Visit {
                section,
                from: frame,
                timed_out: self.timed_out,
                timer: self.timer_before,
            });
        }
        self.timer_before = self.timer;
        if started && self.started.is_none() {
            self.started = Some(frame);
        }
    }

    fn is_hidden(&self, from: i64, to: i64) -> bool {
        self.holes.iter().any(|&[a, b]| a < to && from <= b)
    }

    /// The most lives in this time. `None` if they are not always known.
    fn most_lives(&self, from: i64, to: i64) -> Option<i64> {
        let first = self.lives.partition_point(|l| l.0 <= from).checked_sub(1)?;
        let during = self.lives[first..].iter().take_while(|l| l.0 <= to);
        during
            .map(|l| l.1)
            .try_fold(i64::MIN, |most, l| Some(most.max(l?)))
    }

    /// What became of the piece of each section. `last` is the last frame, and `continues` is whether another stage
    /// follows.
    pub fn result(
        mut self,
        table: &StageTable,
        difficulty: Option<i64>,
        last: i64,
        continues: bool,
    ) -> Vec<Option<LifePiece>> {
        let mut result = vec![None; table.sections.len()];
        // The time between known sections.
        for i in 0..self.visits.len() {
            if self.visits[i].section.is_none() {
                let from = self.visits[i].from;
                let until = self.visits.get(i + 1).map_or(i64::MAX, |v| v.from);
                self.hole(from - 1, until);
                // These cannot be assigned to an attack.
                self.misses.retain(|&m| m < from || until <= m);
            }
        }
        // The same section on both sides of a gap.
        self.visits.retain(|v| v.section.is_some());
        self.visits.dedup_by_key(|v| v.section);

        let mut candidates = Vec::new();
        for i in 0..self.visits.len() {
            let Some((s, piece)) = self.piece_of(table, i) else {
                continue;
            };
            let visits = self.visits.iter().filter(|v| v.section == Some(s));
            if self.repeated || visits.count() > 1 {
                result[s] = Some(LifePiece::Unknown);
                continue;
            }
            match self.expect(table, difficulty, i, piece) {
                Expected::Nothing(outcome) => result[s] = outcome,
                Expected::Maybe(window, otherwise, unlikely) => candidates.push(Candidate {
                    section: s,
                    window,
                    unlikely,
                    otherwise,
                }),
                Expected::Piece(window) => {
                    let [end, until] = [window[1] - LONGEST_FALL, window[1]];
                    let otherwise = match self.most_lives(end, until) {
                        _ if self.is_hidden(end, until) || (!continues && last < until) => {
                            LifePiece::Unknown
                        }
                        None => LifePiece::Unknown,
                        Some(MAX_LIVES..) => LifePiece::Full,
                        Some(_) => LifePiece::Uncollected,
                    };
                    candidates.push(Candidate {
                        section: s,
                        window,
                        unlikely: false,
                        otherwise: Some(otherwise),
                    });
                }
            }
        }

        // Increases that may come from an attack that is not in the log.
        let hidden = self
            .gains
            .iter()
            .map(|&g| self.is_hidden(g - LONGEST_FALL, g));
        let hidden: Vec<_> = hidden.collect();
        let (collected, all_explained) = assign(&candidates, &self.gains, &hidden);
        for (c, collected) in candidates.iter().zip(collected) {
            result[c.section] = match collected {
                Some(true) => Some(LifePiece::Got),
                Some(false) if all_explained || c.otherwise != Some(LifePiece::Uncollected) => {
                    c.otherwise
                }
                _ => Some(LifePiece::Unknown),
            };
        }
        if !all_explained {
            // There was a piece where none was expected.
            for r in &mut result {
                if matches!(r, Some(LifePiece::Timeout | LifePiece::PreviousTimeout)) {
                    *r = Some(LifePiece::Unknown);
                }
            }
        }
        result
    }

    /// The piece that the attack of this visit leaves, and the section that it belongs to.
    fn piece_of<'a>(
        &self,
        table: &'a StageTable,
        visit: usize,
    ) -> Option<(usize, &'a sections::LifePiece)> {
        let s = self.visits[visit].section?;
        Some((s, find(table, s)?))
    }

    fn expect(
        &self,
        table: &StageTable,
        difficulty: Option<i64>,
        i: usize,
        piece: &sections::LifePiece,
    ) -> Expected {
        let section = |i: usize| self.visits.get(i)?.section.map(|s| &table.sections[s]);
        let endured = |i: usize| {
            let spell = section(i).and_then(|s| s.spell(difficulty));
            spell.is_some_and(|n| self.endurance.contains(&n))
        };
        let visit = &self.visits[i];
        let next = self.visits.get(i + 1);
        let end = next.map(|n| n.from);
        let mut start = visit.from;
        if let Some(before) = i.checked_sub(1)
            && piece.since.is_some()
            && section(before).map(|s| &s.id) == piece.since.as_ref()
        {
            start = self.visits[before].from;
        }
        if piece.appears.is_some() || piece.misses_from.is_some() {
            match self.started {
                Some(frame) => start = start.max(frame),
                // The run ended, or the script left this part out.
                None if !self.is_hidden(start, end.unwrap_or(i64::MAX)) => {
                    return Expected::Nothing(None);
                }
                None => {}
            }
        }
        let until = end.map_or(i64::MAX, |e| e + LONGEST_FALL);
        let missed = self
            .misses
            .iter()
            .find(|&&m| start <= m && end.is_none_or(|e| m < e));
        if let Some(missed) = missed {
            let outcome = Some(LifePiece::Missed);
            return if piece.early {
                // The miss may have been after the piece appeared.
                Expected::Maybe([start, missed + LONGEST_FALL], outcome, true)
            } else {
                Expected::Nothing(outcome)
            };
        }
        if self.is_hidden(start, end.unwrap_or(i64::MAX)) {
            return Expected::Maybe([start, until], Some(LifePiece::Unknown), false);
        }
        let Some((next, end)) = next.zip(end) else {
            // The run ended during the attack.
            return if piece.early {
                Expected::Maybe([start, until], None, false)
            } else {
                Expected::Nothing(None)
            };
        };
        let (Some(before_timed_out), Some(timed_out)) = (
            // Before the first boss of the stage, there is no value.
            visit
                .timed_out
                .or((!piece.lost_after_timeout).then_some(false)),
            next.timed_out.or(piece.appears.is_some().then_some(false)),
        ) else {
            return Expected::Maybe([start, until], Some(LifePiece::Unknown), false);
        };
        // An enemy that leaves in the same frame does not tell that its time ran out. One that is defeated stays for a
        // second without a remaining time.
        let attacks = |k: Kind| matches!(k, Kind::Midboss | Kind::Boss);
        let left = section(i).is_some_and(|s| attacks(s.kind))
            && section(i + 1).is_some_and(|s| !attacks(s.kind))
            && next.timer.is_some_and(|[frame, rest]| {
                let passed = end - frame;
                passed <= TIMER_INTERVAL && rest <= passed
            });
        if (timed_out || left) && !endured(i) && piece.appears.is_none() {
            return Expected::Nothing(Some(LifePiece::Timeout));
        }
        if piece.lost_after_timeout
            && before_timed_out
            && i.checked_sub(1).is_some_and(|b| !endured(b))
        {
            return Expected::Nothing(Some(LifePiece::PreviousTimeout));
        }
        Expected::Piece([if piece.early { start } else { end }, until])
    }
}

/// What an attack should have left.
enum Expected {
    /// No piece, with this outcome. `None` if the attack did not end.
    Nothing(Option<LifePiece>),
    /// There may have been one in this time. Then, the outcome if none was collected, and whether that is likely.
    Maybe([i64; 2], Option<LifePiece>, bool),
    /// It can be collected in this time.
    Piece([i64; 2]),
}

fn find(table: &StageTable, section: usize) -> Option<&sections::LifePiece> {
    let id = &table.sections[section].id;
    table.life_pieces.iter().find(|p| p.section == *id)
}

/// Matches the increases with the candidates so that the order of both is kept and as many increases as possible are
/// explained. Returns for each candidate whether it was collected, or `None` if that depends on the choice between
/// equally good ways. Also returns whether all increases are explained.
///
/// The increases in `hidden` may also have come from somewhere else.
fn assign(candidates: &[Candidate], gains: &[i64], hidden: &[bool]) -> (Vec<Option<bool>>, bool) {
    const EXPLAINED: usize = 1000;
    let (n, m) = (candidates.len(), gains.len());
    let value = |i: usize, j: usize| {
        let c: &Candidate = &candidates[i];
        let fits = c.window[0] <= gains[j] && gains[j] <= c.window[1];
        fits.then_some(EXPLAINED - usize::from(c.unlikely))
    };
    let alone = |j: usize| if hidden[j] { EXPLAINED } else { 0 };
    // The best value with the first i candidates and the first j increases, and with all from these on.
    let mut first = vec![vec![0; m + 1]; n + 1];
    let mut rest = vec![vec![0; m + 1]; n + 1];
    for i in 0..=n {
        for j in 0..=m {
            let mut best = 0;
            if i > 0 {
                best = best.max(first[i - 1][j]);
            }
            if j > 0 {
                best = best.max(first[i][j - 1] + alone(j - 1));
            }
            if i > 0
                && j > 0
                && let Some(v) = value(i - 1, j - 1)
            {
                best = best.max(first[i - 1][j - 1] + v);
            }
            first[i][j] = best;
        }
    }
    for i in (0..=n).rev() {
        for j in (0..=m).rev() {
            let mut best = 0;
            if i < n {
                best = best.max(rest[i + 1][j]);
            }
            if j < m {
                best = best.max(rest[i][j + 1] + alone(j));
            }
            if i < n
                && j < m
                && let Some(v) = value(i, j)
            {
                best = best.max(rest[i + 1][j + 1] + v);
            }
            rest[i][j] = best;
        }
    }
    let best = first[n][m];
    let collected = (0..n).map(|i| {
        let can = (0..m)
            .any(|j| value(i, j).is_some_and(|v| first[i][j] + v + rest[i + 1][j + 1] == best));
        let need_not = (0..=m).any(|j| first[i][j] + rest[i + 1][j] == best);
        (can != need_not).then_some(can)
    });
    // The unlikely ones take away less than one increase is worth.
    (collected.collect(), best.div_ceil(EXPLAINED) == m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sections::Table;

    /// Passes these sections of a stage on Normal, each from its frame on, and returns what became of their pieces.
    fn outcomes(
        stage: i64,
        sections: &[(&str, i64)],
        last: i64,
        happens: impl FnOnce(&mut Record),
    ) -> Vec<(String, Option<LifePiece>)> {
        let table = Table::of("th11").unwrap();
        let table = table.stage(stage).unwrap();
        let index = |id: &str| table.sections.iter().position(|s| s.id == id);
        let mut record = Record::default();
        record.lives(1, Some(2));
        // The values that matter here are given directly, so the order of the calls does not.
        for &(id, from) in sections {
            record.visits.push(Visit {
                section: index(id),
                from,
                timed_out: Some(false),
                timer: None,
            });
        }
        happens(&mut record);
        let result = record.result(table, Some(1), last, false);
        let found = sections.iter().filter_map(|(id, _)| index(id));
        found
            .filter(|&s| find(table, s).is_some())
            .map(|s| (table.sections[s].id.clone(), result[s]))
            .collect()
    }

    const BOSS: [(&str, i64); 5] = [
        ("th11-5-intro", 100),
        ("th11-5-boss-1", 200),
        ("th11-5-boss-2", 1000),
        ("th11-5-boss-3", 1200),
        ("th11-5-boss-4", 3000),
    ];

    fn boss(last: i64, happens: impl FnOnce(&mut Record)) -> Vec<Option<LifePiece>> {
        let all = outcomes(5, &BOSS, last, happens);
        all.into_iter().map(|o| o.1).collect()
    }

    use LifePiece::{Full, Got, Missed, PreviousTimeout, Timeout, Uncollected, Unknown};

    #[test]
    fn assigns_a_late_piece_to_the_earlier_attack() {
        // Both are collected during the third attack.
        let got = boss(9000, |r| r.gains = vec![1210, 1300, 3050]);
        assert_eq!(got, [Some(Got), Some(Got), Some(Got), None]);
        let got = boss(9000, |r| r.gains = vec![1100, 1300]);
        assert_eq!(got, [Some(Got), Some(Got), Some(Uncollected), None]);
    }

    #[test]
    fn does_not_choose_between_two_attacks() {
        // It may be the piece of the first or of the second attack, and one of them was not collected.
        let got = boss(9000, |r| r.gains = vec![1300, 3050]);
        assert_eq!(got, [Some(Unknown), Some(Unknown), Some(Got), None]);
        // But only the second one left a piece.
        let got = boss(9000, |r| {
            r.gains = vec![1300, 3050];
            r.misses = vec![500];
        });
        assert_eq!(got, [Some(Missed), Some(Got), Some(Got), None]);
    }

    #[test]
    fn a_miss_counts_from_the_arrival_of_the_boss_and_before_a_timeout() {
        let got = boss(9000, |r| {
            r.misses = vec![150, 1100, 3100];
            r.visits[3].timed_out = Some(true);
            r.visits[4].timed_out = Some(true);
        });
        let want = [Some(Missed), Some(Missed), Some(Timeout), Some(Missed)];
        assert_eq!(got, want);
    }

    #[test]
    fn does_not_call_a_piece_uncollected_without_knowing_it() {
        let uncollected = [Some(Uncollected); 3];
        for (name, last, want, happens) in [
            ("nothing", 3360, uncollected, (|_| {}) as fn(&mut Record)),
            (
                "the log ends too early",
                3359,
                [Some(Uncollected), Some(Uncollected), Some(Unknown)],
                |_| {},
            ),
            (
                "the most lives",
                9000,
                [Some(Uncollected), Some(Uncollected), Some(Full)],
                |r| r.lives(3100, Some(9)),
            ),
            (
                "unknown lives",
                9000,
                [Some(Uncollected), Some(Uncollected), Some(Unknown)],
                |r| r.lives(3100, None),
            ),
            (
                "a gap after the end",
                9000,
                [Some(Uncollected), Some(Uncollected), Some(Unknown)],
                |r| r.hole(3100, 3102),
            ),
            (
                "a gap during the attack",
                9000,
                [Some(Uncollected), Some(Uncollected), Some(Unknown)],
                |r| r.hole(2000, 2002),
            ),
            (
                "a piece that nothing explains",
                9000,
                [Some(Unknown); 3],
                |r| r.gains = vec![700],
            ),
        ] {
            assert_eq!(boss(last, happens)[..3], want, "{name}");
        }
    }

    #[test]
    fn does_not_trust_a_timeout_if_a_piece_came_from_nowhere() {
        let got = boss(9000, |r| {
            r.visits[4].timed_out = Some(true);
            r.gains = vec![1010, 1210, 3050];
        });
        assert_eq!(got, [Some(Got), Some(Got), Some(Unknown), None]);
    }

    #[test]
    fn notices_a_timeout_of_an_enemy_that_disappeared() {
        let sections = [("th11-4-midboss-2", 100), ("th11-4-chapter-6", 2000)];
        for (timer, want) in [
            (Some([1995, 5]), Timeout),
            (Some([1995, 6]), Uncollected),
            // Defeated. The last row is from before its explosion.
            (Some([1940, 5]), Uncollected),
            (None, Uncollected),
        ] {
            let got = outcomes(4, &sections, 9000, |r| r.visits[1].timer = timer);
            assert_eq!(got[0].1, Some(want), "{timer:?}");
        }
    }

    #[test]
    fn knows_that_a_timeout_can_prevent_the_next_piece() {
        let sections = [
            ("th11-2-boss-2", 100),
            ("th11-2-boss-3", 1000),
            ("th11-2-boss-4", 2000),
            ("th11-2-clear", 3000),
        ];
        let got = outcomes(2, &sections, 9000, |r| {
            r.visits[1].timed_out = Some(true);
            r.visits[2].timed_out = Some(false);
            r.gains = vec![3100];
        });
        let got: Vec<_> = got.into_iter().map(|o| o.1).collect();
        assert_eq!(got, [Some(Timeout), Some(PreviousTimeout), Some(Got)]);
    }

    #[test]
    fn surviving_an_endurance_spell_card_leaves_a_piece() {
        let table = Table::of("th11").unwrap();
        let sections = &table.stage(7).unwrap().sections;
        let card = sections.iter().find(|s| s.id == "th11-ex-boss-16").unwrap();
        let number = card.spell(Some(4)).unwrap();
        let visits = [("th11-ex-boss-16", 100), ("th11-ex-boss-17", 5000)];
        for endurance in [true, false] {
            let table = table.stage(7).unwrap();
            let index = |id: &str| table.sections.iter().position(|s| s.id == id);
            let mut record = Record::default();
            record.lives(1, Some(2));
            record.spell(Spell {
                number,
                active: true,
                capture: true,
                endurance,
            });
            for (i, (id, from)) in visits.into_iter().enumerate() {
                record.timeout(Some(i == 1));
                record.finish_frame(from, index(id), false);
            }
            if endurance {
                record.gain(5050, 1);
            }
            let result = record.result(table, Some(4), 9000, false);
            let want = if endurance { Got } else { Timeout };
            assert_eq!(result[index("th11-ex-boss-16").unwrap()], Some(want));
        }
    }

    #[test]
    fn a_miss_after_the_fairy_does_not_take_its_piece_away() {
        let sections = [("th11-4-chapter-7", 1000), ("th11-4-intro", 3000)];
        for (misses, gains, want) in [
            (vec![], vec![2100], Some(Got)),
            (vec![], vec![], Some(Uncollected)),
            // Before the fairy came
            (vec![1500], vec![2100], Some(Got)),
            (vec![1500], vec![], Some(Uncollected)),
            (vec![2050], vec![], Some(Missed)),
            (vec![2200], vec![2100], Some(Got)),
        ] {
            let got = outcomes(4, &sections, 9000, |r| {
                r.started = Some(1720);
                r.misses.clone_from(&misses);
                r.gains.clone_from(&gains);
            });
            assert_eq!(got[0].1, want, "{misses:?} {gains:?}");
        }
        // The run ended before it came.
        let got = outcomes(4, &sections[..1], 1500, |_| {});
        assert_eq!(got[0].1, None);
    }

    /// Which misses before the first attack matter depends on the stage.
    #[test]
    fn knows_when_misses_begin_to_matter() {
        for (stage, place, want) in [
            (1, "1", Missed),
            (2, "2", Missed),
            (3, "3", Got),
            (4, "4", Got),
            (5, "5", Missed),
            (6, "6", Missed),
            (7, "ex", Missed),
        ] {
            let ids = ["intro", "boss-1", "boss-2"].map(|s| format!("th11-{place}-{s}"));
            let sections = [(&*ids[0], 100), (&*ids[1], 200), (&*ids[2], 1000)];
            for (miss, want) in [(150, want), (200, Missed)] {
                let got = outcomes(stage, &sections, 9000, |r| {
                    r.misses = vec![miss];
                    if want == Got {
                        r.gains = vec![1100];
                    }
                });
                assert_eq!(got[0].1, Some(want), "stage {stage}, {miss}");
            }
        }
        // These midbosses arrive in the section of their attack.
        for (stage, place, next) in [(6, "6", "chapter-4"), (7, "ex", "midboss-2")] {
            let ids = ["midboss-1", next].map(|s| format!("th11-{place}-{s}"));
            let sections = [(&*ids[0], 100), (&*ids[1], 1000)];
            for (miss, want) in [(299, Uncollected), (300, Missed)] {
                let got = outcomes(stage, &sections, 9000, |r| {
                    r.started = Some(300);
                    r.misses = vec![miss];
                });
                assert_eq!(got[0].1, Some(want), "stage {stage}, {miss}");
            }
        }
    }

    #[test]
    fn does_not_mix_two_attempts() {
        let table = Table::of("th11").unwrap();
        let table = table.stage(5).unwrap();
        let boss = table.sections.iter().position(|s| s.id == "th11-5-boss-1");
        let clear = table.sections.iter().position(|s| s.id == "th11-5-clear");
        let mut record = Record::default();
        for again in [false, true] {
            if again {
                record.rewind(Some(table));
            }
            record.lives(1, Some(2));
            record.timeout(Some(false));
            record.finish_frame(100, boss, false);
            record.finish_frame(900, clear, false);
        }
        let result = record.result(table, Some(1), 9000, false);
        assert_eq!(result[boss.unwrap()], Some(Unknown));
    }
}
