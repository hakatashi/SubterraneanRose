//! Text shown to users. `scripts/check_messages.py` checks that all languages have the same keys.

use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[allow(dead_code)] // The language is not detected yet.
pub enum Locale {
    Ja,
    En,
    ZhHans,
}

type Table = HashMap<String, String>;

fn table(locale: Locale) -> &'static Table {
    static TABLES: OnceLock<[Table; 3]> = OnceLock::new();
    let tables = TABLES.get_or_init(|| {
        [
            include_str!("../messages/ja.json"),
            include_str!("../messages/en.json"),
            include_str!("../messages/zh-Hans.json"),
        ]
        .map(|s| serde_json::from_str(s).expect("embedded messages must be valid JSON"))
    });
    match locale {
        Locale::Ja => &tables[0],
        Locale::En => &tables[1],
        Locale::ZhHans => &tables[2],
    }
}

/// Returns the key itself if it is missing, so that a mistake is visible but not fatal.
pub fn text(locale: Locale, key: &'static str) -> &'static str {
    table(locale).get(key).map_or(key, String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_locale_has_text() {
        for locale in [Locale::Ja, Locale::En, Locale::ZhHans] {
            assert_ne!(
                text(locale, "status.not_implemented"),
                "status.not_implemented"
            );
        }
    }

    #[test]
    fn missing_key_is_returned_as_is() {
        assert_eq!(text(Locale::Ja, "no.such.key"), "no.such.key");
    }
}
