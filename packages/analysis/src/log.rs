//! Reads the rows of an event log. Unknown rows and extra columns are ignored, unreadable rows are counted.

use crate::cheats;
use serde::Serialize;
use serde_json::Value;

const NEWEST_VERSION: i64 = 1;
#[rustfmt::skip]
const REQUIRED: [&str; 14] = [
    "run", "kind", "game", "exe", "mod", "loader", "tools", "started", "difficulty", "character", "shot", "initial",
    "score_unit", "sample",
];
const REASONS: [&str; 6] = ["clear", "gameover", "retry", "title", "exit", "unknown"];

#[derive(Debug)]
pub enum Error {
    Invalid,
    /// Newer than this code. It has to be analyzed again after an update.
    UnsupportedVersion,
}

pub struct Header {
    pub previous: Option<String>,
    pub kind: Option<String>,
    pub game: Option<String>,
    pub started: Option<String>,
    pub difficulty: Option<i64>,
    pub character: Option<i64>,
    pub shot: Option<i64>,
    pub power: Option<Power>,
    /// The tools of which the recorder tells how they change the game, and those that were there at the start.
    pub detects: Vec<String>,
    pub tools: Vec<String>,
}

/// How the game stores the power.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Power {
    /// The value that is shown as 1.00.
    pub unit: i64,
    pub max: i64,
}

/// An instruction of a script. The file is an index into the loaded ones, the offset is from its start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Location {
    pub file: usize,
    pub offset: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boss {
    None,
    /// There is one, but its position could not be read.
    Unreadable,
    At(Location),
}

/// Only what the analysis uses. The columns of the other rows are checked but not returned.
pub enum Row<'a> {
    Frame {
        tick: i64,
        stage: i64,
        frame: i64,
    },
    Gap,
    Rewind,
    Ecl {
        file: usize,
        layout: Option<&'a str>,
    },
    Main(Option<Location>),
    Boss {
        slot: usize,
        boss: Boss,
    },
    /// `None` if the recorder could not read the value. The same applies to the next ones.
    Lives(Option<i64>),
    LifePieces(Option<i64>),
    /// Whether the last attack of the enemy ended because its time was up.
    BossTimeout(Option<bool>),
    /// The remaining frames of the attack.
    Timer(Option<i64>),
    Spell(Option<Spell>),
    /// The state of the player, and whether there is a bomb.
    Player(Option<i64>),
    Bombing(Option<i64>),
    Sample {
        power: Option<i64>,
    },
    Miss(Miss),
    Bomb(Bomb),
    Thprac(Thprac),
    Credit,
    CreditEnd,
    End(&'a str),
    Other,
}

/// What thprac does to the game.
pub struct Thprac {
    /// `None` if it is not known, or if thprac is not there.
    pub version: Option<[u32; 4]>,
    /// In the order of `cheats::NAMES`. `None` if it is not known.
    pub cheats: [Option<bool>; cheats::NAMES.len()],
}

pub struct Miss {
    /// Before the miss, because the game takes it away some frames later.
    pub power: Option<i64>,
    /// After the miss. -1 if the game is over.
    pub lives: Option<i64>,
}

/// How the game shows a spell card. It keeps the number and the flags after the end.
#[derive(Clone, Copy)]
pub struct Spell {
    pub number: i64,
    pub active: bool,
    /// The bonus can still be captured, or was, if the spell card has ended.
    pub capture: bool,
    /// The player only has to survive until the time is up.
    pub endurance: bool,
}

pub struct Bomb {
    /// Before and after the bomb.
    pub power: Option<[i64; 2]>,
    /// The state of the player before the bomb.
    pub player_before: Option<i64>,
}

/// Which columns a `sample` row has.
#[derive(Clone, Copy, Default)]
struct Sample {
    columns: usize,
    power: Option<usize>,
}

pub struct Rows<'a> {
    rest: &'a [u8],
    sample: Sample,
    ended: bool,
    pub skipped: u32,
}

pub fn read(data: &[u8]) -> Result<(Header, Rows<'_>), Error> {
    // After a power loss, the end of the file can be filled with NUL.
    let data = data
        .iter()
        .position(|&b| b == 0)
        .map_or(data, |n| &data[..n]);
    // What follows the last line feed is unfinished.
    let end = data
        .iter()
        .rposition(|&b| b == b'\n')
        .ok_or(Error::Invalid)?;
    let mut rows = Rows {
        rest: &data[..=end],
        sample: Sample::default(),
        ended: false,
        skipped: 0,
    };
    let first = rows
        .next_line()
        .and_then(|l| str::from_utf8(l).ok())
        .ok_or(Error::Invalid)?;
    let mut columns = first.split('\t');
    let (Some("throse-log"), Some(version), Some(json)) =
        (columns.next(), columns.next(), columns.next())
    else {
        return Err(Error::Invalid);
    };
    match version.parse::<i64>() {
        Ok(v) if v > NEWEST_VERSION => return Err(Error::UnsupportedVersion),
        Ok(v) if v >= 1 => {}
        _ => return Err(Error::Invalid),
    }
    let Ok(Value::Object(header)) = serde_json::from_str(json) else {
        return Err(Error::Invalid);
    };
    if !REQUIRED.iter().all(|k| header.contains_key(*k)) {
        return Err(Error::Invalid);
    }
    let sample = header["sample"].as_array().ok_or(Error::Invalid)?;
    rows.sample = Sample {
        columns: sample.len(),
        power: sample.iter().position(|c| c == "power"),
    };
    let text = |key: &str| header.get(key).and_then(Value::as_str).map(str::to_owned);
    let number = |key: &str| header[key].as_i64();
    let power = header.get("power").and_then(|p| {
        Some(Power {
            unit: p["unit"].as_i64()?,
            max: p["max"].as_i64()?,
        })
    });
    let list = |key: &str| {
        let all = header.get(key).and_then(Value::as_array);
        all.into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect()
    };
    let header = Header {
        detects: list("detects"),
        tools: list("tools"),
        previous: text("previous"),
        kind: text("kind"),
        game: text("game"),
        started: text("started"),
        difficulty: number("difficulty"),
        character: number("character"),
        shot: number("shot"),
        power,
    };
    Ok((header, rows))
}

impl<'a> Rows<'a> {
    fn next_line(&mut self) -> Option<&'a [u8]> {
        let n = self.rest.iter().position(|&b| b == b'\n')?;
        let line = &self.rest[..n];
        self.rest = &self.rest[n + 1..];
        Some(line)
    }
}

impl<'a> Iterator for Rows<'a> {
    type Item = Row<'a>;

    fn next(&mut self) -> Option<Row<'a>> {
        loop {
            let line = self.next_line()?;
            // Nothing may follow the "end" row.
            let row = if self.ended {
                None
            } else {
                str::from_utf8(line)
                    .ok()
                    .and_then(|l| parse(l, self.sample))
            };
            match row {
                Some(row) => {
                    self.ended = matches!(row, Row::End(_));
                    return Some(row);
                }
                None => self.skipped += 1,
            }
        }
    }
}

fn integer(text: Option<&str>) -> Option<i64> {
    text?.parse().ok()
}

/// "-" is a value that the recorder could not read.
fn is_number(text: &str) -> bool {
    text == "-" || text.parse::<f64>().is_ok()
}

fn reason(text: Option<&str>) -> Option<&str> {
    text.filter(|t| REASONS.contains(t))
}

/// Two columns: the number of the file and the offset. `None` if the row is unreadable, `Some(None)` if it says "-".
fn location(file: Option<&str>, offset: Option<&str>) -> Option<Option<Location>> {
    match (file?, offset?) {
        ("-", o) | (o, "-") if is_number(o) => Some(None),
        (file, offset) => Some(Some(Location {
            file: file.parse().ok()?,
            offset: offset.parse().ok()?,
        })),
    }
}

/// The values of a `key=value` column. The one before and the one now are the same if it did not change.
fn values(columns: &[&str], key: &str) -> Option<(Option<i64>, Option<i64>)> {
    let value = columns
        .iter()
        .find_map(|c| c.strip_prefix(key)?.strip_prefix('='))?;
    let (before, now) = value.split_once('>').unwrap_or((value, value));
    Some((before.parse().ok(), now.parse().ok()))
}

fn miss(columns: &[&str]) -> Miss {
    let power = values(columns, "power").and_then(|(before, now)| {
        // An item may be collected in the same frame, but a decrease could only be the loss itself.
        Some(before?.max(now?))
    });
    Miss {
        power,
        lives: values(columns, "lives").and_then(|(_, now)| now),
    }
}

fn thprac(columns: &[&str]) -> Thprac {
    let version = columns.iter().find_map(|c| c.strip_prefix("version="));
    let version = version.and_then(|v| {
        let parts: Option<Vec<u32>> = v.split('.').map(|n| n.parse().ok()).collect();
        parts?.try_into().ok()
    });
    Thprac {
        version,
        cheats: cheats::NAMES.map(|name| match values(columns, name)?.1? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }),
    }
}

/// `None` if the row is unreadable.
fn parse(line: &str, sample: Sample) -> Option<Row<'_>> {
    let mut columns = line.split('\t');
    let kind = columns.next()?;
    // `Some(None)` if the recorder could not read the value.
    let value = |text: Option<&str>| match text?.parse::<i64>() {
        Ok(v) => Some(Some(v)),
        Err(_) => text.filter(|t| is_number(t)).map(|_| None),
    };
    match kind {
        "sample" => {
            let mut power = None;
            for i in 0..sample.columns {
                let now = value(columns.next())?;
                if Some(i) == sample.power {
                    power = now;
                }
            }
            Some(Row::Sample { power })
        }
        "lives" => value(columns.next()).map(Row::Lives),
        "life_pieces" => value(columns.next()).map(Row::LifePieces),
        "player" => value(columns.next()).map(Row::Player),
        "bombing" => value(columns.next()).map(Row::Bombing),
        "clock" | "bombs" | "bomb_pieces" | "continues" | "keys" | "msg" | "flags" | "mode" => {
            value(columns.next()).map(|_| Row::Other)
        }
        "spell" => {
            let (number, flags) = (value(columns.next())?, value(columns.next())?);
            Some(Row::Spell(number.zip(flags).map(|(number, flags)| Spell {
                number,
                active: flags & 1 != 0,
                capture: flags & 2 != 0,
                endurance: flags & 8 != 0,
            })))
        }
        "menu" => (0..3)
            .all(|_| value(columns.next()).is_some())
            .then_some(Row::Other),
        "main" => {
            let at = location(columns.next(), columns.next())?;
            is_number(columns.next()?).then_some(Row::Main(at))
        }
        "f" => {
            let (tick, stage) = (integer(columns.next())?, integer(columns.next())?);
            let frame = integer(columns.next())?;
            Some(Row::Frame { tick, stage, frame })
        }
        "gap" => integer(columns.next()).map(|_| Row::Gap),
        "rewind" => integer(columns.next()).map(|_| Row::Rewind),
        "ecl" => {
            let file = columns.next()?.parse().ok()?;
            let layout = Some(columns.next()?).filter(|&l| l != "-");
            Some(Row::Ecl { file, layout })
        }
        "boss" => {
            let slot = columns.next()?.parse().ok()?;
            let boss = match (columns.next()?, columns.next()) {
                ("-", None) => Boss::None,
                (file, offset) => location(Some(file), offset)?.map_or(Boss::Unreadable, Boss::At),
            };
            Some(Row::Boss { slot, boss })
        }
        "boss_hp" | "boss_timeout" | "timer" => {
            integer(columns.next())?;
            let value = value(columns.next())?;
            Some(match kind {
                "boss_timeout" => Row::BossTimeout(value.map(|v| v != 0)),
                "timer" => Row::Timer(value),
                _ => Row::Other,
            })
        }
        "tool" => {
            let name = columns.next()?;
            let columns: Vec<_> = columns.collect();
            let valid = columns.iter().all(|c| c.contains('='));
            valid.then(|| match name {
                "thprac" => Row::Thprac(thprac(&columns)),
                _ => Row::Other,
            })
        }
        "miss" => {
            let columns: Vec<_> = columns.collect();
            let valid = columns.iter().all(|c| c.contains('='));
            valid.then(|| Row::Miss(miss(&columns)))
        }
        "bomb" => {
            let columns: Vec<_> = columns.collect();
            let valid = columns.iter().all(|c| c.contains('='));
            let power = || values(&columns, "power").and_then(|(a, b)| Some([a?, b?]));
            valid.then(|| {
                Row::Bomb(Bomb {
                    power: power(),
                    player_before: values(&columns, "player").and_then(|(before, _)| before),
                })
            })
        }
        "credit" => {
            integer(columns.next())?;
            integer(columns.next()).map(|_| Row::Credit)
        }
        "credit_end" => {
            integer(columns.next())?;
            reason(columns.next()).map(|_| Row::CreditEnd)
        }
        "choice" => columns.next().map(|_| Row::Other),
        "end" => reason(columns.next()).map(Row::End),
        _ => Some(Row::Other),
    }
}
