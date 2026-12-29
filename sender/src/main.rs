//! Sends finished runs to the server. Nothing is implemented yet.

use rust_i18n::t;

// `scripts/check_messages.py` checks that all languages have the same keys.
rust_i18n::i18n!("messages", fallback = "en");

fn main() {
    // The language is not detected yet.
    rust_i18n::set_locale("en");
    println!("throse-sender {}", env!("CARGO_PKG_VERSION"));
    println!("{}", t!("status.not_implemented"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_locale_has_its_own_text() {
        let text = |locale: &str| t!("status.not_implemented", locale = locale).into_owned();
        assert!(text("ja").contains("送信プログラム"));
        assert!(text("en").contains("sender"));
        assert!(text("zh-Hans").contains("发送程序"));
    }
}
