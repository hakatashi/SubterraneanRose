//! Reads the rows of an event log. Unknown rows and extra columns are ignored, unreadable rows are counted.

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
}

/// Only what the analysis uses. The columns of the other rows are checked but not returned.
pub enum Row<'a> {
    Frame { tick: i64, stage: i64 },
    Miss,
    Bomb,
    Credit,
    End(&'a str),
    Other,
}

pub struct Rows<'a> {
    rest: &'a [u8],
    sample_columns: usize,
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
        sample_columns: 0,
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
    rows.sample_columns = header["sample"].as_array().ok_or(Error::Invalid)?.len();
    let previous = header
        .get("previous")
        .and_then(Value::as_str)
        .map(str::to_owned);
    Ok((Header { previous }, rows))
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
                    .and_then(|l| parse(l, self.sample_columns))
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

/// `None` if the row is unreadable.
fn parse(line: &str, sample_columns: usize) -> Option<Row<'_>> {
    let mut columns = line.split('\t');
    let kind = columns.next()?;
    let mut numbers = |n: usize| {
        (0..n)
            .all(|_| columns.next().is_some_and(is_number))
            .then_some(Row::Other)
    };
    match kind {
        "sample" => numbers(sample_columns),
        "clock" | "player" | "bombing" | "lives" | "life_pieces" | "bombs" | "bomb_pieces"
        | "continues" | "keys" | "msg" | "flags" | "mode" => numbers(1),
        "spell" => numbers(2),
        "main" | "menu" => numbers(3),
        "f" => {
            let (tick, stage) = (integer(columns.next())?, integer(columns.next())?);
            integer(columns.next())?;
            Some(Row::Frame { tick, stage })
        }
        "gap" | "rewind" => integer(columns.next()).map(|_| Row::Other),
        "ecl" => {
            integer(columns.next())?;
            columns.next().map(|_| Row::Other)
        }
        "boss" => {
            integer(columns.next())?;
            let number = columns.next()?;
            // "boss <slot> -" means that the slot is empty.
            (number == "-" || (is_number(number) && is_number(columns.next()?)))
                .then_some(Row::Other)
        }
        "boss_hp" | "boss_timeout" | "timer" => {
            integer(columns.next())?;
            is_number(columns.next()?).then_some(Row::Other)
        }
        "tool" => {
            columns.next()?;
            columns.all(|c| c.contains('=')).then_some(Row::Other)
        }
        "miss" => columns.all(|c| c.contains('=')).then_some(Row::Miss),
        "bomb" => columns.all(|c| c.contains('=')).then_some(Row::Bomb),
        "credit" => {
            integer(columns.next())?;
            integer(columns.next()).map(|_| Row::Credit)
        }
        "credit_end" => {
            integer(columns.next())?;
            reason(columns.next()).map(|_| Row::Other)
        }
        "choice" => columns.next().map(|_| Row::Other),
        "end" => reason(columns.next()).map(Row::End),
        _ => Some(Row::Other),
    }
}
