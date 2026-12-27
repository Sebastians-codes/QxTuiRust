//! Writes the table of combining marks `width` looks up, from the oracle's Unicode data:
//! `make oracle && cargo run -p parity --example marks`.

use std::fmt::Write;

use parity::{Oracle, Script};

fn main() {
    let mut script = Script::new("width");
    script.push("marks");
    let reply = Oracle::start().ask(&script);
    let ranges = String::from_utf8(reply[0].clone()).expect("text");
    let mut out = String::from(
        "// Generated from the oracle by crates/parity/examples/marks.rs; don't edit.\n\n\
         /// Nonspacing and enclosing marks (Mn, Me) from U+0483 on, as sorted ranges.\n\
         #[rustfmt::skip]\n\
         pub(super) const MARKS: &[(u32, u32)] = &[\n",
    );
    for range in ranges.lines() {
        let (from, to) = range.split_once(' ').expect("two numbers");
        _ = writeln!(out, "    (0x{from}, 0x{to}),");
    }
    out.push_str("];\n");
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../qxtui/src/render/marks.rs");
    std::fs::write(path, out).expect("the table is written");
}
