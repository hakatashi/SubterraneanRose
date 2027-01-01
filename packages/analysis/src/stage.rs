//! Collects what happens in one stage, and assigns it to the sections.

use crate::hits::{self, Outcome, Start};
use crate::life_pieces::{self, LifePiece};
use crate::log;
use crate::sections::{self, Kind, Place, StageTable, Tracker};
use crate::{Bomb, Counts, Hit, Miss, Moment};
use serde::Serialize;
use std::collections::BTreeMap;

/// The character and the equipment of Marisa C, whose bomb protects from hits.
const SHIELD: (Option<i64>, Option<i64>) = (Some(1), Some(2));
const PIECES_OF_A_LIFE: i64 = 5;
/// The recorder does not find the script of the stage in the first 30 frames or so. Later, it should be there.
const LONGEST_WAIT: i64 = 60;

/// The first and the last frame within the stage.
type Span = [i64; 2];

#[derive(Debug, Serialize)]
pub struct Stage {
    pub stage: i64,
    /// Counted in screen updates.
    pub frames: [i64; 2],
    /// Nothing is missing, and the section was always known.
    pub complete: bool,
    #[serde(flatten)]
    pub counts: Counts,
    /// All that exist with the settings of the run, in the order of the table. `None` if there is no table.
    pub sections: Option<Vec<Section>>,
    /// What could not be assigned to a section. It is included in the counts of the stage.
    pub unassigned: Counts,
    /// `None` if there is no table.
    pub life_pieces: Option<LostPieces>,
    /// The lives and their pieces at the end of the stage, if they are known. The lives are -1 if the game is over.
    pub lives_at_end: Option<[i64; 2]>,
    /// Frame, lives, and pieces, whenever one of them changed.
    pub lives: Vec<(i64, Option<i64>, Option<i64>)>,
    /// Frame and power, whenever it changed. It is known every 10 frames.
    pub power: Vec<(i64, Option<i64>)>,
    /// What is missing: the last frame before it and the first one after it.
    pub gaps: Vec<Span>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct LostPieces {
    /// Including those that were lost because of the attack before.
    pub timeout: u32,
    pub uncollected: u32,
    /// For these, it is not known whether they were lost. If something is missing in the log, this includes the
    /// sections that the player may have passed in this time.
    pub unknown: u32,
}

/// What ended a run without bombs, or without hits.
#[derive(Clone, Debug)]
pub struct Break {
    pub at: Moment,
    /// Something before this is missing in the stage.
    pub maybe_earlier: bool,
}

#[derive(Debug, Serialize)]
pub struct Spell {
    pub number: i64,
    /// Whether the game gave the bonus. `None` if the run ended before that, or if it is not known.
    pub captured: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct Section {
    pub id: String,
    /// `Some(false)` if the player did not get here. `None` if that is not known.
    pub passed: Option<bool>,
    /// The beginning or the end of one of the visits is missing, so more may have happened than was counted. If the
    /// stage is not complete, there may also be other visits.
    pub incomplete: bool,
    #[serde(flatten)]
    pub counts: Counts,
    pub visits: Vec<Span>,
    /// When this chapter passed while the player still fought a midboss. This is not a visit.
    pub hidden: Vec<Span>,
    /// The sum of the visits in frames. `None` if it is incomplete.
    pub length: Option<i64>,
    /// `None` if it is not a spell card, or if the difficulty is not known.
    pub spell: Option<Spell>,
    /// `None` if this section has no piece, or if the run ended before the attack did, without a miss.
    pub life_piece: Option<LifePiece>,
    /// At the beginning of the first visit.
    pub power_start: Option<i64>,
    /// The sum of all increases. `None` if something is missing.
    pub power_gained: Option<i64>,
}

/// From the header of the log.
#[derive(Clone, Copy)]
pub struct Settings {
    /// Whether it is known how the game shows that the player is hit.
    pub knows_hits: bool,
    /// What a bomb costs. `None` if it is not known how the power changes in this game.
    pub bomb_power: Option<i64>,
    pub difficulty: Option<i64>,
    pub character: Option<i64>,
    pub shot: Option<i64>,
}

#[derive(Clone, Default)]
struct Progress {
    incomplete: bool,
    counts: Counts,
    visits: Vec<Span>,
    hidden: Vec<Span>,
    power_start: Option<i64>,
    power_gained: i64,
    /// The power was not known at the end of some frame.
    power_unknown: bool,
}

pub struct StageLog<'a> {
    pub stage: i64,
    pub tracker: Tracker,
    table: Option<&'a StageTable>,
    ticks: [i64; 2],
    complete: bool,
    counts: Counts,
    unassigned: Counts,
    /// In the order of the table.
    sections: Vec<Progress>,
    /// Where the player was at the end of the last frame.
    place: Place,
    settings: Settings,
    record: life_pieces::Record,
    /// The one that `Tracker::has_started` is about. A stage has at most one.
    starting_piece: Option<&'a sections::LifePiece>,
    /// By the number of the spell card. `None` while it is active and could still be captured.
    spells: BTreeMap<i64, Option<bool>>,
    /// The last values. `None` if they are not known.
    lives: Option<i64>,
    pieces: Option<i64>,
    power: Option<i64>,
    /// A miss takes the power away some frames later.
    losing_power: bool,
    lives_changes: Vec<(i64, Option<i64>, Option<i64>)>,
    power_changes: Vec<(i64, Option<i64>)>,
    gaps: Vec<Span>,
    end_missing: bool,
    extends: u32,
    pub hits: hits::Tracker,
    first_hit: Option<Break>,
    pub first_bomb: Option<Break>,
    /// There may have been hits or bombs that are not in the log.
    pub unseen: bool,

    // The current frame.
    frame: i64,
    last_frame: i64,
    first_frame: bool,
    after_gap: bool,
    bombs: Vec<Bomb>,
    misses: Vec<Miss>,
    /// The lives before this frame.
    lives_before: Option<i64>,
    power_gained: i64,
}

impl<'a> StageLog<'a> {
    pub fn new(stage: i64, tick: i64, table: Option<&'a StageTable>, settings: Settings) -> Self {
        Self {
            stage,
            tracker: Tracker::new(),
            table,
            ticks: [tick, tick],
            complete: true,
            counts: Counts::new(settings.knows_hits),
            unassigned: Counts::new(settings.knows_hits),
            sections: vec![
                Progress {
                    counts: Counts::new(settings.knows_hits),
                    ..Progress::default()
                };
                table.map_or(0, |t| t.sections.len())
            ],
            place: Place::default(),
            settings,
            record: life_pieces::Record::default(),
            starting_piece: table.and_then(|t| {
                let mut pieces = t.life_pieces.iter();
                pieces.find(|p| p.appears.is_some() || p.misses_from.is_some())
            }),
            spells: BTreeMap::new(),
            lives: None,
            pieces: None,
            power: None,
            losing_power: false,
            lives_changes: Vec::new(),
            power_changes: Vec::new(),
            gaps: Vec::new(),
            end_missing: false,
            extends: 0,
            hits: hits::Tracker::new((settings.character, settings.shot) == SHIELD),
            first_hit: None,
            first_bomb: None,
            unseen: false,
            frame: 0,
            last_frame: 0,
            first_frame: true,
            after_gap: false,
            bombs: Vec::new(),
            misses: Vec::new(),
            lives_before: None,
            power_gained: 0,
        }
    }

    pub fn begin_frame(&mut self, tick: i64, frame: i64) {
        self.ticks[1] = tick;
        self.last_frame = self.frame;
        self.frame = frame;
        self.lives_before = self.lives;
    }

    pub fn is_first_frame(&self) -> bool {
        self.first_frame
    }

    pub fn after_gap(&self) -> bool {
        self.after_gap
    }

    pub fn miss(&mut self, miss: &log::Miss, lost_bombs: Option<u32>) {
        self.misses.push(Miss {
            tick: self.ticks[1],
            stage: self.stage,
            frame: self.frame,
            section: None,
            power: miss.power,
            lives: miss.lives,
            lost_bombs,
        });
        // The values before a gap do not help.
        if self.after_gap {
            return;
        }
        self.record.miss(self.frame);
        if let Some(power) = miss.power {
            self.gain_power(power);
            self.power = Some(power);
            self.losing_power = power > 0;
        }
    }

    pub fn bomb(&mut self, bomb: &log::Bomb) {
        let power = bomb.power.filter(|_| !self.after_gap);
        let mut before = power.map(|p| p[0]);
        if let (Some([_, after]), Some(cost)) = (power, self.settings.bomb_power) {
            if Some(after) >= before {
                // The game had taken the power away before the log noticed the bomb.
                before = Some(after + cost);
            }
            // An item may be collected in the same frame.
            self.gain_power(after + cost);
            self.power = Some(after);
        }
        self.bombs.push(Bomb {
            tick: self.ticks[1],
            stage: self.stage,
            frame: self.frame,
            section: None,
            power: before,
            deathbomb: bomb
                .player_before
                .filter(|_| !self.after_gap && self.settings.knows_hits)
                .map(|p| p == hits::HIT),
        });
    }

    pub fn sample(&mut self, power: Option<i64>) {
        if let Some(now) = power {
            if self.losing_power && self.power.is_some_and(|p| now < p) {
                self.losing_power = false;
                self.power = Some(0);
            }
            self.gain_power(now);
        }
        self.power = power;
        if self.power_changes.last().is_none_or(|p| p.1 != power) {
            self.power_changes.push((self.frame, power));
        }
    }

    fn gain_power(&mut self, now: i64) {
        self.power_gained += self.power.map_or(0, |p| (now - p).max(0));
    }

    pub fn lives(&mut self, lives: Option<i64>) {
        self.lives = lives;
        self.record.lives(self.frame, lives);
    }

    pub fn life_pieces(&mut self, pieces: Option<i64>) {
        match (self.pieces, pieces) {
            // They become a life and start from 0 again.
            (Some(before), Some(now)) => self
                .record
                .gain(self.frame, (now - before).rem_euclid(PIECES_OF_A_LIFE)),
            (_, Some(_)) => {}
            (_, None) => self.record.lose(self.frame),
        }
        self.pieces = pieces;
    }

    pub fn timeout(&mut self, timed_out: Option<bool>) {
        self.record.timeout(timed_out);
    }

    pub fn timer(&mut self, rest: Option<i64>) {
        self.record.timer(self.frame, rest);
    }

    pub fn spell(&mut self, spell: Option<log::Spell>) {
        let Some(spell) = spell else {
            self.record.lose(self.frame);
            return;
        };
        self.record.spell(spell);
        if spell.active {
            let captured = self.spells.entry(spell.number).or_default();
            *captured = if spell.capture { None } else { Some(false) };
        } else if let Some(captured @ None) = self.spells.get_mut(&spell.number) {
            *captured = Some(spell.capture);
        }
    }

    pub fn damage(&mut self) {
        self.lose_end();
        self.tracker.damage();
        self.unseen = true;
        self.record.lose(self.frame);
        self.hits.damage();
        self.forget_values();
    }

    pub fn gap(&mut self) {
        self.lose_end();
        self.after_gap = true;
        self.unseen = true;
        self.tracker.gap();
        self.record.hole(self.last_frame, self.frame);
        self.gaps.push([self.last_frame, self.frame]);
        self.hits.forget();
        self.forget_values();
    }

    /// The increases cannot be known until the log says the values again.
    fn forget_values(&mut self) {
        self.lives = None;
        self.lives_before = None;
        self.pieces = None;
        self.power = None;
        self.losing_power = false;
        self.power_gained = 0;
    }

    /// The end of the stage is missing.
    pub fn lose_last_frames(&mut self) {
        self.lose_end();
        self.record.hole(self.frame, i64::MAX);
        self.end_missing = true;
        self.unseen = true;
    }

    pub fn first_hit_or_bomb(&self) -> Option<Break> {
        let both = self.first_hit.iter().chain(&self.first_bomb);
        both.min_by_key(|b| b.at.tick).cloned()
    }

    fn moment(&self, at: Start) -> Moment {
        Moment {
            tick: at.tick,
            stage: self.stage,
            frame: at.frame,
            section: at
                .section
                .and_then(|s| Some(self.table?.sections[s].id.clone())),
        }
    }

    fn end_hit(&mut self, start: Start, outcome: Outcome, hits: &mut Vec<Hit>) {
        let counts = match start.section {
            Some(s) => &mut self.sections[s].counts,
            None => &mut self.unassigned,
        };
        for c in [counts, &mut self.counts] {
            if let Some(hits) = &mut c.hits {
                hits.add(outcome);
            }
        }
        hits.push(Hit {
            at: self.moment(start),
            outcome,
        });
    }

    /// The stage ended, so nothing tells what became of a hit just before that.
    pub fn finish_hit(&mut self, hits: &mut Vec<Hit>) {
        if let Some(start) = self.hits.finish() {
            self.end_hit(start, Outcome::Unknown, hits);
        }
    }

    /// Call this before the events of the frame are moved to the results.
    fn find_hits(&mut self, section: Option<usize>, hits: &mut Vec<Hit>) {
        if !self.settings.knows_hits {
            return;
        }
        let now = Start {
            tick: self.ticks[1],
            frame: self.frame,
            section,
        };
        let found = self.hits.finish_frame(
            now,
            hits::Events {
                miss: !self.misses.is_empty(),
                deathbomb: self.bombs.iter().any(|b| b.deathbomb == Some(true)),
                after_gap: self.after_gap,
            },
        );
        if let Some((start, outcome)) = found.ended {
            self.end_hit(start, outcome, hits);
        }
        let first = Break {
            at: self.moment(now),
            maybe_earlier: self.unseen,
        };
        if found.new && self.first_hit.is_none() {
            self.first_hit = Some(first.clone());
        }
        if !self.bombs.is_empty() && self.first_bomb.is_none() {
            self.first_bomb = Some(first);
        }
        self.unseen |= !self.hits.knows_values();
    }

    pub fn extends(&self) -> u32 {
        self.extends
    }

    /// Where the player is now.
    pub fn section(&self) -> Option<String> {
        Some(self.table?.sections[self.place.section?].id.clone())
    }

    /// Something that followed the last known place is missing.
    pub fn lose_end(&mut self) {
        self.complete = false;
        if let Some(s) = self.place.section {
            self.sections[s].incomplete = true;
        }
    }

    pub fn rewind(&mut self) {
        self.tracker.rewind();
        self.place = Place {
            waiting: true,
            ..Place::default()
        };
        self.record.rewind(self.table);
        self.hits.forget();
        self.forget_values();
        self.spells.clear();
        self.lives_changes.clear();
        self.power_changes.clear();
        self.gaps.clear();
    }

    /// Call this after all rows of a frame, because their order does not matter.
    pub fn finish_frame(
        &mut self,
        misses: &mut Vec<Miss>,
        bombs: &mut Vec<Bomb>,
        hits: &mut Vec<Hit>,
    ) {
        let mut place = self
            .table
            .map_or_else(Place::default, |t| self.tracker.update(t));
        place.waiting &= self.frame <= LONGEST_WAIT;
        let before = self.place;
        let was_known = before.section.is_some() || before.waiting || self.first_frame;
        if place.section.is_none() && !place.waiting && self.table.is_some() {
            self.lose_end();
        }
        // The last frame before a gap is known, but not when the section ended.
        let end = (!self.after_gap).then_some(self.frame - 1);
        enter(
            &mut self.sections,
            |p| &mut p.visits,
            before.section,
            place.section,
            end,
            self.frame,
        );
        enter(
            &mut self.sections,
            |p| &mut p.hidden,
            before.hidden,
            place.hidden,
            end,
            self.frame,
        );
        if let Some(s) = place.section
            && (self.after_gap || !was_known)
        {
            self.sections[s].incomplete = true;
        }

        let started = !self.record.has_started()
            && self
                .table
                .zip(self.starting_piece)
                .is_some_and(|(t, p)| self.tracker.has_started(t, p));
        // At the very beginning, nothing can happen.
        if !place.waiting {
            self.record.finish_frame(self.frame, place.section, started);
        }
        if self.lives_changes.last().map(|l| (l.1, l.2)) != Some((self.lives, self.pieces)) {
            self.lives_changes
                .push((self.frame, self.lives, self.pieces));
        }
        if let (Some(before), Some(now)) = (self.lives_before, self.lives) {
            let misses = self.misses.len().try_into().unwrap_or(0);
            self.extends += u32::try_from(now - before + misses).unwrap_or(0);
        }
        if let Some(s) = place.section
            && self.sections[s].visits.len() == 1
            && self.sections[s].visits[0][0] == self.frame
            && !self.sections[s].incomplete
        {
            self.sections[s].power_start = self.power;
        }
        if let Some(s) = place.section {
            self.sections[s].power_unknown |= self.power.is_none();
        }

        // What the first frame after a gap reports may have happened during the gap, in another section.
        let event_section = place.section.filter(|_| !self.after_gap);
        self.find_hits(event_section, hits);
        let counts = match event_section {
            Some(s) => &mut self.sections[s].counts,
            None => &mut self.unassigned,
        };
        for c in [counts, &mut self.counts] {
            c.bombs += u32::try_from(self.bombs.len()).unwrap_or(u32::MAX);
            for miss in &self.misses {
                c.miss(miss.lost_bombs);
            }
        }
        if let Some(s) = event_section {
            self.sections[s].power_gained += self.power_gained;
        }
        self.power_gained = 0;
        let section = || event_section.and_then(|s| Some(self.table?.sections[s].id.clone()));
        misses.extend(self.misses.drain(..).map(|miss| Miss {
            section: section(),
            ..miss
        }));
        bombs.extend(self.bombs.drain(..).map(|bomb| Bomb {
            section: section(),
            ..bomb
        }));
        self.first_frame = false;
        self.after_gap = false;
        self.place = place;
    }

    /// `continues` is whether another stage follows.
    pub fn result(self, continues: bool) -> Stage {
        let settings = self.settings;
        let end = self.lives.zip(self.pieces).filter(|_| !self.end_missing);
        let mut lost = LostPieces::default();
        let sections = self.table.map(|table| {
            let pieces = self
                .record
                .result(table, settings.difficulty, self.frame, continues);
            let all = table.sections.iter().zip(self.sections).zip(pieces);
            all.filter_map(|((section, p), mut life_piece)| {
                let exists = section.exists(settings.difficulty, settings.character, settings.shot);
                let passed = if !p.visits.is_empty() {
                    Some(true)
                } else if exists == Some(false) {
                    return None;
                } else {
                    (self.complete && exists.is_some()).then_some(false)
                };
                if passed.is_none() && table.life_pieces.iter().any(|l| l.section == section.id) {
                    life_piece = Some(LifePiece::Unknown);
                }
                match life_piece {
                    Some(LifePiece::Timeout | LifePiece::PreviousTimeout) => lost.timeout += 1,
                    Some(LifePiece::Uncollected) => lost.uncollected += 1,
                    Some(LifePiece::Unknown) => lost.unknown += 1,
                    _ => {}
                }
                // Only chapters can come twice in a stage.
                let all_visits = self.complete || section.kind != Kind::Chapter;
                let complete = passed == Some(true) && !p.incomplete && all_visits;
                let length = p.visits.iter().map(|v| v[1] - v[0] + 1).sum();
                Some(Section {
                    id: section.id.clone(),
                    passed,
                    incomplete: p.incomplete,
                    counts: p.counts,
                    visits: p.visits,
                    hidden: p.hidden,
                    length: complete.then_some(length),
                    spell: section.spell(settings.difficulty).map(|number| Spell {
                        number,
                        captured: self.spells.get(&number).copied().flatten(),
                    }),
                    life_piece,
                    power_start: p.power_start.filter(|_| all_visits),
                    power_gained: settings
                        .bomb_power
                        .filter(|_| complete && !p.power_unknown)
                        .map(|_| p.power_gained),
                })
            })
            .collect()
        });
        Stage {
            stage: self.stage,
            frames: self.ticks,
            complete: self.complete,
            counts: self.counts,
            life_pieces: self.table.map(|_| lost),
            sections,
            unassigned: self.unassigned,
            lives_at_end: end.map(Into::into),
            lives: self.lives_changes,
            power: self.power_changes,
            gaps: self.gaps,
        }
    }
}

/// Extends the last span, or ends it and begins a new one. Frames in which nothing changed are not in the log, so a
/// span ends just before the next one begins, unless `end` is not known.
fn enter(
    sections: &mut [Progress],
    spans: impl Fn(&mut Progress) -> &mut Vec<Span>,
    before: Option<usize>,
    now: Option<usize>,
    end: Option<i64>,
    frame: i64,
) {
    if let Some(s) = before.filter(|_| before != now)
        && let (Some(span), Some(end)) = (spans(&mut sections[s]).last_mut(), end)
    {
        span[1] = end;
    }
    if let Some(s) = now {
        let spans = spans(&mut sections[s]);
        match spans.last_mut() {
            Some(span) if before == now => span[1] = frame,
            _ => spans.push([frame, frame]),
        }
    }
}
