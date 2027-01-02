//! Finds out whether thprac made the game easier (design.md, section 8.3).

use crate::log::{Header, Thprac};
use serde::Serialize;

/// As in the log.
pub const NAMES: [&str; 5] = ["invincible", "lives", "power", "time", "bomb"];

/// The first and the last version of the file for which the source was checked: all between them change the game at the
/// places that the recorder looks at. A newer one may do it somewhere else. The files of the releases before 2.2.0.0 all
/// say 2.0.0.102, so those that were checked cannot be told from older ones. **Raise `VERSION` together with this.**
const CHECKED: [[u32; 4]; 2] = [[2, 2, 0, 0], [2, 3, 1, 1]];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Cheats {
    None,
    /// At any time until the run was decided.
    Used {
        names: Vec<&'static str>,
    },
    /// None was seen, but one may have been used.
    Unknown,
}

pub struct Finder {
    /// The recorder looks for cheats.
    detects: bool,
    thprac: bool,
    /// The run is decided, and only a menu is open. What is switched on there is for the next run.
    pub over: bool,
    /// One may have been used without being seen.
    uncertain: bool,
    used: [bool; NAMES.len()],
}

impl Finder {
    pub fn new(header: &Header) -> Self {
        let has = |list: &[String]| list.iter().any(|t| t == "thprac");
        Self {
            detects: has(&header.detects),
            thprac: has(&header.tools),
            over: false,
            uncertain: false,
            used: [false; NAMES.len()],
        }
    }

    pub fn add(&mut self, row: &Thprac) {
        if self.over {
            return;
        }
        self.thprac = true;
        for (used, on) in self.used.iter_mut().zip(row.cheats) {
            *used |= on == Some(true);
            self.uncertain |= on.is_none();
        }
        let [first, last] = CHECKED;
        self.uncertain |= !row.version.is_some_and(|v| first <= v && v <= last);
    }

    /// `missing` tells whether a part of the log is missing. `None` if the recorder did not look for cheats.
    pub fn finish(&self, missing: bool) -> Option<Cheats> {
        let names: Vec<_> = NAMES
            .into_iter()
            .zip(self.used)
            .filter_map(|(name, used)| used.then_some(name))
            .collect();
        if !names.is_empty() {
            return Some(Cheats::Used { names });
        }
        self.detects
            .then_some(if self.uncertain || self.thprac && missing {
                Cheats::Unknown
            } else {
                Cheats::None
            })
    }
}
