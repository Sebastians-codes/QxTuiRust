//! Writes the table of grapheme classes `grapheme` looks up, from what the oracle's text
//! elements do: `make oracle && cargo run -p parity --example breaks`.

use std::fmt::Write;

use parity::{Oracle, Script};

fn main() {
    let mut script = Script::new("text");
    script.push("breaks");
    let reply = Oracle::start().ask(&script);
    let ranges = String::from_utf8(reply[0].clone()).expect("text");
    let mut out = String::from(
        "// Generated from the oracle by crates/parity/examples/breaks.rs; don't edit.\n\n\
         use super::grapheme::Class;\n\n\
         /// The code points that matter to a grapheme boundary, as sorted ranges.\n\
         #[rustfmt::skip]\n\
         pub(super) const BREAKS: &[(u32, u32, Class)] = &[\n",
    );
    for range in ranges.lines() {
        let mut part = range.split_whitespace();
        let mut next = || part.next().expect("from, to and class");
        let (from, to, class) = (next(), next(), next());
        _ = writeln!(out, "    (0x{from}, 0x{to}, Class::{class}),");
    }
    out.push_str("];\n");
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../qxtui/src/render/breaks.rs");
    std::fs::write(path, out).expect("the table is written");
}
