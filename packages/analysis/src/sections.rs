//! Finds the section in which the game is. The table and the method are described in `packages/sections/README.md`.

use crate::log::{Boss, Location};
use serde::Deserialize;
use std::collections::BTreeMap;

const TH11: &str = include_str!("../../sections/th11.json");

/// In the order of the numbers in the game.
const DIFFICULTIES: [&str; 5] = ["E", "N", "H", "L", "X"];

#[derive(Deserialize)]
pub struct Table {
    pub version: u32,
    stages: Vec<StageTable>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageTable {
    stage: i64,
    /// In the order of the table.
    pub sections: Vec<Section>,
    pub life_pieces: Vec<LifePiece>,
    chapter_marks: Vec<u32>,
    files: Vec<File>,
}

#[derive(Deserialize)]
pub struct Section {
    pub id: String,
    pub kind: Kind,
    #[serde(default)]
    difficulties: Option<Vec<String>>,
    #[serde(default)]
    character: Option<i64>,
    #[serde(default)]
    shot: Option<i64>,
    /// The number of the spell card on each difficulty.
    #[serde(default)]
    spells: BTreeMap<String, i64>,
}

/// An attack that leaves a life piece, unless the player misses or its time runs out.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LifePiece {
    pub section: String,
    /// Misses count from the beginning of this section, which comes just before.
    #[serde(default)]
    pub since: Option<String>,
    /// It can appear before the section ends.
    #[serde(default)]
    pub early: bool,
    /// Because of a bug of the game, there is none if the time of the attack before ran out.
    #[serde(default)]
    pub lost_after_timeout: bool,
    /// The place in the script of the stage where the enemy that has it appears.
    #[serde(default)]
    pub appears: Option<u32>,
    /// Misses only count after the boss has come to this file and offset, where a procedure begins.
    #[serde(default)]
    pub misses_from: Option<(usize, u32)>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Chapter,
    Midboss,
    Boss,
    Intro,
    Clear,
}

#[derive(Deserialize)]
struct File {
    layout: String,
    size: u32,
    regions: Vec<Region>,
    calls: Vec<(u32, u32)>,
}

#[derive(Deserialize)]
struct Region {
    at: u32,
    #[serde(default)]
    script: bool,
    #[serde(default)]
    idle: bool,
    #[serde(default)]
    section: Option<String>,
}

impl Table {
    /// `None` if there is no table for this game.
    pub fn of(game: &str) -> Option<Self> {
        (game == "th11").then(|| serde_json::from_str(TH11).expect("The table is tested"))
    }

    pub fn stage(&self, stage: i64) -> Option<&StageTable> {
        self.stages.iter().find(|s| s.stage == stage)
    }
}

impl Section {
    /// The number of its spell card, if it is one.
    pub fn spell(&self, difficulty: Option<i64>) -> Option<i64> {
        let letter = DIFFICULTIES.get(usize::try_from(difficulty?).ok()?)?;
        self.spells.get(*letter).copied()
    }

    /// Whether it exists with these settings, as in the header of the log. `None` if that is not known.
    pub fn exists(
        &self,
        difficulty: Option<i64>,
        character: Option<i64>,
        shot: Option<i64>,
    ) -> Option<bool> {
        let letter = || DIFFICULTIES.get(usize::try_from(difficulty?).ok()?);
        let checks = [
            match &self.difficulties {
                None => Some(true),
                Some(all) => letter().map(|l| all.iter().any(|d| d == l)),
            },
            self.character
                .map_or(Some(true), |c| character.map(|now| now == c)),
            self.shot.map_or(Some(true), |s| shot.map(|now| now == s)),
        ];
        if checks.contains(&Some(false)) {
            Some(false)
        } else {
            checks.iter().all(Option::is_some).then_some(true)
        }
    }
}

impl StageTable {
    fn find(&self, matches: impl Fn(&Section) -> bool) -> Option<usize> {
        self.sections.iter().position(matches)
    }

    fn of_kind(&self, kind: Kind) -> Option<usize> {
        self.find(|s| s.kind == kind)
    }

    /// The first section of the stage is its first chapter, and the others follow.
    fn chapter(&self, position: u32) -> usize {
        self.chapter_marks.iter().filter(|&&m| position > m).count()
    }
}

/// The value cannot be known until the log says it again.
type Known<T> = Option<T>;

/// What the log says about the scripts, and what can be concluded from it. Only valid for one stage.
#[derive(Default)]
pub struct Tracker {
    layouts: BTreeMap<usize, String>,
    main: Option<Location>,
    bosses: BTreeMap<usize, Boss>,
    /// A row could not be read, so any of the values above may be out of date.
    damaged: bool,
    /// The last result of `update`, until something changes.
    place: Option<Place>,

    /// How far the script of the stage has come. A procedure that it calls counts as the place of the call.
    position: Known<u32>,
    /// The lowest position that is possible, to find out from where a procedure was called.
    reached: u32,
    /// Nothing is missing since `reached`.
    continuous: bool,
    /// The procedure that the script has called, by its start.
    inside: Option<u32>,
    /// The attack of the boss. `Some(None)` if it has not attacked yet.
    attack: Known<Option<usize>>,
    /// Whether the boss of the stage has been fought.
    fought: Known<bool>,
}

/// What `Tracker::update` finds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    /// Index into the sections of the stage. `None` if it is not known.
    pub section: Option<usize>,
    /// The chapter that passes while the player still fights a midboss.
    pub hidden: Option<usize>,
    /// The script of the stage has not appeared yet, which is normal at the very beginning.
    pub waiting: bool,
}

impl Tracker {
    pub fn new() -> Self {
        let mut new = Self::default();
        new.rewind();
        new
    }

    pub fn set_layout(&mut self, file: usize, layout: Option<&str>) {
        self.place = None;
        match layout {
            Some(l) => self.layouts.insert(file, l.to_owned()),
            None => self.layouts.remove(&file),
        };
    }

    pub fn set_main(&mut self, main: Option<Location>) {
        self.place = None;
        self.main = main;
    }

    pub fn set_boss(&mut self, slot: usize, boss: Boss) {
        self.place = None;
        self.bosses.insert(slot, boss);
    }

    /// The stage starts again. The log repeats all values after this.
    pub fn rewind(&mut self) {
        self.place = None;
        self.damaged = false;
        self.position = None;
        self.reached = 0;
        self.continuous = true;
        self.inside = None;
        self.attack = Some(None);
        self.fought = Some(false);
    }

    /// Something may have happened that is not in the log. The values are correct again, but not what follows from
    /// the earlier ones.
    pub fn gap(&mut self) {
        self.place = None;
        // The procedure may still be the same one, whose call is just before `reached`.
        if self.inside.take().is_some() {
            self.reached = self.reached.saturating_sub(1);
        }
        self.position = None;
        self.continuous = false;
        self.lose_boss();
    }

    fn lose_boss(&mut self) {
        self.attack = None;
        if self.fought == Some(false) {
            self.fought = None;
        }
    }

    pub fn damage(&mut self) {
        self.place = None;
        self.damaged = true;
    }

    /// Whether the enemy of this piece is there, or its misses count, if the table says when. Only valid after `update`.
    pub fn has_started(&self, stage: &StageTable, piece: &LifePiece) -> bool {
        let in_procedure = |(file, offset): (usize, u32)| {
            self.bosses.values().any(|boss| {
                let Boss::At(at) = boss else { return false };
                let region = self.region(stage, *at);
                at.file == file && region.is_some_and(|(_, r)| r.at == offset)
            })
        };
        piece.appears.is_some_and(|at| self.has_passed(stage, at))
            || piece.misses_from.is_some_and(in_procedure)
    }

    /// Whether the script of the stage has executed the instruction at this offset. Only valid after `update`.
    fn has_passed(&self, stage: &StageTable, offset: u32) -> bool {
        let Some(main) = self.main else { return false };
        let (Some((file, now)), Some((_, target))) = (
            self.region(stage, main),
            self.region(stage, Location { offset, ..main }),
        ) else {
            return false;
        };
        if now.at == target.at {
            return main.offset > offset;
        }
        // The script has come back from the procedure that contains it.
        let call = file.calls.iter().find(|&&(_, to)| to == target.at);
        now.script && call.is_some_and(|&(from, _)| main.offset > from)
    }

    /// Call this once per frame, after all of its rows.
    pub fn update(&mut self, stage: &StageTable) -> Place {
        if let Some(place) = self.place {
            return place;
        }
        let place = self.find(stage);
        self.place = Some(place);
        place
    }

    fn find(&mut self, stage: &StageTable) -> Place {
        let matches = |(&i, layout): (&usize, &String)| {
            stage.files.get(i).is_some_and(|f| f.layout == *layout)
        };
        if self.damaged || !self.layouts.iter().all(matches) {
            return Place::default();
        }
        self.follow_script(stage);
        let chapter = self.position.map(|p| stage.chapter(p));

        let Some(occupied) = self.follow_bosses(stage) else {
            self.lose_boss();
            return Place::default();
        };
        if !occupied {
            self.attack = Some(None);
            // The boss of the stage comes in the last chapter.
            if self.fought.is_none() && chapter.is_some_and(|c| c < stage.chapter_marks.len()) {
                self.fought = Some(false);
            }
            let section = match self.fought {
                Some(true) => stage.of_kind(Kind::Clear),
                Some(false) => chapter,
                None => None,
            };
            return Place {
                section,
                hidden: None,
                waiting: self.main.is_none() && self.position.is_none() && self.continuous,
            };
        }
        let section = self
            .attack
            .and_then(|a| a.or_else(|| stage.of_kind(Kind::Intro)));
        let midboss = section.is_some_and(|s| stage.sections[s].kind == Kind::Midboss);
        Place {
            section,
            hidden: chapter.filter(|_| midboss),
            waiting: false,
        }
    }

    fn follow_script(&mut self, stage: &StageTable) {
        // When the script has ended, it stays where it was.
        let Some(at) = self.main else { return };
        let Some((file, region)) = self.region(stage, at) else {
            self.position = None;
            self.continuous = false;
            return;
        };
        if region.script {
            self.position = Some(at.offset);
            self.reached = at.offset;
            self.continuous = true;
            self.inside = None;
        } else if self.inside != Some(region.at) {
            let mut calls = file
                .calls
                .iter()
                .filter(|&&(from, to)| to == region.at && from >= self.reached)
                .map(|&(from, _)| from);
            // The call itself has been executed.
            let next = calls.next().map(|from| from + 1);
            // Without knowing what came before, it could also be one of the later calls.
            self.position = next.filter(|_| self.continuous || calls.next().is_none());
            self.continuous = self.position.is_some();
            if let Some(position) = self.position {
                self.reached = position;
                self.inside = Some(region.at);
            }
        }
    }

    /// Returns whether a boss is there, or `None` if that is not known.
    fn follow_bosses(&mut self, stage: &StageTable) -> Option<bool> {
        let mut occupied = false;
        for boss in self.bosses.values() {
            let at = match boss {
                Boss::None => continue,
                Boss::Unreadable => return None,
                Boss::At(at) => *at,
            };
            let (_, region) = self.region(stage, at)?;
            occupied |= !region.idle;
            if let Some(id) = &region.section {
                let section = stage.find(|s| s.id == *id)?;
                self.attack = Some(Some(section));
                self.fought = Some(stage.sections[section].kind == Kind::Boss);
            }
        }
        Some(occupied)
    }

    /// `None` if the place is not in the table.
    fn region<'a>(&self, stage: &'a StageTable, at: Location) -> Option<(&'a File, &'a Region)> {
        let file = stage.files.get(at.file)?;
        if !self.layouts.contains_key(&at.file) || at.offset >= file.size {
            return None;
        }
        let next = file.regions.partition_point(|r| r.at <= at.offset);
        Some((file, file.regions.get(next.checked_sub(1)?)?))
    }
}
