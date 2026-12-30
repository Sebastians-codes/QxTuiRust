use parity::{Line, Oracle, Reply, Rng, Script, assert_same};
use qxtui::terminal::keys::{Key, KeyEvent};
use qxtui::widgets::line_edit::{Edit, LineEdit};

/// The keys in the order both sides number them.
const KEYS: [Key; 19] = [
    Key::None,
    Key::Up,
    Key::Down,
    Key::Left,
    Key::Right,
    Key::Home,
    Key::End,
    Key::Delete,
    Key::PageUp,
    Key::PageDown,
    Key::Backspace,
    Key::Tab,
    Key::Enter,
    Key::Space,
    Key::Escape,
    Key::Char,
    Key::BackTab,
    Key::Shift,
    Key::Ctrl,
];

/// The byte offset of a position the C# counts in UTF-16 units.
fn byte_of(text: &str, unit: i32) -> usize {
    let mut units = 0;
    for (at, c) in text.char_indices() {
        units += c.len_utf16() as i32;
        if units > unit {
            return at;
        }
    }
    text.len()
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

#[derive(Default)]
struct Port {
    field: LineEdit,
    clip: String,
    width: i32,
    height: i32,
    changed: u32,
}

impl Port {
    fn inner(&self) -> i32 {
        (self.width - 2).max(1)
    }

    /// What the field's widget does with what a key or a call came to.
    fn take(&mut self, edit: Edit, said: &mut String) {
        match edit {
            Edit::Changed => self.changed += 1,
            Edit::Cut(text) => {
                self.changed += 1;
                said.push_str(&format!(" copied {text}"));
            }
            Edit::Paste => {
                let clip = std::mem::take(&mut self.clip);
                if !clip.is_empty() && self.field.insert(&clip) == Edit::Changed {
                    self.changed += 1;
                }
                self.clip = clip;
            }
            Edit::Submit => said.insert_str(0, "submit "),
            Edit::Ignored | Edit::Used | Edit::Moved => {}
        }
    }

    fn step(&mut self, l: &mut Line) -> Reply {
        let mut said = String::new();
        let mut copied = String::new();
        match l.verb() {
            "new" => {
                let (multiline, newline, masked) = (l.bool(), l.bool(), l.bool());
                (self.width, self.height) = (l.int(), l.int());
                self.field = LineEdit::new(l.text());
                self.field.multiline = multiline;
                self.field.newline_on_shift_enter = newline;
                self.field.mask = masked.then_some('•');
                self.changed = 0;
                self.clip.clear();
                self.paint();
            }
            "key" => {
                let key = KEYS[l.int() as usize];
                let ch = char::from_u32(l.int() as u32).expect("a character");
                let (shift, ctrl, alt) = (l.bool(), l.bool(), l.bool());
                let event = KeyEvent { ch, shift, ctrl, alt, ..KeyEvent::of(key) };
                let edit = self.field.key(&event, self.inner());
                said.push_str(if edit == Edit::Ignored { "passed " } else { "used " });
                self.take(edit, &mut copied);
            }
            "clip" => l.text().clone_into(&mut self.clip),
            "insert" => {
                let edit = self.field.insert(l.text());
                self.take(edit, &mut copied);
            }
            "set" => self.field.set_text(l.text()),
            "select" => {
                let (start, length) = (l.int(), l.int());
                let from = byte_of(self.field.text(), start);
                let to = byte_of(self.field.text(), start + length.max(0));
                self.field.select(from, to - from);
            }
            "unselect" => self.field.clear_selection(),
            "all" => said.push_str(if self.field.select_all() { "used " } else { "passed " }),
            "undo" => {
                let edit = self.field.undo();
                self.take(edit, &mut copied);
            }
            "redo" => {
                let edit = self.field.redo();
                self.take(edit, &mut copied);
            }
            "press" => {
                let (x, y, shift) = (l.int(), l.int(), l.bool());
                let at = self.field.index_at(x - 1, y, self.inner());
                self.field.move_to(at, shift);
            }
            "drag" => {
                let (x, y) = (l.int(), l.int());
                let at = self.field.index_at(x - 1, y, self.inner());
                self.field.move_to(at, true);
            }
            "double" => {
                let (x, y) = (l.int(), l.int());
                let at = self.field.index_at(x - 1, y, self.inner());
                self.field.select_word(at);
            }
            "paint" => {
                self.width = l.int();
                let (view, top, rows) = self.paint();
                said.push_str(&format!("view {view} top {top} rows {rows} "));
            }
            verb => panic!("no verb {verb}"),
        }
        // a key that submits says so before whether it was used
        if let Some(rest) = copied.strip_prefix("submit ") {
            said.insert_str(0, "submit ");
            copied = rest.to_owned();
        }
        let text = self.field.text();
        let selection = self.field.selection().unwrap_or(self.field.cursor()..self.field.cursor());
        said.push_str(&format!(
            "cursor {} sel {} {} changed {}{copied}",
            units(&text[..self.field.cursor()]),
            units(&text[..selection.start]),
            units(&text[selection]),
            self.changed,
        ));
        vec![said.into_bytes(), text.as_bytes().to_vec()]
    }

    /// What the field's painting settles: how far it has scrolled, and how many rows there are.
    fn paint(&mut self) -> (i32, usize, usize) {
        let inner = self.inner();
        let rows = self.field.rows(inner).len();
        if self.field.multiline {
            let (_, top, _) = self.field.scroll_rows(inner, self.height);
            (self.field.scroll(), top, rows)
        } else {
            self.field.scroll_to_cursor(inner);
            (self.field.scroll(), 0, rows)
        }
    }
}

fn port(script: &Script) -> Reply {
    let mut port = Port::default();
    script.lines().iter().flat_map(|l| port.step(&mut Line::new(l))).collect()
}

/// Pieces that make characters of several code points, wide ones, and word boundaries.
const PIECES: [&str; 24] = [
    "a",
    "b",
    "word",
    "Z",
    "7",
    "_",
    " ",
    " ",
    " ",
    ".",
    "-",
    "é",
    "e\u{301}",
    "日本",
    "👍",
    "🇸🇪",
    "👨\u{200D}👩",
    "\u{301}",
    "\u{3000}",
    "Ω",
    "\n",
    "\t",
    // characters four columns wide
    "👍🏽",
    "\u{1100}\u{1161}\u{11a8}",
];

fn text(rng: &mut Rng, pieces: i32) -> String {
    let mut out = String::new();
    for _ in 0..rng.below(pieces) {
        out.push_str(rng.pick(&PIECES));
    }
    if rng.one_in(8) {
        out.push_str(rng.pick(&["\r\n", "\r", "\u{1}", "  ", "\u{a0}"]));
    }
    out
}

/// Widths of the whole field, a column on either side of the text's own.
const WIDTHS: [i32; 9] = [1, 2, 3, 4, 6, 8, 12, 20, 40];

/// One step, in a field `width` columns wide: painting may give it another width.
fn step(rng: &mut Rng, width: &mut i32) -> String {
    let flag = |rng: &mut Rng, n: i32| i32::from(rng.one_in(n));
    match rng.below(24) {
        0..=5 => {
            // typed characters, several to a run
            let typed = text(rng, 2);
            let c = typed.chars().next().unwrap_or('x');
            let c = if c < ' ' { 'q' } else { c };
            format!("key 15 {} {} 0 {}", u32::from(c), flag(rng, 4), flag(rng, 10))
        }
        6..=10 => {
            let key = rng.pick(&[1, 2, 3, 3, 4, 4, 5, 6, 7, 7, 10, 10, 10, 12, 13, 0, 8, 11, 14]);
            format!("key {key} 0 {} {} {}", flag(rng, 3), flag(rng, 3), flag(rng, 8))
        }
        11 => {
            // control characters, and letters with Ctrl
            let c = rng.pick(&[
                1u32, 3, 0x16, 0x18, 0x1a, 0x19, 0x17, 9, 0x7f, 0x76, 0x78, 0x7a, 0x79, 0x56, 0x58,
                0x5a, 0x59, 0x61,
            ]);
            let ctrl = i32::from(*c >= 0x41 && *c < 0x7f);
            format!("key 15 {c} {} {ctrl} 0", flag(rng, 6))
        }
        12 => format!("clip {}", Script::quote(&text(rng, 6))),
        13 => format!("insert {}", Script::quote(&text(rng, 6))),
        14 if rng.one_in(4) => format!("set {}", Script::quote(&text(rng, 20))),
        14 => (*rng.pick(&["undo", "redo", "undo"])).to_owned(),
        15 => format!("select {} {}", rng.below(30), rng.range(-2, 30)),
        16 => (*rng.pick(&["all", "unselect"])).to_owned(),
        17 => format!("press {} {} {}", rng.range(-2, *width + 3), rng.range(-2, 6), flag(rng, 3)),
        18 => format!("drag {} {}", rng.range(-2, *width + 3), rng.range(-2, 6)),
        19 => format!("double {} {}", rng.range(-2, *width + 3), rng.range(-2, 6)),
        _ => {
            if rng.one_in(6) {
                *width = *rng.pick(&WIDTHS);
            }
            format!("paint {width}")
        }
    }
}

#[test]
fn a_field_edits_as_the_csharp_text_field_does() {
    let mut rng = Rng::new(1);
    let mut script = Script::new("lineedit");
    for _ in 0..3000 {
        let mut width = *rng.pick(&WIDTHS);
        let multiline = rng.one_in(2);
        script.push(format!(
            "new {} {} {} {width} {} {}",
            i32::from(multiline),
            i32::from(rng.one_in(2)),
            i32::from(rng.one_in(8)),
            rng.range(1, 5),
            Script::quote(&text(&mut rng, 16)),
        ));
        for _ in 0..rng.range(5, 60) {
            script.push(step(&mut rng, &mut width));
        }
    }
    // more steps than undo keeps
    script.push("new 0 0 0 20 1 \"\"");
    for i in 0..230 {
        script.push(format!("key 15 {} 0 0 0", u32::from('a') + i % 26));
        script.push("key 3 0 0 0 0");
    }
    for _ in 0..215 {
        script.push("undo");
    }
    assert_same(&mut Oracle::start(), &script, port);
}
