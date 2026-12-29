//! Sends finished runs to the server. Nothing is implemented yet.

mod messages;

use messages::{Locale, text};

fn main() {
    println!("throse-sender {}", env!("CARGO_PKG_VERSION"));
    println!("{}", text(Locale::En, "status.not_implemented"));
}
