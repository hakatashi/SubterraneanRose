//! Counts the bombs that a miss made impossible to fire (design.md, section 6.1).

use crate::log::{Miss, Power};

const ITEMS: i64 = 7;
const MAX_LIVES: i64 = 9;

/// `None` if it is not known.
pub fn th11(power: Power, miss: &Miss) -> Option<u32> {
    // Any other value means that something is wrong with the log, or that the game was modified.
    if !matches!((power.unit, power.max), (20, 80) | (12, 96)) {
        return None;
    }
    let before = miss.power.filter(|p| (0..=power.max).contains(p))?;
    let lives = miss.lives.filter(|l| (-1..=MAX_LIVES).contains(l))?;
    let bombs = before / power.unit;
    let lost = if lives < 0 {
        bombs
    } else {
        // What the player could have fired in both cases, minus what is left to fire now.
        let recovered = |before| released(power, before, lives).min(power.max) / power.unit;
        bombs + recovered(before % power.unit) - recovered(before)
    };
    u32::try_from(lost).ok()
}

/// The power of the items that appear after a miss. A small one is worth 1, a large one is worth one bomb.
/// Read from the code of the game (design.md, appendix A.1).
fn released(power: Power, before: i64, lives: i64) -> i64 {
    if lives == 0 {
        // One item that fills the power, and small ones.
        return power.max + ITEMS - 1;
    }
    let large = (before / power.unit).clamp(if lives >= 3 { 2 } else { 3 }, ITEMS);
    large * power.unit + ITEMS - large
}

#[cfg(test)]
mod tests {
    use super::*;

    const NORMAL: Power = Power { unit: 20, max: 80 };
    const MARISA_A: Power = Power { unit: 12, max: 96 };

    fn lost(power: Power, before: i64, lives: i64) -> Option<u32> {
        th11(
            power,
            &Miss {
                power: Some(before),
                lives: Some(lives),
            },
        )
    }

    /// The table of appendix A.1, in hundredths.
    #[test]
    fn releases_what_the_design_says() {
        #[rustfmt::skip]
        let table: [(Power, i64, &[i64]); 6] = [
            // Up to 2.xx, then 3.xx, 4.xx and so on.
            (NORMAL, 3, &[225, 225, 225, 320, 415]),
            (NORMAL, 1, &[320, 320, 320, 320, 415]),
            (NORMAL, 0, &[430, 430, 430, 430, 430]),
            (MARISA_A, 3, &[242, 242, 242, 333, 425, 517, 608, 700, 700]),
            (MARISA_A, 1, &[333, 333, 333, 333, 425, 517, 608, 700, 700]),
            (MARISA_A, 0, &[850, 850, 850, 850, 850, 850, 850, 850, 850]),
        ];
        for (power, lives, row) in table {
            for before in 0..=power.max {
                let raw = released(power, before, lives);
                let hundredths = (raw * 200 + power.unit) / (power.unit * 2);
                let want = row[usize::try_from(before / power.unit).unwrap()];
                assert_eq!(hundredths, want, "{power:?} {before} {lives}");
            }
        }
    }

    /// The table of section 6.1.
    #[test]
    fn loses_what_the_design_says() {
        #[rustfmt::skip]
        let table: [(Power, &[i64], &[u32]); 6] = [
            (NORMAL, &[3, 4, 9], &[0, 1, 2, 2, 2]),
            (NORMAL, &[1, 2], &[0, 1, 2, 3, 3]),
            (NORMAL, &[-1, 0], &[0, 1, 2, 3, 4]),
            (MARISA_A, &[3, 4, 9], &[0, 1, 2, 2, 2, 2, 2, 2, 3]),
            (MARISA_A, &[1, 2], &[0, 1, 2, 3, 3, 3, 3, 3, 4]),
            (MARISA_A, &[-1, 0], &[0, 1, 2, 3, 4, 5, 6, 7, 8]),
        ];
        for (power, all_lives, row) in table {
            for &lives in all_lives {
                for before in 0..=power.max {
                    let want = row[usize::try_from(before / power.unit).unwrap()];
                    assert_eq!(
                        lost(power, before, lives),
                        Some(want),
                        "{power:?} {before} {lives}"
                    );
                }
            }
        }
    }

    #[test]
    fn does_not_guess() {
        assert_eq!(lost(NORMAL, 81, 1), None);
        assert_eq!(lost(NORMAL, -1, 1), None);
        assert_eq!(lost(NORMAL, 20, 10), None);
        assert_eq!(lost(NORMAL, 20, -2), None);
        assert_eq!(lost(Power { unit: 0, max: 0 }, 0, 1), None);
        let miss = |power, lives| th11(NORMAL, &Miss { power, lives });
        assert_eq!(miss(None, Some(1)), None);
        assert_eq!(miss(Some(20), None), None);
    }
}
