//! Collects what happens in one stage, and assigns it to the sections.

use crate::log;
use crate::sections::{Place, StageTable, Tracker};
use crate::{Counts, Miss};
use serde::Serialize;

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
}

/// From the header of the log.
#[derive(Clone, Copy)]
pub struct Settings {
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

    // The current frame.
    frame: i64,
    first_frame: bool,
    after_gap: bool,
    bombs: u32,
    misses: Vec<Miss>,
}

impl<'a> StageLog<'a> {
    pub fn new(stage: i64, tick: i64, table: Option<&'a StageTable>) -> Self {
        Self {
            stage,
            tracker: Tracker::new(),
            table,
            ticks: [tick, tick],
            complete: true,
            counts: Counts::default(),
            unassigned: Counts::default(),
            sections: vec![Progress::default(); table.map_or(0, |t| t.sections.len())],
            place: Place::default(),
            frame: 0,
            first_frame: true,
            after_gap: false,
            bombs: 0,
            misses: Vec::new(),
        }
    }

    pub fn begin_frame(&mut self, tick: i64, frame: i64) {
        self.ticks[1] = tick;
        self.frame = frame;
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
    }

    pub fn bomb(&mut self) {
        self.bombs += 1;
    }

    pub fn damage(&mut self) {
        self.lose_end();
        self.tracker.damage();
    }

    pub fn gap(&mut self) {
        self.lose_end();
        self.after_gap = true;
        self.tracker.gap();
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
    }

    /// Call this after all rows of a frame, because their order does not matter.
    pub fn finish_frame(&mut self, misses: &mut Vec<Miss>) {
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

        // What the first frame after a gap reports may have happened during the gap, in another section.
        let event_section = place.section.filter(|_| !self.after_gap);
        let counts = match event_section {
            Some(s) => &mut self.sections[s].counts,
            None => &mut self.unassigned,
        };
        for c in [counts, &mut self.counts] {
            c.bombs += self.bombs;
            for miss in &self.misses {
                c.miss(miss.lost_bombs);
            }
        }
        for mut miss in self.misses.drain(..) {
            miss.section = event_section.and_then(|s| Some(self.table?.sections[s].id.clone()));
            misses.push(miss);
        }
        self.bombs = 0;
        self.first_frame = false;
        self.after_gap = false;
        self.place = place;
    }

    pub fn result(self, settings: Settings) -> Stage {
        let sections = self.table.map(|table| {
            let all = table.sections.iter().zip(self.sections);
            all.filter_map(|(section, p)| {
                let exists = section.exists(settings.difficulty, settings.character, settings.shot);
                let passed = if !p.visits.is_empty() {
                    Some(true)
                } else if exists == Some(false) {
                    return None;
                } else {
                    (self.complete && exists.is_some()).then_some(false)
                };
                Some(Section {
                    id: section.id.clone(),
                    passed,
                    incomplete: p.incomplete,
                    counts: p.counts,
                    visits: p.visits,
                    hidden: p.hidden,
                })
            })
            .collect()
        });
        Stage {
            stage: self.stage,
            frames: self.ticks,
            complete: self.complete,
            counts: self.counts,
            sections,
            unassigned: self.unassigned,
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
