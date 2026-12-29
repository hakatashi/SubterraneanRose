//! rust-i18n embeds the messages at compile time but does not tell Cargo about the files.

fn main() {
    println!("cargo::rerun-if-changed=messages");
}
