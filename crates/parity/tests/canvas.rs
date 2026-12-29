use parity::{Line, Oracle, Reply, Rng, Script, agreeing, assert_same, dump};
use qxtui::core::canvas::Canvas;
use qxtui::core::theme::{Theme, ThemeRole};
use qxtui::render::frame::BoxStyle;
use qxtui::render::{CellBuffer, Style, TextStyle};
use qxtui::{Color, Rect};

const STYLES: [BoxStyle; 4] =
    [BoxStyle::SINGLE, BoxStyle::DOUBLE, BoxStyle::ROUNDED, BoxStyle::HEAVY];

const ROLES: [ThemeRole; 11] = [
    ThemeRole::Border,
    ThemeRole::Title,
    ThemeRole::Text,
    ThemeRole::Dim,
    ThemeRole::Faint,
    ThemeRole::Accent,
    ThemeRole::Success,
    ThemeRole::Warning,
    ThemeRole::Danger,
    ThemeRole::PanelBg,
    ThemeRole::Field,
];

fn rect(l: &mut Line) -> Rect {
    Rect::new(l.int(), l.int(), l.int(), l.int())
}

fn color(l: &mut Line) -> Color {
    Color::from_raw(l.int())
}

fn look(l: &mut Line) -> TextStyle {
    TextStyle { fg: color(l), bg: color(l), bold: l.bool() }
}

fn maybe<T>(l: &mut Line, read: impl FnOnce(&mut Line) -> T) -> Option<T> {
    l.bool().then(|| read(l))
}

fn port(script: &Script) -> Reply {
    let mut b = CellBuffer::new(1, 1);
    let (mut area, mut clip) = (Rect::default(), Rect::default());
    let theme = Theme::NIGHT;
    let reply = |line: &String| {
        let mut l = Line::new(line);
        let mut answer = String::new();
        let verb = l.verb().to_owned();
        match verb.as_str() {
            "new" => b = CellBuffer::new(l.int(), l.int()),
            "clip" => _ = b.set_clip(rect(&mut l)),
            "unclip" => b.reset_clip(),
            "clear_dirty" => b.clear_dirty(),
            "canvas" => (area, clip) = (rect(&mut l), rect(&mut l)),
            verb => {
                let mut hint = None;
                let mut c = Canvas::new(&mut b, area, clip, &theme, &mut hint);
                match verb {
                    "fill" => c.fill(color(&mut l)),
                    "fill_rect" => {
                        let part = rect(&mut l);
                        c.fill_rect(part, color(&mut l));
                    }
                    "text" => {
                        let (x, y) = (l.int(), l.int());
                        let line = l.text().to_owned();
                        answer = c.text(x, y, &line, look(&mut l)).to_string();
                    }
                    "fit" => {
                        let (x, y, columns) = (l.int(), l.int(), l.int());
                        let line = l.text().to_owned();
                        answer = c.text_fit(x, y, columns, &line, look(&mut l)).to_string();
                    }
                    "right" => {
                        let y = l.int();
                        let line = l.text().to_owned();
                        let style = look(&mut l);
                        answer = c.text_right(y, &line, style, l.int()).to_string();
                    }
                    "centered" => {
                        let y = l.int();
                        let line = l.text().to_owned();
                        answer = c.text_centered(y, &line, look(&mut l)).to_string();
                    }
                    "wrapped" => {
                        let (x, y, columns) = (l.int(), l.int(), l.int());
                        let body = l.text().to_owned();
                        let style = look(&mut l);
                        answer = c.wrapped(x, y, columns, &body, style, l.int()).to_string();
                    }
                    "box" => {
                        let part = rect(&mut l);
                        let style = &STYLES[l.int() as usize];
                        let border = maybe(&mut l, color);
                        let title = maybe(&mut l, |l| l.text().to_owned());
                        let title_fg = maybe(&mut l, color);
                        c.frame(part, style, border, title.as_deref(), title_fg);
                    }
                    "hline" | "vline" => {
                        let (x, y, length) = (l.int(), l.int(), l.int());
                        let fg = color(&mut l);
                        let glyph = l.text().chars().next().unwrap();
                        if verb == "hline" {
                            c.hline(x, y, length, fg, glyph);
                        } else {
                            c.vline(x, y, length, fg, glyph);
                        }
                    }
                    "style" => {
                        let (x, y, columns) = (l.int(), l.int(), l.int());
                        c.style(x, y, columns, Style::from_bits((l.int() << 2) as u16));
                    }
                    "role" => answer = c.color(ROLES[l.int() as usize]).raw().to_string(),
                    verb => panic!("no verb {verb}"),
                }
            }
        }
        format!("{answer}\n{}", dump(&b)).into_bytes()
    };
    script.lines().iter().map(reply).collect()
}

const NARROW: &[char] = &['a', 'b', 'c', 'K', ' ', ' ', ' ', '-', '…', 'é', '\u{301}'];
const WIDE: &[char] = &[
    'a', ' ', ' ', '-', '\u{301}', '\u{200D}', '\u{FE0F}', '\u{3000}', '你', '好', '😀', '🇸', '𝓣',
];

// no flags, joiners or wide blanks: the two wraps part there (parity/DIVERGENCES.md)
const WRAPPED: &[&str] = &["a", "b", "c", " ", " ", " ", "-", "e\u{301}", "你", "好", "😀"];

struct Gen {
    rng: Rng,
    w: i32,
    h: i32,
    area: Rect,
    /// Wide characters or boxes: a border through half a wide character clears it here and
    /// not in the C# (parity/DIVERGENCES.md).
    wide: bool,
}

impl Gen {
    fn color(&mut self) -> i32 {
        match self.rng.below(5) {
            0 => -1,
            1 => Color::rgb(self.rng.below(256) as u8, 7, 200).raw(),
            _ => self.rng.below(250),
        }
    }

    fn look(&mut self) -> String {
        format!("{} {} {}", self.color(), self.color(), u8::from(self.rng.one_in(3)))
    }

    /// Mostly around a side of the canvas, sometimes far off it.
    fn at(&mut self, side: i32) -> i32 {
        match self.rng.below(30) {
            0 => -100_000,
            1 => 100_000,
            _ => self.rng.range(-4, side.max(0) + 4),
        }
    }

    fn len(&mut self, side: i32) -> i32 {
        match self.rng.below(16) {
            0 => 0,
            1 => -self.rng.range(1, 5),
            2 => 1,
            3 => 2,
            4 => 2_000,
            _ => self.rng.range(1, side.max(0) + 6),
        }
    }

    fn text(&mut self, most: i32) -> String {
        let chars = if self.wide { WIDE } else { NARROW };
        let text: String = (0..self.rng.below(most)).map(|_| *self.rng.pick(chars)).collect();
        agreeing(&text)
    }

    fn area(&mut self) -> Rect {
        if self.rng.one_in(3) {
            // inside the buffer, as laid out widgets mostly are
            let x = self.rng.below(self.w);
            let y = self.rng.below(self.h);
            return Rect::new(
                x,
                y,
                self.rng.range(0, self.w - x + 1),
                self.rng.range(0, self.h - y + 1),
            );
        }
        let (x, y) = (self.rng.range(-5, self.w + 2), self.rng.range(-4, self.h + 2));
        Rect::new(x, y, self.rng.range(0, self.w + 6), self.rng.range(0, self.h + 5))
    }

    fn canvas(&mut self) -> String {
        self.area = self.area();
        let Rect { x, y, w, h } = self.area;
        let mut clip = self.area;
        if self.rng.one_in(2) {
            // a parent cutting it off
            let by = Rect::new(
                self.rng.range(-3, self.w),
                self.rng.range(-3, self.h),
                self.rng.range(0, self.w + 3),
                self.rng.range(0, self.h + 3),
            );
            clip = clip.intersect(by);
        }
        format!("canvas {x} {y} {w} {h} {} {} {} {}", clip.x, clip.y, clip.w, clip.h)
    }

    fn line(&mut self) -> String {
        let (w, h) = (self.area.w, self.area.h);
        let inside = Rect::new(0, 0, self.w, self.h).intersect(self.area) == self.area;
        match self.rng.below(24) {
            0 => self.canvas(),
            1 => match self.rng.below(4) {
                0 => "unclip".into(),
                1 => "clear_dirty".into(),
                // what the framework sets: what shows of the widget
                2 => {
                    let Rect { x, y, w, h } = self.area;
                    format!("clip {x} {y} {w} {h}")
                }
                _ => format!(
                    "clip {} {} {} {}",
                    self.at(self.w),
                    self.at(self.h),
                    self.len(self.w),
                    self.len(self.h)
                ),
            },
            2 => format!("fill {}", self.color()),
            3 => format!(
                "fill_rect {} {} {} {} {}",
                self.at(w),
                self.at(h),
                self.len(w),
                self.len(h),
                self.color()
            ),
            4..=6 => {
                let (x, y) = (self.at(w), self.at(h));
                format!("text {x} {y} {} {}", Script::quote(&self.text(24)), self.look())
            }
            7 | 8 => {
                let (x, y, columns) = (self.at(w), self.at(h), self.len(w));
                format!("fit {x} {y} {columns} {} {}", Script::quote(&self.text(24)), self.look())
            }
            9 => {
                let y = self.at(h);
                let line = self.text(16);
                let look = self.look();
                format!("right {y} {} {look} {}", Script::quote(&line), self.rng.range(-4, 8))
            }
            10 => {
                let y = self.at(h);
                format!("centered {y} {} {}", Script::quote(&self.text(24)), self.look())
            }
            11 | 12 => {
                let (x, y, columns) = (self.at(w), self.at(h), self.len(w));
                let words = if self.wide { WRAPPED } else { &WRAPPED[..8] };
                let mut body: String =
                    (0..self.rng.below(60)).map(|_| *self.rng.pick(words)).collect();
                if self.rng.one_in(3) {
                    body = body.replacen(' ', "\n", 2);
                }
                let look = self.look();
                let most = *self.rng.pick(&[i32::MAX, i32::MAX, 0, 1, 2, 3, -1]);
                format!("wrapped {x} {y} {columns} {} {look} {most}", Script::quote(&body))
            }
            13..=16 if !self.wide => {
                let (x, y, bw, bh) = if self.rng.one_in(2) {
                    (0, 0, w, h)
                } else {
                    (self.at(w), self.at(h), self.len(w), self.len(h))
                };
                let style = self.rng.below(4);
                let border =
                    if self.rng.one_in(2) { format!("1 {}", self.color()) } else { "0".into() };
                // a mark counts for the C#'s room for a title and not for the port's
                let title = if self.rng.one_in(2) {
                    format!("1 {}", Script::quote(&self.text(16).replace('\u{301}', "")))
                } else {
                    "0".into()
                };
                let fg =
                    if self.rng.one_in(2) { format!("1 {}", self.color()) } else { "0".into() };
                format!("box {x} {y} {bw} {bh} {style} {border} {title} {fg}")
            }
            17 => {
                let verb = if self.rng.one_in(2) { "hline" } else { "vline" };
                let (x, y) = (self.at(w), self.at(h));
                let length = self.len(w.max(h));
                let glyph = *self.rng.pick(if self.wide {
                    &["─", "你", "-"]
                } else {
                    &["─", "│", "-"]
                });
                format!("{verb} {x} {y} {length} {} \"{glyph}\"", self.color())
            }
            // the C# throws for a cell off the buffer, the port leaves it alone
            18 | 19 if inside => {
                let (x, y, columns) = (self.at(w), self.at(h), self.len(w));
                format!("style {x} {y} {columns} {}", self.rng.below(64))
            }
            20 => format!("role {}", self.rng.below(ROLES.len() as i32)),
            _ => {
                let (x, y) = (self.at(w), self.at(h));
                format!("text {x} {y} {} {}", Script::quote(&self.text(12)), self.look())
            }
        }
    }
}

#[test]
fn the_canvas_paints_what_the_csharp_one_paints() {
    let mut oracle = Oracle::start();
    let mut g = Gen { rng: Rng::new(0x0CA7), w: 1, h: 1, area: Rect::default(), wide: false };
    for _ in 0..3000 {
        g.w = g.rng.range(1, 30);
        g.h = g.rng.range(1, 10);
        g.wide = g.rng.one_in(2);
        let mut script = Script::new("canvas");
        script.push(format!("new {} {}", g.w, g.h));
        let first = g.canvas();
        script.push(first);
        for _ in 0..20 {
            let line = g.line();
            script.push(line);
        }
        assert_same(&mut oracle, &script, port);
    }
}
