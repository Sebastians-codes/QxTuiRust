//! Key parsing: typing, a big paste, a flood of mouse motion and kitty key reports:
//! parity/oracle/BenchInput.cs.

use std::fmt::Write as _;

use qxtui::terminal::MouseEvent;
use qxtui::terminal::keys::{KeyEvent, KeyParser};

use super::{Build, kept, named, put};
use crate::Rng;

struct Input {
    parser: KeyParser,
    bytes: Vec<u8>,
    keys: Vec<KeyEvent>,
    mice: Vec<MouseEvent>,
    paste: Option<String>,
}

fn input(bytes: String) -> Input {
    Input {
        parser: KeyParser::new(),
        bytes: bytes.into_bytes(),
        keys: Vec::with_capacity(8192),
        mice: Vec::with_capacity(8192),
        paste: None,
    }
}

/// One read's worth of input, then everything it made.
fn read(i: &mut Input, _: i32) {
    i.parser.feed(&i.bytes, 0);
    i.parser.flush(0);
    i.keys.clear();
    i.mice.clear();
    while let Some(key) = i.parser.read_key() {
        i.keys.push(key);
    }
    while let Some(mouse) = i.parser.read_mouse() {
        i.mice.push(mouse);
    }
    i.paste = i.parser.read_paste();
}

fn show(i: &mut Input, out: &mut Vec<u8>) {
    put(out, i.keys.len() as i32);
    for k in &i.keys {
        let flags = i32::from(k.shift) | i32::from(k.ctrl) << 1 | i32::from(k.alt) << 2;
        for v in [k.key as i32, k.ch as i32, flags, k.kind as i32, k.base as i32] {
            put(out, v);
        }
    }
    put(out, i.mice.len() as i32);
    for m in &i.mice {
        let flags = i32::from(m.shift) | i32::from(m.ctrl) << 1 | i32::from(m.alt) << 2;
        for v in [m.x, m.y, m.button, m.kind as i32, m.px, m.py, flags] {
            put(out, v);
        }
    }
    if let Some(paste) = &i.paste {
        out.extend_from_slice(paste.as_bytes());
    }
}

const TYPED: [&str; 18] = [
    "a",
    "b",
    " ",
    "e",
    "th",
    "å",
    "ö",
    "中",
    "\r",
    "\t",
    "\x7f",
    "\x1b[A",
    "\x1b[B",
    "\x1b[1;5C",
    "\x1b[3~",
    "\x03",
    "\x1bf",
    "\x1b[Z",
];

fn picked(count: usize, from: &[&str], seed: u64) -> String {
    let mut rng = Rng::new(seed);
    (0..count).map(|_| *rng.pick(from)).collect()
}

fn paste() -> String {
    let words = ["fn", " ", "main", "()", " {", "\n    ", "let x = 1;", "räksmörgås", "终端", "\t"];
    let mut text = String::from("\x1b[200~");
    let mut rng = Rng::new(17);
    while text.len() < 65536 {
        text.push_str(rng.pick(&words));
    }
    text + "\x1b[201~"
}

fn mouse() -> String {
    let mut rng = Rng::new(19);
    let mut bytes = String::new();
    for _ in 0..500 {
        let button = *rng.pick(&[35, 35, 35, 32, 0, 64]);
        let (x, y) = (1 + rng.below(200), 1 + rng.below(60));
        _ = write!(bytes, "\x1b[<{button};{x};{y}M");
    }
    bytes
}

fn kitty() -> String {
    let mut rng = Rng::new(23);
    let mut bytes = String::new();
    for _ in 0..300 {
        let code = *rng.pick(&[97, 98, 99, 13, 9, 127, 229, 57441, 57442]);
        let (mods, event) = (1 + rng.below(8), 1 + rng.below(3));
        _ = write!(bytes, "\x1b[{code};{mods}:{event}u");
    }
    bytes
}

pub(super) fn scenes() -> Vec<(String, Build)> {
    named(&[
        ("keys-typing", || kept(input(picked(200, &TYPED, 13)), read, show)),
        ("keys-paste", || kept(input(paste()), read, show)),
        ("keys-mouse", || kept(input(mouse()), read, show)),
        ("keys-kitty", || kept(input(kitty()), read, show)),
    ])
}
