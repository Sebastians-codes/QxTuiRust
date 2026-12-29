use parity::{Line, Oracle, Reply, Rng, Script, agreeing, assert_same, dump};
use qxtui::render::bar::Bar;
use qxtui::render::frame::{self, BoxStyle};
use qxtui::render::half_block::HalfBlockSurface;
use qxtui::render::key_hints::{self, HintColors, KeyHintStyle};
use qxtui::render::sparkline::Sparkline;
use qxtui::render::status_line::{Shown, StatusItem, StatusLine};
use qxtui::render::{Cell, CellBuffer, RingHistory, TextStyle, width};
use qxtui::{Color, Rect};

const STYLES: [BoxStyle; 4] =
    [BoxStyle::SINGLE, BoxStyle::DOUBLE, BoxStyle::ROUNDED, BoxStyle::HEAVY];

fn rect(l: &mut Line) -> Rect {
    Rect::new(l.int(), l.int(), l.int(), l.int())
}

fn color(l: &mut Line) -> Color {
    Color::from_raw(l.int())
}

fn float(l: &mut Line) -> f32 {
    l.text().parse().expect("a number")
}

fn ch(l: &mut Line) -> char {
    l.text().chars().next().expect("a character")
}

// the sign and payload of a NaN are the processor's business
fn bits(v: f32) -> String {
    if v.is_nan() { "nan".to_owned() } else { (v.to_bits() as i32).to_string() }
}

fn status(b: &mut CellBuffer, l: &mut Line) -> String {
    let clip = rect(l);
    let (x, y, columns) = (l.int(), l.int(), l.int());
    let (fg, bg, gap) = (color(l), color(l), l.int());
    let [left, right] = [(), ()].map(|()| {
        (0..l.int())
            .map(|_| StatusItem {
                text: l.text().to_owned(),
                fg: color(l),
                bg: color(l),
                bold: l.bool(),
                priority: l.int(),
                shrink: l.bool(),
                min_width: l.int(),
            })
            .collect::<Vec<_>>()
    });
    let line = StatusLine { left: &left, right: &right, fg, bg, gap };
    let texts = |side: &[Shown<'_>]| side.iter().map(|(_, t)| format!("{t}|")).collect::<String>();
    let (l, r) = line.fit(columns);
    let free = line.paint(b, clip, x, y, columns);
    format!("{free}\n{}\n{}", texts(&l), texts(&r))
}

/// What a script's lines act on.
struct State {
    b: CellBuffer,
    history: RingHistory,
    surface: HalfBlockSurface,
}

impl State {
    fn new() -> Self {
        Self {
            b: CellBuffer::new(1, 1),
            history: RingHistory::new(1),
            surface: HalfBlockSurface::new(0, 0, 0, 0, Cell::EMPTY),
        }
    }

    /// Runs one line; answers what the call answered.
    fn apply(&mut self, line: &str) -> String {
        let Self { b, history, surface } = self;
        let mut l = Line::new(line);
        let mut answer = String::new();
        match l.verb() {
            "new" => *b = CellBuffer::new(l.int(), l.int()),
            "set_clip" => _ = b.set_clip(rect(&mut l)),
            "reset_clip" => b.reset_clip(),
            "clear_dirty" => b.clear_dirty(),
            "text" => {
                let (x, y, text) = (l.int(), l.int(), l.text().to_owned());
                let style = TextStyle { fg: color(&mut l), bg: color(&mut l), bold: false };
                b.write_text(x, y, &text, style);
            }
            "box" => {
                let area = rect(&mut l);
                let style = &STYLES[l.int() as usize];
                let fg = color(&mut l);
                let title = l.bool().then(|| l.text().to_owned());
                let look = TextStyle { fg: color(&mut l), bg: Color::DEFAULT, bold: l.bool() };
                frame::draw(b, area, style, fg, title.as_deref().map(|t| (t, look)));
            }
            "steps" => {
                let steps = key_hints::steps(l.text());
                answer = steps.iter().map(|k| k.join("\t")).collect::<Vec<_>>().join("\n");
            }
            "name" => answer = key_hints::name(l.text()),
            "hint_text" => answer = key_hints::text(l.text()),
            "hint" => {
                let clip = rect(&mut l);
                let (x, y, hint) = (l.int(), l.int(), l.text().to_owned());
                let style = if l.int() == 0 { KeyHintStyle::Text } else { KeyHintStyle::Caps };
                let colors =
                    HintColors { fg: color(&mut l), bg: color(&mut l), cap_bg: color(&mut l) };
                let columns = key_hints::columns(&hint, style);
                let drawn = key_hints::draw(b, clip, x, y, &hint, style, colors);
                answer = format!("{columns} {drawn}");
            }
            "cap_color" => {
                let (text, surface) = (color(&mut l), color(&mut l));
                answer = key_hints::cap_color(text, surface, l.bool()).raw().to_string();
            }
            "status" => answer = status(b, &mut l),
            "surface" => {
                let (x, y, w, h) = (l.int(), l.int(), l.int(), l.int());
                let background = Cell::new(' ', color(&mut l), color(&mut l));
                *surface = HalfBlockSurface::new(x, y, w, h, background);
                answer = format!("{} {}", surface.cell_width(), surface.cell_height());
            }
            "pixel" => {
                let (x, y) = (l.int(), l.int());
                surface.set_pixel(x, y, color(&mut l));
            }
            "unlight" => surface.clear(),
            "draw" => surface.draw(b),
            "ring" => *history = RingHistory::new(l.int() as usize),
            "push" => history.push(float(&mut l)),
            "forget" => history.clear(),
            "sample" => {
                let (at, floor) = (float(&mut l), float(&mut l));
                answer = format!(
                    "{} {} {} {}",
                    history.len(),
                    history.pushed(),
                    bits(history.at_interp(at)),
                    bits(history.max(floor))
                );
                for i in 0..history.len() {
                    answer.push(' ');
                    answer += &bits(history.get(i).expect("a sample"));
                }
            }
            "spark" => {
                let clip = rect(&mut l);
                let (x, y, columns) = (l.int(), l.int(), l.int());
                let look = Sparkline {
                    fg: color(&mut l),
                    scale_max: float(&mut l),
                    auto_floor: float(&mut l),
                    phase: float(&mut l),
                };
                look.draw(b, clip, x, y, columns, history);
            }
            "bar" => {
                let clip = rect(&mut l);
                let (x, y, columns) = (l.int(), l.int(), l.int());
                let fraction = f64::from(float(&mut l));
                let fg = color(&mut l);
                let (fill, empty) = (ch(&mut l), ch(&mut l));
                let look = Bar { fg, fill, empty, empty_fg: color(&mut l) };
                look.draw(b, clip, x, y, columns, fraction);
            }
            verb => panic!("no verb {verb}"),
        }
        answer
    }

    /// Whether drawing this box would leave half a wide character, which the C# does and the
    /// port does not (parity/DIVERGENCES.md).
    fn cuts_a_wide_character(&mut self, area: Rect) -> bool {
        let Rect { x, y, w, h } = area;
        if w < 2 || h < 2 {
            return false;
        }
        let border = |b: &mut CellBuffer, cx: i32, cy: i32| {
            (cx >= x && cx < area.right() && cy >= y && cy < area.bottom())
                && (cx == x || cx == x + w - 1 || cy == y || cy == y + h - 1)
                && b.get_mut(cx, cy).is_some()
        };
        (0..self.b.height()).any(|cy| {
            (1..self.b.width()).any(|cx| {
                self.b.get(cx, cy).is_some_and(|c| c.is_pad())
                    && border(&mut self.b, cx - 1, cy) != border(&mut self.b, cx, cy)
            })
        })
    }
}

fn port(script: &Script) -> Reply {
    let mut state = State::new();
    let reply = |line: &String| format!("{}\n{}", state.apply(line), dump(&state.b)).into_bytes();
    script.lines().iter().map(reply).collect()
}

/// A painter that measures its text paints a tab as one blank, the C# to the tab stop
/// (parity/DIVERGENCES.md).
fn untabbed(text: String) -> String {
    text.replace('\t', " ")
}

const CHARS: &[char] = &[
    'a', 'b', 'K', ' ', ' ', '-', '…', 'é', '\u{301}', '\u{200D}', '\u{FE0F}', '\u{3000}', '你',
    '好', '😀', '👩', '🇸', '🇪', '𝓣',
];
const CONTROLS: &[char] = &['\t', '\t', '\n', '\u{1}', '\u{7F}'];

// the pieces of shortcuts: names in any case, plus signs anywhere, what upper-cases oddly
const KEYS: &[&str] = &[
    "+",
    "+",
    "+",
    " ",
    " ",
    "ctrl",
    "Ctrl",
    "CONTROL",
    "shift",
    "alt",
    "meta",
    "option",
    "super",
    "cmd",
    "win",
    "left",
    "right",
    "up",
    "down",
    "enter",
    "return",
    "tab",
    "backspace",
    "delete",
    "del",
    "esc",
    "escape",
    "space",
    "pageup",
    "pagedown",
    "home",
    "end",
    "insert",
    "f",
    "F",
    "1",
    "12",
    "-",
    "a",
    "k",
    "g",
    "G",
    "é",
    "ß",
    "İ",
    "ǅ",
    "ﬁ",
    "ω",
    "你",
    "😀",
    "𝓣",
    "\u{301}",
];

struct Gen {
    rng: Rng,
    w: i32,
    h: i32,
    /// The port run alongside, to see what a box would be drawn over.
    state: State,
    boxes: u32,
    left_out: u32,
}

impl Gen {
    fn color(&mut self) -> i32 {
        match self.rng.below(5) {
            0 => -1,
            1 => Color::rgb(self.rng.below(256) as u8, 7, 200).raw(),
            _ => self.rng.below(250),
        }
    }

    /// Mostly around a side of the buffer, sometimes far off it.
    fn at(&mut self, side: i32) -> i32 {
        match self.rng.below(30) {
            0 => -100_000,
            1 => 100_000,
            _ => self.rng.range(-6, side + 4),
        }
    }

    fn len(&mut self, side: i32) -> i32 {
        match self.rng.below(16) {
            0 => 0,
            1 => -self.rng.range(1, 5),
            2 => 1,
            3 => 2,
            4 => 2_000,
            _ => self.rng.range(1, side + 8),
        }
    }

    fn clip(&mut self) -> String {
        if self.rng.one_in(2) {
            return format!("0 0 {} {}", self.w, self.h);
        }
        let (x, y) = (self.at(self.w), self.at(self.h));
        format!("{x} {y} {} {}", self.len(self.w), self.len(self.h))
    }

    /// A text to write from column `x` on. Tabs and control characters only from column 0 on:
    /// the C# writes them elsewhere left of it (parity/DIVERGENCES.md).
    fn text(&mut self, x: i32, most: i32) -> String {
        let text: String = (0..self.rng.below(most))
            .map(|_| {
                if x >= 0 && self.rng.one_in(9) {
                    *self.rng.pick(CONTROLS)
                } else {
                    *self.rng.pick(CHARS)
                }
            })
            .collect();
        agreeing(&text)
    }

    fn hint(&mut self, x: i32) -> String {
        let mut hint: String = (0..self.rng.below(9)).map(|_| *self.rng.pick(KEYS)).collect();
        if x >= 0 && self.rng.one_in(8) {
            hint.push(*self.rng.pick(&['\t', '\u{0}']));
        }
        hint
    }

    fn number(&mut self) -> String {
        match self.rng.below(16) {
            0 => "NaN".to_owned(),
            1 => "Infinity".to_owned(),
            2 => "-Infinity".to_owned(),
            3 => "-0".to_owned(),
            4 => "0".to_owned(),
            5 => "1e-30".to_owned(),
            6 => "3e38".to_owned(),
            7..=9 => format!("{}", self.rng.range(-5, 6)),
            10..=12 => format!("{}.{}", self.rng.below(3), self.rng.below(1000)),
            _ => format!("{}", self.rng.below(120)),
        }
    }

    fn boxed(&mut self) -> Option<String> {
        let (x, y) = (self.at(self.w), self.at(self.h));
        let (w, h) = (self.len(self.w), self.len(self.h));
        let mut title = untabbed(self.text(x.saturating_add(2), 8));
        // the C# measures a title in UTF-16 units (parity/DIVERGENCES.md)
        let units = title.encode_utf16().count() as i32;
        if (w > units + 4) != (w - 4 > width::of_text(&title)) {
            title = "t".to_owned();
        }
        let titled = if self.rng.one_in(3) {
            "0".to_owned()
        } else {
            format!("1 {}", Script::quote(&title))
        };
        let style = self.rng.below(4);
        let (fg, title_fg, bold) = (self.color(), self.color(), self.rng.below(2));
        self.boxes += 1;
        if self.state.cuts_a_wide_character(Rect::new(x, y, w, h)) {
            self.left_out += 1;
            return None;
        }
        Some(format!("box {x} {y} {w} {h} {style} {fg} {titled} {title_fg} {bold}"))
    }

    fn status(&mut self) -> String {
        let (mut x, y) = (self.at(self.w), self.at(self.h));
        let columns = self.len(self.w);
        let clip = self.clip();
        let left: i32 = clip.split(' ').next().and_then(|n| n.parse().ok()).expect("a column");
        // a line wholly left of its clip is pinned by a unit test: the oracle cannot put the
        // C#'s fill right there and keep its dirty rows
        if columns > 0 && x.saturating_add(columns) <= left {
            x = left.saturating_sub(columns - 1);
        }
        // a tab may reach past the line's end, where the oracle cuts a line starting left of
        // its clip
        let column = if x < left { -1 } else { x };
        let (fg, bg, gap) = (self.color(), self.color(), self.rng.below(4));
        let mut line = format!("status {clip} {x} {y} {columns} {fg} {bg} {gap}");
        for _ in 0..2 {
            let count = self.rng.below(5);
            line += &format!(" {count}");
            for _ in 0..count {
                let text = untabbed(self.text(column, 14));
                let (fg, bg) = (self.color(), self.color());
                let (bold, priority) = (self.rng.below(2), self.rng.below(4));
                let (shrink, min) = (self.rng.below(2), self.rng.range(-1, 9));
                line += &format!(
                    " {} {fg} {bg} {bold} {priority} {shrink} {min}",
                    Script::quote(&text)
                );
            }
        }
        line
    }

    fn pixel(&mut self) -> String {
        let (x, y) = (self.rng.range(-2, 14), self.rng.range(-2, 14));
        // few colours, so that the two of a cell are often the same
        let color = *self.rng.pick(&[-1, 1, 1, 2, 250]);
        format!("pixel {x} {y} {color}")
    }

    fn op(&mut self, out: &mut Vec<String>) {
        match self.rng.below(22) {
            0 => {
                let (x, y) = (self.rng.below(self.w), self.rng.below(self.h));
                let text = self.text(x, 20);
                let (fg, bg) = (self.color(), self.color());
                out.push(format!("text {x} {y} {} {fg} {bg}", Script::quote(&text)));
            }
            1 => {
                let clip = format!("{} {}", self.at(self.w), self.at(self.h));
                out.push(format!("set_clip {clip} {} {}", self.len(self.w), self.len(self.h)));
            }
            2 => out.push(if self.rng.one_in(2) { "reset_clip" } else { "clear_dirty" }.into()),
            3..=5 => {
                if let Some(line) = self.boxed() {
                    out.push(line);
                }
            }
            6 | 7 => {
                let hint = self.hint(0);
                let verb = *self.rng.pick(&["steps", "hint_text"]);
                out.push(format!("{verb} {}", Script::quote(&hint)));
                let mut key = (*self.rng.pick(KEYS)).to_owned();
                for _ in 0..self.rng.below(3) {
                    key += *self.rng.pick(KEYS);
                }
                out.push(format!("name {}", Script::quote(&key)));
            }
            8 | 9 => {
                let (x, y) = (self.at(self.w), self.at(self.h));
                let clip = self.clip();
                let hint = untabbed(self.hint(x));
                let style = self.rng.below(2);
                let (fg, bg, cap) = (self.color(), self.color(), self.color());
                let hint = Script::quote(&hint);
                out.push(format!("hint {clip} {x} {y} {hint} {style} {fg} {bg} {cap}"));
                let (text, surface) = (self.color(), self.color());
                out.push(format!("cap_color {text} {surface} {}", self.rng.below(2)));
            }
            10..=12 => {
                let line = self.status();
                out.push(line);
            }
            13 => {
                let (x, y) = (self.at(self.w), self.at(self.h));
                let (w, h) = (self.rng.range(-2, 13), self.rng.range(-2, 13));
                let (fg, bg) = (self.color(), self.color());
                out.push(format!("surface {x} {y} {w} {h} {fg} {bg}"));
                for _ in 0..self.rng.below(30) {
                    let pixel = self.pixel();
                    out.push(pixel);
                }
                out.push("draw".into());
            }
            14 => {
                let pixel = self.pixel();
                out.push(pixel);
                if self.rng.one_in(6) {
                    out.push("unlight".into());
                }
                out.push("draw".into());
            }
            15 | 16 => {
                if self.rng.one_in(4) {
                    out.push(format!("ring {}", self.rng.range(1, 12)));
                }
                if self.rng.one_in(8) {
                    out.push("forget".into());
                }
                for _ in 0..self.rng.below(8) {
                    let value = self.number();
                    out.push(format!("push {value}"));
                }
                let (at, floor) = (self.number(), self.number());
                out.push(format!("sample {at} {floor}"));
            }
            17..=19 => {
                let (x, y) = (self.at(self.w), self.at(self.h));
                let clip = self.clip();
                let columns = self.len(self.w);
                let fg = self.color();
                let scale = self.number();
                let floor = self.number();
                let phase = if self.rng.one_in(2) { "0".to_owned() } else { self.number() };
                out.push(format!("spark {clip} {x} {y} {columns} {fg} {scale} {floor} {phase}"));
            }
            _ => {
                let (x, y) = (self.at(self.w), self.at(self.h));
                let clip = self.clip();
                let columns = self.len(self.w);
                let fraction = self.number();
                let (fg, empty_fg) = (self.color(), self.color());
                let mut glyph = || {
                    Script::quote(
                        &self.rng.pick(&['█', '░', '=', ' ', '你', '\u{301}']).to_string(),
                    )
                    .to_string()
                };
                let (fill, empty) = (glyph(), glyph());
                out.push(format!(
                    "bar {clip} {x} {y} {columns} {fraction} {fg} {fill} {empty} {empty_fg}"
                ));
            }
        }
    }
}

#[test]
fn the_painters_paint_what_the_csharp_ones_paint() {
    let mut oracle = Oracle::start();
    let mut g = Gen { rng: Rng::new(1), w: 1, h: 1, state: State::new(), boxes: 0, left_out: 0 };
    for _ in 0..2500 {
        let mut script = Script::new("painters");
        g.w = if g.rng.one_in(12) { g.rng.range(20, 50) } else { g.rng.range(1, 17) };
        g.h = g.rng.range(1, 9);
        let new = format!("new {} {}", g.w, g.h);
        let mut lines = vec![new];
        let mut ops = g.rng.range(4, 24);
        loop {
            for line in lines.drain(..) {
                g.state.apply(&line);
                script.push(line);
            }
            if ops == 0 {
                break;
            }
            ops -= 1;
            g.op(&mut lines);
        }
        assert_same(&mut oracle, &script, port);
    }
    assert!(g.left_out * 2 < g.boxes, "{} of {} boxes left out", g.left_out, g.boxes);
}
