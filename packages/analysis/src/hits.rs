//! Tells what became of each hit, from the state of the player (design.md, section 3 and appendix A.3).

use serde::Serialize;

/// The player was hit, and can still use a bomb.
pub const HIT: i64 = 4;
const NORMAL: i64 = 1;
/// The game decides after 8 frames.
const LONGEST: i64 = 8;

/// Which hits that were not misses there were. Misses are counted on their own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct HitCounts {
    pub deathbombs: u32,
    /// An ability made the hit harmless.
    pub shielded: u32,
    /// The log does not tell what became of them.
    pub unknown: u32,
}

impl HitCounts {
    pub fn add(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Deathbomb => self.deathbombs += 1,
            Outcome::Shielded => self.shielded += 1,
            Outcome::Unknown => self.unknown += 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Deathbomb,
    Shielded,
    Unknown,
}

/// When the player was hit.
#[derive(Clone, Copy, Debug)]
pub struct Start {
    pub tick: i64,
    pub frame: i64,
    /// Index into the table of the stage.
    pub section: Option<usize>,
}

/// What else happened in a frame.
#[derive(Clone, Copy, Debug)]
pub struct Events {
    pub miss: bool,
    /// A bomb began while the player was hit.
    pub deathbomb: bool,
    pub after_gap: bool,
}

#[derive(Debug, Default)]
pub struct Found {
    /// A hit, a miss included, that no earlier frame showed.
    pub new: bool,
    /// Without misses.
    pub ended: Option<(Start, Outcome)>,
}

pub struct Tracker {
    /// The bomb of this character protects from hits.
    shield: bool,
    /// The last values, and those at the end of the frame before. `None` if they are not known.
    player: Option<i64>,
    player_before: Option<i64>,
    bombing: Option<i64>,
    bombing_before: Option<i64>,
    current: Option<Start>,
    /// Something is missing since the current hit.
    uncertain: bool,
    /// A row of this frame was unreadable.
    damaged: bool,
}

impl Tracker {
    pub fn new(shield: bool) -> Self {
        Self {
            shield,
            player: None,
            player_before: None,
            bombing: None,
            bombing_before: None,
            current: None,
            uncertain: false,
            damaged: false,
        }
    }

    pub fn set_player(&mut self, state: Option<i64>) {
        self.player = state;
    }

    pub fn set_bombing(&mut self, state: Option<i64>) {
        self.bombing = state;
    }

    pub fn knows_values(&self) -> bool {
        self.player.is_some() && self.bombing.is_some()
    }

    /// The values are not known until the log says them again.
    pub fn forget(&mut self) {
        self.player = None;
        self.player_before = None;
        self.bombing = None;
        self.bombing_before = None;
        self.uncertain = true;
    }

    /// An unreadable row may have been a new value, but those that were read before it are still true for this frame.
    pub fn damage(&mut self) {
        self.uncertain = true;
        self.damaged = true;
    }

    /// Call this after all rows of a frame.
    pub fn finish_frame(&mut self, now: Start, events: Events) -> Found {
        let mut found = Found::default();
        let before = self.current;
        if let Some(start) = before {
            let outcome = if events.miss {
                None
            } else if events.deathbomb {
                Some(Outcome::Deathbomb)
            } else if self.player.is_none() {
                // Wait for the next value.
                return self.end_frame(found);
            } else if self.player == Some(HIT) {
                let same = if events.after_gap {
                    now.frame - start.frame <= LONGEST
                } else {
                    self.player_before.is_some()
                };
                if same {
                    return self.end_frame(found);
                }
                Some(Outcome::Unknown)
            } else if self.shield
                && self.player == Some(NORMAL)
                && self.bombing_before.is_some_and(|b| b != 0)
                && !self.uncertain
            {
                // Nothing but the bomb can end the hit without a miss or a new bomb.
                Some(Outcome::Shielded)
            } else {
                Some(Outcome::Unknown)
            };
            found.ended = outcome.map(|o| (start, o));
            self.current = None;
        } else if events.miss || events.deathbomb {
            found.new = true;
            found.ended = events.deathbomb.then_some((now, Outcome::Deathbomb));
        }
        // The player can be hit again in the frame in which the last hit ended.
        if self.player == Some(HIT) {
            self.current = Some(now);
            self.uncertain = events.after_gap || self.damaged;
            found.new = true;
        }
        self.end_frame(found)
    }

    fn end_frame(&mut self, found: Found) -> Found {
        self.player_before = self.player;
        self.bombing_before = self.bombing;
        if std::mem::take(&mut self.damaged) {
            self.forget();
        }
        found
    }

    /// The hit that had not ended yet.
    pub fn finish(&mut self) -> Option<Start> {
        self.current.take()
    }
}
