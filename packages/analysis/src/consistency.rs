//! Looks for changes of the lives and the power of th11 that nothing in the log explains (design.md, section 8.3).
//!
//! Items are not in the log, so more power is never suspicious. Values are not compared across anything that is missing.

use crate::log::{Bomb, Miss, Power};
use serde::Serialize;

const PIECES_OF_A_LIFE: i64 = 5;
const MAX_LIVES: i64 = 9;
/// The game takes the power away 3 frames after a miss, and some more may pass until the log says so.
const POWER_LOSS: i64 = 5;
/// The power is written every 10 frames, so this long after something is missing, it can still go down because of a miss
/// that is missing too.
const LATE_POWER_LOSS: i64 = POWER_LOSS + 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Lives or pieces disappeared without a miss.
    LivesLost,
    /// A miss took no life, or there were 5 more pieces or a life at once.
    LivesGained,
    /// Power disappeared without a bomb or a miss.
    PowerLost,
    /// A miss did not take the power, or two bombs in a row did not.
    PowerKept,
    /// More power than possible, or less than none.
    PowerRange,
}

#[derive(Debug, Serialize)]
pub struct Inconsistency {
    pub tick: i64,
    pub stage: i64,
    /// Within the stage.
    pub frame: i64,
    pub kind: Kind,
}

pub struct Checker {
    limits: Power,
    tick: i64,
    stage: i64,
    frame: i64,
    /// The last values. `None` if they are not known.
    lives: Option<i64>,
    pieces: Option<i64>,
    power: Option<i64>,
    /// Lives and pieces at the end of the frame before.
    before: Option<(i64, i64)>,
    misses: i64,
    /// Stage and frame of a miss that should take the power away.
    losing_power: Option<(i64, i64)>,
    /// Stage and frame where something was missing.
    missing: Option<(i64, i64)>,
    /// The last bomb did not take the power. This alone also happens if the player collects a large item, which is
    /// worth one bomb, in the same frame.
    free_bomb: bool,
    /// The last sample had an impossible power.
    out_of_range: bool,
    pub found: Vec<Inconsistency>,
}

impl Checker {
    pub fn new(limits: Power) -> Self {
        Self {
            limits,
            tick: 0,
            stage: 0,
            frame: 0,
            lives: None,
            pieces: None,
            power: None,
            before: None,
            misses: 0,
            losing_power: None,
            missing: None,
            free_bomb: false,
            out_of_range: false,
            found: Vec::new(),
        }
    }

    fn report(&mut self, kind: Kind) {
        self.found.push(Inconsistency {
            tick: self.tick,
            stage: self.stage,
            frame: self.frame,
            kind,
        });
    }

    pub fn begin_frame(&mut self, tick: i64, stage: i64, frame: i64) {
        (self.tick, self.stage, self.frame) = (tick, stage, frame);
    }

    /// Something is missing here.
    pub fn forget(&mut self) {
        self.rewind();
        self.free_bomb = false;
    }

    /// The frames of the stage begin again, and the log says all values again. No bomb is missing.
    pub fn rewind(&mut self) {
        self.lives = None;
        self.pieces = None;
        self.power = None;
        self.before = None;
        self.losing_power = None;
        self.missing = Some((self.stage, self.frame));
    }

    pub fn lives(&mut self, lives: Option<i64>) {
        self.lives = lives;
    }

    pub fn life_pieces(&mut self, pieces: Option<i64>) {
        self.pieces = pieces;
    }

    pub fn miss(&mut self, miss: &Miss, after_gap: bool) {
        self.misses += 1;
        let Some(power) = miss.power.filter(|_| !after_gap) else {
            self.power = None;
            self.losing_power = None;
            self.missing = Some((self.stage, self.frame));
            return;
        };
        if self.power.is_some_and(|p| power < p) {
            self.report(Kind::PowerLost);
        }
        self.power = Some(power);
        self.losing_power = (power > 0).then_some((self.stage, self.frame));
    }

    pub fn bomb(&mut self, bomb: &Bomb, after_gap: bool) {
        let Some([before, after]) = bomb.power.filter(|_| !after_gap) else {
            self.power = None;
            self.free_bomb = false;
            return;
        };
        let cost = self.limits.unit;
        // An item may have been collected since the last known value, or in the same frame.
        if before - after > cost || self.power.is_some_and(|p| after + cost < p) {
            self.report(Kind::PowerLost);
        }
        // If the game had only taken the power before the log noticed the bomb, there would have been more.
        let free = after >= before && self.power.is_some_and(|p| after >= p);
        if free && self.free_bomb {
            self.report(Kind::PowerKept);
        }
        self.free_bomb = free;
        self.power = Some(after);
    }

    pub fn sample(&mut self, power: Option<i64>) {
        let Some(now) = power else {
            self.power = None;
            self.losing_power = None;
            return;
        };
        // Once, not for every sample until it ends.
        let possible = (0..=self.limits.max).contains(&now);
        if !possible && !self.out_of_range {
            self.report(Kind::PowerRange);
        }
        self.out_of_range = !possible;
        if let Some(before) = self.power {
            if let Some((stage, frame)) = self.losing_power {
                if now < before {
                    self.losing_power = None;
                } else if stage != self.stage || self.frame - frame >= POWER_LOSS {
                    self.losing_power = None;
                    self.report(Kind::PowerKept);
                }
            } else if now < before && !self.may_have_missed() {
                self.report(Kind::PowerLost);
            }
        }
        self.power = Some(now);
    }

    /// Whether the power may still go down because of a miss that is not in the log.
    fn may_have_missed(&self) -> bool {
        self.missing.is_some_and(|(stage, frame)| {
            stage == self.stage && self.frame - frame <= LATE_POWER_LOSS
        })
    }

    /// Call this after all rows of a frame.
    pub fn finish_frame(&mut self) {
        let now = self.lives.zip(self.pieces);
        if let (Some(before), Some(now)) = (self.before, now) {
            let pieces = |(lives, pieces)| lives * PIECES_OF_A_LIFE + pieces;
            let gained = pieces(now) - pieces(before) + self.misses * PIECES_OF_A_LIFE;
            // With all lives, the game throws the pieces away.
            let full = before.0 == MAX_LIVES && now == (MAX_LIVES, 0);
            if gained < 0 && !full {
                self.report(Kind::LivesLost);
            } else if gained >= PIECES_OF_A_LIFE {
                self.report(Kind::LivesGained);
            }
        }
        self.before = now;
        self.misses = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: Power = Power { unit: 20, max: 80 };

    /// Each step is a frame, 10 frames after the one before.
    fn kinds(steps: &[fn(&mut Checker)]) -> Vec<Kind> {
        let mut c = Checker::new(LIMITS);
        for (i, step) in (0i64..).zip(steps) {
            c.begin_frame(i * 10, 1, i * 10);
            step(&mut c);
            c.finish_frame();
        }
        c.found.iter().map(|f| f.kind).collect()
    }

    fn values(c: &mut Checker, lives: i64, pieces: i64, power: i64) {
        c.lives(Some(lives));
        c.life_pieces(Some(pieces));
        c.sample(Some(power));
    }

    fn miss(c: &mut Checker, power: i64) {
        let miss = Miss {
            power: Some(power),
            lives: None,
        };
        c.miss(&miss, false);
    }

    fn bomb(c: &mut Checker, before: i64, after: i64) {
        let bomb = Bomb {
            power: Some([before, after]),
            player_before: None,
        };
        c.bomb(&bomb, false);
    }

    #[test]
    fn accepts_what_the_game_does() {
        for steps in [
            // A miss, and then the power that it takes away.
            &[
                (|c| values(c, 2, 3, 50)) as fn(&mut Checker),
                |c| {
                    miss(c, 50);
                    values(c, 1, 3, 50);
                },
                |c| values(c, 1, 3, 0),
                |c| values(c, 1, 3, 64),
            ][..],
            // The fifth piece, and a bomb with an item in the same frame.
            &[
                |c| values(c, 2, 4, 50),
                |c| {
                    bomb(c, 50, 31);
                    values(c, 3, 0, 31);
                },
            ],
            // The power was gone one frame before the bomb.
            &[|c| values(c, 2, 0, 50), |c| bomb(c, 30, 30)],
            // An item that is worth a bomb, in the same frame.
            &[
                |c| values(c, 2, 0, 50),
                |c| bomb(c, 50, 51),
                |c| bomb(c, 51, 31),
                |c| bomb(c, 31, 31),
            ],
            // All lives.
            &[|c| values(c, 9, 2, 0), |c| values(c, 9, 0, 0)],
            // Anything may have happened.
            &[
                |c| values(c, 5, 2, 50),
                |c| {
                    c.forget();
                    values(c, 1, 0, 0);
                },
            ],
            // The power of a miss before the gap, and a bomb on each side of it.
            &[
                |c| values(c, 5, 2, 50),
                |c| {
                    c.forget();
                    values(c, 4, 2, 50);
                },
                |c| values(c, 4, 2, 0),
            ],
            &[
                |c| values(c, 5, 2, 50),
                |c| bomb(c, 50, 50),
                |c| {
                    c.forget();
                    values(c, 5, 2, 50);
                },
                |c| bomb(c, 50, 50),
            ],
        ] {
            assert_eq!(kinds(steps), []);
        }
    }

    #[test]
    fn finds_what_nothing_explains() {
        for (steps, want) in [
            (
                &[(|c| values(c, 2, 3, 50)) as fn(&mut Checker), |c| {
                    values(c, 2, 2, 50)
                }][..],
                Kind::LivesLost,
            ),
            (
                &[|c| values(c, 2, 3, 0), |c| values(c, 3, 3, 0)],
                Kind::LivesGained,
            ),
            // A miss that takes no life.
            (&[|c| values(c, 2, 3, 0), |c| miss(c, 0)], Kind::LivesGained),
            (
                &[|c| values(c, 2, 3, 50), |c| values(c, 2, 3, 49)],
                Kind::PowerLost,
            ),
            (
                &[|c| values(c, 2, 3, 50), |c| bomb(c, 50, 29)],
                Kind::PowerLost,
            ),
            (
                &[
                    |c| values(c, 2, 3, 50),
                    |c| bomb(c, 50, 50),
                    |c| bomb(c, 50, 50),
                ],
                Kind::PowerKept,
            ),
            (
                &[
                    |c| values(c, 2, 3, 50),
                    |c| {
                        miss(c, 50);
                        c.lives(Some(1));
                    },
                    |c| values(c, 1, 3, 50),
                ],
                Kind::PowerKept,
            ),
            (
                &[|c| values(c, 2, 3, 81), |c| values(c, 2, 3, 81)],
                Kind::PowerRange,
            ),
            // The row of a bomb comes before the sample.
            (
                &[
                    |c| values(c, 2, 3, 50),
                    |c| {
                        bomb(c, 500, 480);
                        values(c, 2, 3, 480);
                    },
                    |c| values(c, 2, 3, 480),
                ],
                Kind::PowerRange,
            ),
            // Long after something was missing.
            (
                &[
                    |c| {
                        c.forget();
                        values(c, 2, 3, 50);
                    },
                    |c| values(c, 2, 3, 50),
                    |c| values(c, 2, 3, 30),
                ],
                Kind::PowerLost,
            ),
        ] {
            assert_eq!(kinds(steps), [want]);
        }
    }
}
