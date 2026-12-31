//! What must be recognised, and beside it what looks like it and must not be: most of both is
//! painted the way widgets of real programs paint it.

use super::*;
use crate::core::canvas::{Canvas, Sharp};
use crate::render::drawing::{Camera, Drawings, Marks, Points};
use crate::render::free_text::FreeTexts;
use crate::render::{Anchor, TextStyle, width};

mod apps;

const PAGE: Color = Color::rgb(20, 20, 26);
const RAISED: Color = Color::rgb(60, 60, 74);
const OTHER: Color = Color::rgb(90, 40, 40);
const TEXT: Color = Color::rgb(220, 220, 230);

/// A widget on a page of one ground, with all the library would know of it.
struct Look {
    theme: Theme,
    screen: Size,
    rect: Rect,
    page: Color,
    flags: Flags,
    state: PartState,
    pointer: Option<Point>,
    acts: u32,
    held: bool,
    selects: bool,
    outline: Option<Rect>,
    element: fn(Point) -> u64,
    /// The terminal draws free texts.
    texts: bool,
    memory: Option<Box<Memory>>,
    scratch: Scratch,
}

impl Look {
    fn new(w: i32, h: i32) -> Self {
        Look {
            theme: Theme::very_vague(),
            screen: Size::new(w + 8, h + 4),
            rect: Rect::new(4, 2, w, h),
            page: PAGE,
            flags: Flags::default(),
            state: PartState::default(),
            pointer: None,
            acts: 0,
            held: false,
            selects: false,
            outline: None,
            element: |_| 0,
            texts: false,
            memory: None,
            scratch: Scratch::default(),
        }
    }

    /// One that is pressed and takes the keyboard.
    fn pressable(w: i32, h: i32) -> Self {
        let mut look = Look::new(w, h);
        (look.flags.clickable, look.flags.focusable) = (true, true);
        look
    }

    fn at(&mut self, x: i32, y: i32) -> &mut Self {
        (self.pointer, self.state.hover) = (Some(Point::new(x, y)), true);
        self
    }

    /// The shapes after `paint`, other than the grounds under them.
    fn paint(&mut self, paint: impl FnOnce(&mut Canvas<'_>)) -> Vec<Shape> {
        let mut list = self.lists(paint);
        list.retain(|shape| shape.kind != Kind::Ground);
        list
    }

    fn lists(&mut self, paint: impl FnOnce(&mut Canvas<'_>)) -> Vec<Shape> {
        let all = Rect::new(0, 0, self.screen.w, self.screen.h);
        let mut cells = CellBuffer::new(all.w, all.h);
        cells.fill_rect(all, Cell::new(' ', Color::DEFAULT, self.page));
        let area = self.rect.intersect(all);
        let behind = rim(&cells, area, Color::DEFAULT).ground;
        let mut list = Vec::new();
        cells.set_clip(area);
        let canvas = Canvas::new(&mut cells, self.rect, area, &self.theme);
        let sharp =
            Sharp { drawings: &mut Drawings::default(), row: 4.0, room: usize::MAX, earlier: &[] };
        let canvas = canvas.with_shapes(&mut list, None, Under::default(), Some(sharp));
        let mut kept = FreeTexts::default();
        paint(&mut canvas.with_texts(&mut kept));
        let selects = self.selects;
        let known = Known {
            flags: self.flags,
            state: self.state,
            pointer: self.pointer,
            held: self.held,
            acts: self.acts,
            behind,
            plain: Color::DEFAULT,
            under: Under::default(),
            said: &[],
            outline: self.outline,
            element: &self.element,
            selects: &|| selects,
        };
        let before = cells.cells().to_vec();
        let Look { theme, memory, scratch, .. } = self;
        let texts = self.texts.then_some(&mut kept);
        guess(&cells, (self.rect, area), theme, &known, memory, scratch, (&mut list, texts));
        assert_eq!(cells.cells(), &before[..], "a guess changes no cell");
        let inside = |s: &Shape| s.area.intersect(area) == s.area;
        assert!(list.iter().all(inside), "a shape outside the widget: {list:?}");
        list
    }

    /// What naming `parts` would have laid; their areas are counted from the widget.
    fn named(&self, parts: &[(Part, Rect, PartState)]) -> Vec<Shape> {
        let mut list: Vec<Shape> = Vec::new();
        for &(part, area, state) in parts {
            let at = Rect::new(area.x + self.rect.x, area.y + self.rect.y, area.w, area.h);
            // it starts with the band, as one that `Canvas::frame` lays
            if let (Part::TitleBar(_), Some(card)) = (part, list.last_mut()) {
                card.inset[1] = 0;
            }
            // a grey well has the fill of the library's own field
            let usual = self.theme.get(ThemeRole::Field);
            let (laid, stands) = match part {
                Part::Field(own) if own != OTHER => (Part::Field(usual), Some(own)),
                _ => (part, None),
            };
            super::parts::shapes(laid, at, state, &self.theme, Color::DEFAULT, |shape| {
                list.push(Shape { stands: shape.stands.and(stands).or(shape.stands), ..shape });
            });
        }
        list
    }

    #[track_caller]
    fn shows(&mut self, parts: &[(Part, Rect, PartState)], paint: impl FnOnce(&mut Canvas<'_>)) {
        let list = self.paint(paint);
        assert_eq!(list, self.named(parts));
    }

    #[track_caller]
    fn stays(&mut self, paint: impl FnOnce(&mut Canvas<'_>)) {
        let list = self.lists(paint);
        assert!(list.is_empty(), "taken for a part: {list:?}");
    }
}

fn on(bg: Color) -> TextStyle {
    TextStyle { fg: TEXT, bg, ..TextStyle::default() }
}

fn ink(fg: Color, bg: Color) -> TextStyle {
    TextStyle { fg, bg, ..TextStyle::default() }
}

const REST: PartState =
    PartState { hover: false, focus: false, pressed: false, current: false, disabled: false };
const HOVER: PartState = PartState { hover: true, ..REST };
const FOCUS: PartState = PartState { focus: true, ..REST };
const CURRENT: PartState = PartState { current: true, ..REST };

/// A button in a grey of its app's.
fn button(ground: Color) -> Part {
    Part::Button { ground, main: false }
}

fn rows(canvas: &mut Canvas<'_>, lines: &[&str]) {
    for (y, line) in lines.iter().enumerate() {
        canvas.text(0, y as i32, line, on(Color::DEFAULT));
    }
}

// ---- buttons

#[test]
fn what_a_known_part_lies_on_is_what_is_beside_it_now() {
    let paint = |page: Color| {
        move |c: &mut Canvas<'_>| {
            c.fill(page);
            c.text(1, 1, " Save ", on(RAISED));
            c.text(10, 1, " 3 ", on(OTHER));
        }
    };
    let lit = Color::rgb(30, 34, 52);
    let mut look = Look::pressable(20, 3);
    for page in [PAGE, lit, PAGE] {
        let list = look.lists(paint(page));
        let grounds: Vec<(Color, Rect)> = list
            .iter()
            .filter(|shape| shape.kind == Kind::Ground)
            .map(|shape| (shape.fill, shape.area))
            .collect();
        let under = [Rect::new(5, 3, 6, 1), Rect::new(14, 3, 3, 1)];
        assert_eq!(grounds, under.map(|area| (page, area)), "{list:?}");
    }
}

#[test]
fn a_filled_button_is_a_control_in_the_state_it_is_in() {
    let paint = |c: &mut Canvas<'_>| {
        c.fill(RAISED);
        c.text(2, 0, "Save", on(RAISED));
    };
    let whole = Rect::new(0, 0, 8, 1);
    let mut look = Look::pressable(8, 1);
    look.shows(&[(button(RAISED), whole, REST)], paint);
    look.at(3, 0).shows(&[(button(RAISED), whole, HOVER)], paint);
    look.state.pressed = true;
    let pressed = PartState { pressed: true, ..HOVER };
    look.shows(&[(button(RAISED), whole, pressed)], paint);
    look.state = PartState { disabled: true, ..REST };
    look.shows(&[(button(RAISED), whole, look.state)], paint);
    look.state = FOCUS;
    look.shows(&[(button(RAISED), whole, FOCUS)], paint);
}

#[test]
fn a_button_three_rows_high_is_one_control() {
    Look::pressable(12, 3).shows(&[(button(RAISED), Rect::new(0, 0, 12, 3), REST)], |c| {
        c.fill(RAISED);
        c.text(3, 1, "Cancel", on(RAISED));
    });
}

#[test]
fn half_blocks_beside_a_label_say_where_the_keyboard_is() {
    let accent = Theme::very_vague().accent;
    let mut look = Look::pressable(20, 1);
    look.state = FOCUS;
    let (ok, no) = (Rect::new(1, 0, 6, 1), Rect::new(9, 0, 6, 1));
    look.shows(&[(button(RAISED), ok, REST), (button(RAISED), no, FOCUS)], |c| {
        c.text(1, 0, "  OK  ", on(RAISED));
        c.text(9, 0, "  No  ", on(RAISED));
        c.text(9, 0, "▌", ink(accent, RAISED));
        c.text(14, 0, "▐", ink(accent, RAISED));
    });
}

#[test]
fn each_button_of_a_bar_is_a_control_and_only_the_one_under_the_pointer_lit() {
    let paint = |c: &mut Canvas<'_>| {
        c.text(0, 0, " Build ", on(RAISED));
        c.text(9, 0, " Test ", on(RAISED));
        c.text(17, 0, " Run ", on(OTHER));
    };
    let mut look = Look::pressable(24, 1);
    let (build, test, run) = (Rect::new(0, 0, 7, 1), Rect::new(9, 0, 6, 1), Rect::new(17, 0, 5, 1));
    look.at(10, 0).shows(
        &[
            (button(RAISED), build, REST),
            (button(RAISED), test, HOVER),
            (Part::Control(OTHER), run, REST),
        ],
        paint,
    );
}

#[test]
fn a_chevron_at_the_end_of_a_buttons_label_is_drawn() {
    let mark =
        Part::Mark { sign: Sign::ChevronDown, ink: Color::rgb(220, 220, 230), ground: RAISED };
    let parts =
        [(button(RAISED), Rect::new(0, 0, 10, 1), REST), (mark, Rect::new(7, 0, 1, 1), REST)];
    Look::pressable(10, 1).shows(&parts, |c| {
        c.fill(RAISED);
        c.text(2, 0, "File ▾", on(RAISED));
    });
}

/// The free texts among `list`: the cells each has, and the column it is drawn from, counted
/// from the widget.
fn moved(list: &[Shape]) -> Vec<(Rect, f32)> {
    let texts = list.iter().filter(|shape| shape.kind == Kind::Text);
    let at = texts.map(|s| (s.text.cells, s.area.x as f32 + s.seen.x - 4.0));
    at.map(|(cells, left)| (Rect::new(cells.x - 4, cells.y - 2, cells.w, cells.h), left)).collect()
}

#[test]
fn a_label_that_no_cell_has_in_the_middle_is_drawn_there() {
    let found = |label: &str, x: i32, paint: &dyn Fn(&mut Canvas<'_>)| {
        let mut look = Look::pressable(9, 1);
        look.texts = true;
        look.paint(|c| {
            c.fill(RAISED);
            c.text(x, 0, label, on(RAISED));
            paint(c);
        })
    };
    let none = |_: &mut Canvas<'_>| {};
    // four of nine: two and a half at either side, whichever way its cells are off
    for x in [2, 3] {
        assert_eq!(moved(&found("Save", x, &none)), [(Rect::new(x, 0, 4, 1), 2.5)]);
    }
    assert_eq!(moved(&found("Saved", 2, &none)), []);
    // what a free text can't be said with stays as it is
    let red = |c: &mut Canvas<'_>| _ = c.text(2, 0, "S", ink(Color::rgb(250, 90, 90), RAISED));
    assert_eq!(moved(&found("Save", 2, &red)), []);
    let mut look = Look::pressable(9, 1);
    let plain = look.paint(|c| {
        c.fill(RAISED);
        c.text(2, 0, "Save", on(RAISED));
    });
    assert!(!plain.is_empty() && moved(&plain).is_empty(), "drawn by a terminal that can't");
}

#[test]
fn the_sign_of_a_label_goes_along_with_it_to_the_middle() {
    let mut look = Look::pressable(9, 1);
    look.texts = true;
    let list = look.paint(|c| {
        c.fill(RAISED);
        c.text(1, 0, "+ File", on(RAISED));
    });
    assert_eq!(moved(&list), [(Rect::new(3, 0, 4, 1), 3.5)]);
    // the plus in the middle of its own cell and the next: half a cell on as well
    let strokes: Vec<Rect> =
        list.iter().filter(|s| s.kind == Kind::Stroke).map(|s| s.area).collect();
    assert_eq!(strokes, [Rect::new(5, 2, 2, 1); 2]);
}

#[test]
fn a_sign_alone_on_a_button_is_drawn_in_the_middle_of_it() {
    let signs = [("◧", Sign::HalfLeft), ("×", Sign::Close), ("↑", Sign::ArrowUp)];
    for (label, sign) in signs {
        for (w, x) in [(4, 1), (5, 2)] {
            let whole = Rect::new(0, 0, w, 1);
            let mark = Part::Mark { sign, ink: TEXT, ground: RAISED };
            let mut look = Look::pressable(w, 1);
            let list = look.paint(|c| {
                c.fill(RAISED);
                c.text(x, 0, label, on(RAISED));
            });
            let mut named = look.named(&[(button(RAISED), whole, REST), (mark, whole, REST)]);
            // the boxes of a sign take the place of the character as its strokes do
            named.iter_mut().skip(3).for_each(|shape| shape.every |= shape.kind == Kind::Box);
            assert_eq!(list, named, "{label} in {w}");
        }
    }
}

#[test]
fn a_sign_joined_with_something_is_another_character_and_stays() {
    let drawn = |label: &str| {
        let list = Look::pressable(12, 1).paint(|c| {
            c.fill(RAISED);
            c.text((12 - width::of_text(label)) / 2, 0, label, on(RAISED));
        });
        list.iter().any(|shape| shape.kind == Kind::Stroke)
    };
    // the arrow on a key cap, and the box as an emoji
    for label in ["↑\u{20DE}", "↑\u{20DE} Save", "Save ↑\u{20DE}", "☑\u{FE0F} Save"] {
        let plain = label.replace(['\u{20DE}', '\u{FE0F}'], "");
        assert_eq!((drawn(&plain), drawn(label)), (true, false), "{label}");
    }
}

#[test]
fn what_is_like_a_button_but_is_none_stays() {
    // filled and pressed, but the text runs from edge to edge or stands at the left
    Look::pressable(8, 1).stays(|c| {
        c.fill(RAISED);
        c.text(0, 0, "a header", on(RAISED));
    });
    Look::pressable(20, 1).stays(|c| {
        c.fill(RAISED);
        c.text(1, 0, "a line", on(RAISED));
    });
    // on a ground no different from the page's
    let mut look = Look::pressable(8, 1);
    look.page = RAISED;
    look.stays(|c| {
        c.fill(RAISED);
        c.text(2, 0, "Save", on(RAISED));
    });
    // two texts, a graph, a bar
    for text in ["ab      cd", "  ▁▂▅▇▅▂  ", "  ██████  ", "  ⣀⣤⣶⣿⣶⣤  "]
    {
        Look::pressable(10, 1).stays(|c| {
            c.fill(RAISED);
            c.text(0, 0, text, on(RAISED));
        });
    }
    // a text field that a press puts the caret in: it holds the mouse to select
    let mut look = Look::pressable(10, 1);
    look.flags.captures_mouse = true;
    look.stays(|c| {
        c.fill(RAISED);
        c.text(1, 0, "a value!", on(RAISED));
    });
    // nobody can press it, and it is wider than a tag
    Look::new(16, 1).stays(|c| {
        c.fill(RAISED);
        c.text(5, 0, "Status", on(RAISED));
    });
}

#[test]
fn a_button_in_the_accent_is_the_main_one_and_a_colour_of_its_own_stays() {
    let accent = Theme::very_vague().accent;
    let whole = Rect::new(0, 0, 8, 1);
    let paint = |bg| {
        move |c: &mut Canvas<'_>| {
            c.fill(bg);
            c.text(2, 0, "Send", on(bg));
        }
    };
    let main = Part::Button { ground: accent, main: true };
    Look::pressable(8, 1).shows(&[(main, whole, REST)], paint(accent));
    Look::pressable(8, 1).shows(&[(Part::Control(OTHER), whole, REST)], paint(OTHER));
    // a light grey under dark text, which could not be read on the look's own
    let light = Color::rgb(200, 200, 200);
    Look::pressable(8, 1).shows(&[(Part::Control(light), whole, REST)], |c| {
        c.fill(light);
        c.text(2, 0, "Send", ink(PAGE, light));
    });
}

#[test]
fn a_button_that_says_something_with_its_grey_keeps_it() {
    const ON: Color = Color::rgb(80, 80, 96);
    let whole = Rect::new(0, 0, 8, 1);
    let paint = |bg| {
        move |c: &mut Canvas<'_>| {
            c.fill(bg);
            c.text(2, 0, "Bold", on(bg));
        }
    };
    // lighter under the pointer is no more than that
    let mut look = Look::pressable(8, 1);
    look.shows(&[(button(RAISED), whole, REST)], paint(RAISED));
    look.at(3, 0).shows(&[(button(ON), whole, HOVER)], paint(ON));
    look.state.hover = false;
    look.shows(&[(button(RAISED), whole, REST)], paint(RAISED));
    // turned on, it is another at rest
    look.shows(&[(Part::Control(ON), whole, REST)], paint(ON));
    look.shows(&[(Part::Control(RAISED), whole, REST)], paint(RAISED));
    // and one of several is unlike the others
    let (left, right) = (Rect::new(1, 0, 6, 1), Rect::new(9, 0, 6, 1));
    let parts = [(Part::Control(RAISED), left, REST), (Part::Control(ON), right, REST)];
    Look::pressable(16, 1).shows(&parts, |c| {
        c.text(1, 0, " List ", on(RAISED));
        c.text(9, 0, " Grid ", on(ON));
    });
}

/// `text` on `ground` with the half blocks that round its ends, from the first of them on.
fn round(c: &mut Canvas<'_>, (x, y): (i32, i32), text: &str, ground: Color) {
    let end = x + 1 + text.chars().count() as i32;
    c.text(x, y, "▐", ink(ground, Color::DEFAULT));
    c.text(x + 1, y, text, on(ground));
    c.text(end, y, "▌", ink(ground, Color::DEFAULT));
}

#[test]
fn the_rounded_ends_of_a_button_are_part_of_it() {
    let whole = Rect::new(0, 0, 10, 1);
    let mut look = Look::pressable(10, 1);
    look.shows(&[(button(RAISED), whole, REST)], |c| round(c, (0, 0), "  Save  ", RAISED));
    // the pointer on an end is on the button
    look.at(0, 0);
    look.shows(&[(button(RAISED), whole, HOVER)], |c| round(c, (0, 0), "  Save  ", RAISED));
    let (ok, no) = (Rect::new(1, 1, 6, 1), Rect::new(9, 1, 6, 1));
    let mut look = Look::pressable(24, 3);
    look.shows(&[(button(RAISED), ok, REST), (button(RAISED), no, REST)], |c| {
        round(c, (1, 1), " OK ", RAISED);
        round(c, (9, 1), " No ", RAISED);
    });
}

// ---- switches

fn switch(ground: Color, on: bool) -> Part {
    Part::Mark { sign: Sign::Switch(on), ink: Theme::very_vague().text, ground }
}

#[test]
fn a_dot_at_one_end_of_a_short_ground_is_a_switch() {
    let accent = Theme::very_vague().accent;
    let whole = Rect::new(0, 0, 5, 1);
    let mut look = Look::pressable(5, 1);
    look.shows(&[(switch(RAISED, false), whole, REST)], |c| _ = c.text(0, 0, " ●   ", on(RAISED)));
    look.shows(&[(switch(accent, true), whole, REST)], |c| _ = c.text(0, 0, "   ● ", on(accent)));
    look.at(0, 0);
    look.shows(&[(switch(accent, true), whole, HOVER)], |c| round(c, (0, 0), "  ●", accent));
    // beside their labels, one below the other
    let at = |y| Rect::new(20, y, 5, 1);
    let mut look = Look::pressable(27, 4);
    look.shows(
        &[(switch(RAISED, false), at(1), REST), (switch(RAISED, false), at(2), REST)],
        |c| {
            rows(c, &["", " Wrap lines", " Line numbers"]);
            c.text(20, 1, " ●   ", on(RAISED));
            round(c, (20, 2), "●  ", RAISED);
        },
    );
}

#[test]
fn a_dot_on_a_ground_is_not_always_a_switch() {
    // in the middle, with a word, on a long track, or two of them
    for text in ["  ●  ", " ● on", " ●       ", "●   ●"] {
        let w = text.chars().count() as i32;
        let mut look = Look::pressable(27, 3);
        let list = look.paint(|c| {
            rows(c, &["", " Wrap"]);
            c.text(25 - w, 1, text, on(RAISED));
        });
        let knobs = list.iter().filter(|shape| shape.radius == u8::MAX).count();
        assert_eq!(knobs, 0, "{text}: {list:?}");
    }
    // nothing to press, or selected
    Look::new(5, 1).stays(|c| _ = c.text(0, 0, " ●   ", on(RAISED)));
    let mut look = Look::pressable(27, 3);
    look.selects = true;
    look.stays(|c| {
        rows(c, &["", " Wrap"]);
        c.text(20, 1, " ●   ", on(RAISED));
    });
}

// ---- choices

/// The days, weeks and months of a calendar, `chosen` of them on `ground`.
fn choice(c: &mut Canvas<'_>, (x, y): (i32, i32), chosen: usize, ground: Color) {
    let mut at = x;
    for (i, label) in [" Day ", " Week ", " Month "].into_iter().enumerate() {
        c.text(at, y, label, on(if i == chosen { ground } else { RAISED }));
        at += label.len() as i32;
    }
}

fn days(x: i32, y: i32) -> [Rect; 4] {
    let at = |from, w| Rect::new(x + from, y, w, 1);
    [at(0, 18), at(0, 5), at(5, 6), at(11, 7)]
}

#[test]
fn labels_on_one_ground_with_one_on_another_are_a_choice() {
    let accent = Theme::very_vague().accent;
    let track = Part::Trough(RAISED);
    let [all, day, week, month] = days(0, 0);
    let mut look = Look::pressable(18, 1);
    let rest = (Part::Segment(RAISED), day, REST);
    let chosen = (Part::Segment(accent), week, CURRENT);
    let paint = |c: &mut Canvas<'_>| choice(c, (0, 0), 1, accent);
    look.shows(&[(track, all, REST), rest, chosen, (Part::Segment(RAISED), month, REST)], paint);
    look.at(13, 0);
    look.shows(&[(track, all, REST), rest, chosen, (Part::Segment(RAISED), month, HOVER)], paint);
    // beside its label
    let [all, day, week, month] = days(12, 1);
    let parts = [
        (track, all, REST),
        (Part::Segment(accent), day, CURRENT),
        (Part::Segment(RAISED), week, REST),
        (Part::Segment(RAISED), month, REST),
    ];
    Look::pressable(40, 3).shows(&parts, |c| {
        rows(c, &["", " Show"]);
        choice(c, (12, 1), 0, accent);
    });
}

#[test]
fn a_choice_of_two_is_told_by_the_accent_and_by_what_is_clicked() {
    let accent = Theme::very_vague().accent;
    let paint = |ground| {
        move |c: &mut Canvas<'_>| {
            c.text(0, 0, " Off ", on(RAISED));
            c.text(5, 0, " On ", on(ground));
        }
    };
    let (off, turned) = (Rect::new(0, 0, 5, 1), Rect::new(5, 0, 4, 1));
    let mut look = Look::pressable(9, 1);
    look.element = |at| u64::from(at.x >= 5);
    let parts = [
        (Part::Trough(RAISED), Rect::new(0, 0, 9, 1), REST),
        (Part::Segment(RAISED), off, REST),
        (Part::Segment(accent), turned, CURRENT),
    ];
    look.shows(&parts, paint(accent));
    let troughs = |look: &mut Look, ground| {
        let list = look.paint(paint(ground));
        list.iter().filter(|shape| shape.radius == u8::MAX).count()
    };
    assert_eq!(troughs(&mut look, OTHER), 0);
    look.element = |_| 0;
    assert_eq!(troughs(&mut look, accent), 0);
}

#[test]
fn what_is_like_a_choice_but_is_none_has_no_track() {
    let accent = Theme::very_vague().accent;
    let none = |mut look: Look, paint: &dyn Fn(&mut Canvas<'_>)| {
        let list = look.paint(paint);
        assert!(list.iter().all(|shape| shape.radius != u8::MAX), "{list:?}");
    };
    // a bar of menus with one open, and a status bar with its mode
    none(Look::pressable(40, 1), &|c| {
        c.fill(RAISED);
        c.text(1, 0, "File  Edit  View", on(RAISED));
        c.text(6, 0, " Edit ", on(accent));
    });
    none(Look::pressable(40, 1), &|c| {
        c.fill(RAISED);
        c.text(0, 0, " NORMAL ", on(accent));
        c.text(9, 0, "Main.cs", on(RAISED));
        c.text(30, 0, "Ln 1  LF", on(RAISED));
    });
    // a word picked out in a sentence, and one that is selected
    none(Look::pressable(18, 1), &|c| {
        c.text(0, 0, " one two three    ", on(RAISED));
        c.text(5, 0, "two", on(accent));
    });
    let mut look = Look::pressable(18, 1);
    look.selects = true;
    none(look, &|c| choice(c, (0, 0), 1, accent));
    // a text field, which holds the mouse
    let mut look = Look::pressable(18, 1);
    look.flags.captures_mouse = true;
    none(look, &|c| choice(c, (0, 0), 1, accent));
    // the head of a table is as wide as what is below it
    none(Look::pressable(18, 4), &|c| {
        choice(c, (0, 0), 1, accent);
        rows(c, &["", " 1    2     3", " 4    5     6"]);
    });
}

// ---- tags

#[test]
fn a_short_padded_ground_beside_text_is_a_badge_and_a_count_s_where_it_is_digits() {
    for (text, part) in [(" 12 ", COUNT), (" v2 ", Part::Badge(OTHER))] {
        let mut look = Look::new(24, 3);
        look.shows(&[(part, Rect::new(9, 1, 4, 1), REST)], |c| {
            c.text(1, 0, "alpha", on(Color::DEFAULT));
            c.text(1, 1, "inbox", on(Color::DEFAULT));
            c.text(9, 1, text, on(OTHER));
            c.text(1, 2, "gamma", on(Color::DEFAULT));
        });
    }
}

const COUNT: Part = Part::Count { ground: OTHER, tight: false, own: true };

/// A list of names, each with `counts` behind it that end at column 22.
fn counted(c: &mut Canvas<'_>, counts: &[&str], ground: Color) {
    for (y, count) in (0..).zip(counts) {
        c.text(1, y, "name.rs", on(PAGE));
        c.text(22 - count.len() as i32, y, count, on(ground));
    }
}

#[test]
fn counts_right_below_one_another_are_badges_where_a_click_tells_the_rows_apart() {
    let mut look = Look::pressable(24, 4);
    look.element = |at| at.y as u64;
    let badge = |x, y, w| (COUNT, Rect::new(x, y, w, 1), REST);
    let all = [badge(19, 0, 3), badge(18, 1, 4), badge(18, 2, 4), badge(19, 3, 3)];
    look.shows(&all, |c| counted(c, &[" 2 ", " 14 ", " 31 ", " 7 "], OTHER));
    // the current row may have their ground
    let row = Part::Row(OTHER);
    let current = PartState { current: true, ..REST };
    look.shows(&[(row, Rect::new(0, 1, 24, 1), current), all[0], all[2], all[3]], |c| {
        counted(c, &[" 2 ", "", " 31 ", " 7 "], OTHER);
        c.text(0, 1, &format!("{:24}", "▌name.rs"), on(OTHER));
        c.text(0, 1, "▌", ink(c.theme().accent, OTHER));
    });
    // at a selection they stay what they were, and none is found
    look.selects = true;
    look.shows(&[all[0], all[2], all[3]], |c| counted(c, &[" 2 ", "", " 31 ", " 7 "], OTHER));
    look.stays(|c| counted(c, &[" 777 ", "", "", ""], OTHER));
}

#[test]
fn a_column_on_one_ground_has_no_badges() {
    let rows = || {
        let mut look = Look::pressable(24, 4);
        look.element = |at| at.y as u64;
        look
    };
    // numbers to the right of their column, one row of them like a badge
    rows().stays(|c| counted(c, &["   2 ", "  14 ", " 310 ", "   7 "], OTHER));
    rows().stays(|c| counted(c, &[" 310 ", "  14 ", " 310 ", " 310 "], OTHER));
    // numbers between two texts
    rows().stays(|c| {
        counted(c, &[" 11 ", " 12 ", " 13 ", " 14 "], OTHER);
        c.text(23, 2, "x", on(PAGE));
    });
}

#[test]
fn of_the_counts_in_a_column_all_are_badges_or_none() {
    // where nothing says that these are rows, two that touch are none, and so is the one alone
    Look::pressable(24, 4).stays(|c| counted(c, &[" 2 ", " 14 ", "", " 7 "], OTHER));
    Look::new(24, 4).stays(|c| counted(c, &[" 7 ", "", " 14 ", " 2 "], OTHER));
    // each alone, they are
    let badge = |x, y, w| (COUNT, Rect::new(x, y, w, 1), REST);
    Look::new(24, 4).shows(&[badge(19, 0, 3), badge(18, 2, 4)], |c| {
        counted(c, &[" 7 ", "", " 14 ", ""], OTHER);
    });
    // one that is no badge by its room makes the others none
    let mut look = Look::pressable(24, 4);
    look.element = |at| at.y as u64;
    look.stays(|c| counted(c, &[" 310 ", "", "   7 ", ""], OTHER));
}

#[test]
fn grounds_in_running_text_are_no_badges() {
    // a search's hits, inline code with blanks in it, a word picked out
    Look::new(40, 3).stays(|c| {
        c.text(0, 0, "let value = other value;", on(Color::DEFAULT));
        c.text(4, 0, "value", on(OTHER));
        c.text(18, 0, "value", on(OTHER));
        c.text(0, 1, "call  run()  and see", on(Color::DEFAULT));
        c.text(5, 1, " run() ", on(RAISED));
        c.text(0, 2, "a b c", on(Color::DEFAULT));
        c.text(2, 2, " ", on(OTHER));
    });
}

#[test]
fn a_selection_is_no_badge() {
    let paint = |c: &mut Canvas<'_>| {
        c.text(0, 1, "one    two    three", on(Color::DEFAULT));
        c.text(6, 1, " two ", on(OTHER));
    };
    let mut look = Look::new(30, 3);
    look.selects = true;
    look.stays(paint);
}

#[test]
fn a_heat_map_and_blocks_of_colour_stay() {
    Look::pressable(40, 6).stays(|c| {
        for y in 0..6 {
            for x in 0..40 {
                let bg = Color::rgb((x * 6) as u8, (y * 40) as u8, 90);
                c.text(x, y, " ", on(bg));
            }
        }
    });
    Look::pressable(40, 6).stays(|c| {
        for x in 0..5 {
            for y in 1..5 {
                c.text(x * 7 + 2, y, "     ", on(Color::rgb(40 * x as u8, 80, 90)));
            }
        }
    });
}

// ---- frames and lines

#[test]
fn a_frame_round_the_whole_widget_is_a_surface_with_a_title_bar() {
    let theme = Theme::very_vague();
    let whole = Rect::new(0, 0, 20, 5);
    let surface = |ink, state| (Part::Surface(ink), whole, state);
    let title = (Part::TitleBar(Color::DEFAULT), Rect::new(0, 0, 20, 1), REST);
    for style in STYLES {
        for (ink, state) in [(theme.border, REST), (theme.accent, FOCUS)] {
            let paint = |c: &mut Canvas<'_>, name: &str| {
                framed(c, whole, &style, ink, Color::DEFAULT);
                c.text(2, 0, name, on(Color::DEFAULT));
                c.text(2, 2, "text", on(Color::DEFAULT));
            };
            Look::new(20, 5).shows(&[surface(ink, state), title], |c| paint(c, " Files "));
            Look::new(20, 5).shows(&[surface(ink, state)], |c| paint(c, ""));
        }
    }
}

fn framed(c: &mut Canvas<'_>, area: Rect, style: &BoxStyle, fg: Color, bg: Color) {
    let Rect { x, y, w, h } = area;
    let mut put = |x, y, ch: char| {
        c.text(x, y, ch.encode_utf8(&mut [0; 4]), ink(fg, bg));
    };
    for x in x + 1..x + w - 1 {
        put(x, y, style.horizontal);
        put(x, y + h - 1, style.horizontal);
    }
    for y in y + 1..y + h - 1 {
        put(x, y, style.vertical);
        put(x + w - 1, y, style.vertical);
    }
    put(x, y, style.top_left);
    put(x + w - 1, y, style.top_right);
    put(x, y + h - 1, style.bottom_left);
    put(x + w - 1, y + h - 1, style.bottom_right);
}

/// A shadow or glow that is only there to fade in from.
fn faded(shape: &Shape) -> bool {
    shape.kind == Kind::Shadow && shape.strength == 0
}

#[test]
fn a_frame_on_a_ground_of_its_own_is_a_card_in_that_colour() {
    let theme = Theme::very_vague();
    let card = Rect::new(4, 1, 12, 4);
    let mut look = Look::new(24, 6);
    let list = look.paint(|c| {
        for y in card.y..card.bottom() {
            c.text(card.x, y, "            ", on(RAISED));
        }
        framed(c, card, &BoxStyle::ROUNDED, theme.border, RAISED);
        c.text(7, 2, "a note", on(RAISED));
    });
    let shown: Vec<Shape> = list.into_iter().filter(|s| !faded(s)).collect();
    let [body] = shown[..] else { panic!("{shown:?}") };
    assert_eq!((body.kind, body.stands), (Kind::Box, Some(RAISED)));
    assert_eq!(body.area, Rect::new(8, 3, 12, 4));
    let filled = super::parts::shaded(card, RAISED, theme.shapes.gradient);
    assert_eq!((body.fill, body.fill_to), (filled.fill, filled.fill_to));
}

#[test]
fn drawings_and_tables_stay() {
    let boxes = ["┌────┐   ┌────┐", "│ in ├──>│ out│", "└────┘   └────┘"];
    let table = ["┌────┬────┐", "│ a  │ b  │", "├────┼────┤", "│ 1  │ 2  │", "└────┴────┘"];
    let tree = ["src", "├── a", "│   └── b", "└── c"];
    let open = ["┌──────", "│ text", "└──────"];
    for lines in [&boxes[..], &table, &tree, &open] {
        let w = lines.iter().map(|line| line.chars().count()).max().unwrap() as i32;
        // measured by its text, and in a wider one
        Look::new(w, lines.len() as i32).stays(|c| rows(c, lines));
        Look::pressable(w + 9, lines.len() as i32 + 2).stays(|c| rows(c, lines));
    }
    // a frame in a text, with nothing that sets it apart
    Look::new(30, 5).stays(|c| rows(c, &["see:", "┌──────┐", "│ card │", "└──────┘", "end"]));
    // guides at each step of the indent
    let code = ["│ if a {", "│ │ b();", "│ │ c();", "│ }", "│"];
    Look::new(20, 5).stays(|c| rows(c, &code));
}

#[test]
fn what_lies_over_a_drawing_stays() {
    let (points, marks) = (Points::new(), Marks::new());
    let paint = |drawn: bool| {
        let mut list = Look::new(24, 6).paint(|c| {
            if drawn {
                let camera = Camera { x: 0.0, y: 0.0, zoom: 1.0 };
                c.drawing(c.bounds(), (&points, &marks), camera, Color::DEFAULT);
            }
            let card = Rect::new(4, 1, 12, 4);
            (1..5).for_each(|y| _ = c.text(4, y, "            ", on(RAISED)));
            framed(c, card, &BoxStyle::ROUNDED, TEXT, RAISED);
            c.text(7, 2, "a note", on(RAISED));
        });
        list.retain(|shape| shape.kind != Kind::Drawing);
        list
    };
    assert!(!paint(false).is_empty(), "nothing there to take for something");
    assert_eq!(paint(true), []);
}

#[test]
fn what_a_free_text_stands_on_stays() {
    let paint = |free: bool| {
        let mut list = Look::new(24, 3).paint(|c| {
            c.text(1, 0, "alpha", on(Color::DEFAULT));
            c.text(1, 1, "inbox", on(Color::DEFAULT));
            c.text(9, 1, "    ", on(OTHER));
            match free {
                true => _ = c.free_text([10.4, 1.2], "v2", on(OTHER), Anchor::Start),
                false => _ = c.text(10, 1, "v2", on(OTHER)),
            }
            c.text(1, 2, "gamma", on(Color::DEFAULT));
        });
        list.retain(|shape| shape.kind != Kind::Text);
        list
    };
    assert!(!paint(false).is_empty(), "nothing there to take for something");
    assert_eq!(paint(true), []);
}

#[test]
fn a_rule_from_side_to_side_is_a_line() {
    let line = |x, y, w| (Part::Line(Color::DEFAULT, TEXT), Rect::new(x, y, w, 1), REST);
    let paint = |c: &mut Canvas<'_>, x: i32, w: usize| {
        c.fill(Color::DEFAULT);
        c.text(0, 0, "Recent", on(Color::DEFAULT));
        c.text(x, 1, &"─".repeat(w), on(Color::DEFAULT));
        c.text(0, 2, "file", on(Color::DEFAULT));
    };
    Look::new(20, 3).shows(&[line(0, 1, 20)], |c| paint(c, 0, 20));
    Look::new(20, 3).shows(&[line(2, 1, 16)], |c| paint(c, 2, 16));
    // one under a heading, as wide as that is, is text
    Look::new(20, 3).stays(|c| paint(c, 0, 6));
    Look::new(20, 3).stays(|c| paint(c, 3, 17));
    // with a word in it
    Look::new(20, 1).stays(|c| rows(c, &["────── or ──────────"]));
}

#[test]
fn a_rule_across_a_frame_is_a_line_from_side_to_side() {
    let border = Theme::very_vague().border;
    let whole = Rect::new(0, 0, 16, 5);
    let parts = [
        (Part::Surface(border), whole, REST),
        (Part::Line(Color::DEFAULT, Color::DEFAULT), Rect::new(1, 2, 14, 1), REST),
    ];
    for ends in ["│──────────────│", "├──────────────┤"]
    {
        Look::new(16, 5).shows(&parts, |c| {
            framed(c, whole, &BoxStyle::SINGLE, border, Color::DEFAULT);
            c.text(0, 2, ends, ink(border, Color::DEFAULT));
        });
    }
}

#[test]
fn a_splitter_one_column_wide_is_a_line_with_a_grip() {
    let down = Rect::new(0, 0, 1, 8);
    let ground = Color::DEFAULT;
    let paint = |c: &mut Canvas<'_>| (0..8).for_each(|y| _ = c.text(0, y, "│", on(ground)));
    let mut look = Look::new(1, 8);
    look.shows(&[(Part::Line(ground, TEXT), down, REST)], paint);
    look.flags.captures_mouse = true;
    look.at(0, 3);
    look.shows(&[(Part::Line(ground, TEXT), down, HOVER), (Part::Grip, down, HOVER)], paint);
}

// ---- scrollbars

/// A column of characters down the right side, the track in one ink and the thumb in another.
fn column(c: &mut Canvas<'_>, y: i32, cells: &str, track: Color, thumb: Color) {
    let x = c.size().w - 1;
    for (y, ch) in (y..).zip(cells.chars()) {
        let fg = if ch == '│' { track } else { thumb };
        c.text(x, y, ch.encode_utf8(&mut [0; 4]), ink(fg, Color::DEFAULT));
    }
}

#[test]
fn a_thumb_on_its_track_is_a_scrollbar() {
    let theme = Theme::very_vague();
    // the cells, and the thumb's first row, its rows and the quarters it leaves free
    let cases = [
        ("│⣿⣿│││││", 1, 2, [0, 0]),
        ("│⣶⣿⠉││││", 1, 3, [1, 3]),
        ("││││││⣀⠿", 6, 2, [3, 1]),
        ("███│││││", 0, 3, [0, 0]),
        ("││││││▐▐", 6, 2, [0, 0]),
        ("││┃│││││", 2, 1, [0, 0]),
    ];
    let ground = Color::DEFAULT;
    let held = PartState { pressed: true, ..REST };
    for (cells, y, h, [above, below]) in cases {
        let (from, to) = (y * 16 + above * 4, (y + h) * 16 - below * 4);
        let part = Part::Scrollbar { ground, thumb: ground, from, to };
        // a grey of lines and the accent say what the look's own say, another colour is kept
        for (color, state) in [(theme.dim, REST), (theme.accent, held), (OTHER, REST)] {
            let mut look = Look::new(12, 9);
            let list = look.paint(|c| {
                c.text(0, 0, "a heading", on(Color::DEFAULT));
                c.text(0, 3, "text", on(Color::DEFAULT));
                column(c, 1, cells, theme.faint, color);
            });
            let mut bar = look.named(&[(part, Rect::new(11, 1, 1, 8), state)]);
            let thumb = bar.last_mut().unwrap();
            assert_eq!(thumb.area, Rect::new(15, 3 + y, 1, h), "{cells}");
            assert!(color == OTHER || thumb.fill == color, "{cells}");
            thumb.fill = color;
            assert_eq!(list, bar, "{cells}");
        }
    }
}

#[test]
fn a_thumb_without_a_track_is_one_in_a_column_that_is_free_otherwise() {
    let theme = Theme::very_vague();
    let paint = |cells: &'static str, fg: Color| {
        move |c: &mut Canvas<'_>| {
            c.text(0, 2, "text", on(Color::DEFAULT));
            column(c, 0, cells, theme.faint, fg);
        }
    };
    let mut look = Look::new(12, 6);
    for cells in ["  ▐▐  ", "┃┃    ", "   ⣶⣿⠛"] {
        let list = look.paint(paint(cells, theme.accent));
        let [thumb] = list[..] else { panic!("{cells}: {list:?}") };
        assert!(thumb.kind == Kind::Box && thumb.every, "{cells}: {thumb:?}");
        let cut = if cells.contains('⣶') { [4, 8] } else { [0, 0] };
        assert_eq!([thumb.inset[1], thumb.inset[3]], cut, "{cells}");
    }
    // one row alone may be the mark of that row, and a colour of its own says something else
    look.stays(paint("  ▐   ", theme.accent));
    look.stays(paint("  ▐▐  ", OTHER));
    // something else in the column, the other half of a ring
    look.stays(paint("x ▐▐  ", theme.accent));
    look.stays(|c| {
        paint("  ▐▐  ", theme.accent)(c);
        (2..4).for_each(|y| _ = c.text(0, y, "▌", ink(theme.accent, Color::DEFAULT)));
    });
}

#[test]
fn what_is_like_a_scrollbar_but_is_none_stays() {
    let faint = Theme::very_vague().faint;
    let mut look = Look::new(12, 6);
    // a chart that ends there, a thumb of two pieces, one broken inside, a side of a box
    look.stays(|c| {
        rows(c, &["  ⣀⣤⣶⣿⣿⣿⣿⣿⣿⣿"; 4]);
        column(c, 4, "││", faint, OTHER);
    });
    look.stays(|c| column(c, 0, "│⣿│⣿││", faint, OTHER));
    look.stays(|c| column(c, 0, "│⣿⣤⣿││", faint, OTHER));
    look.stays(|c| column(c, 0, "┐│██│┘", faint, OTHER));
    // braille that no thumb has, and a part in another colour
    look.stays(|c| column(c, 0, "│⢸⢸│││", faint, OTHER));
    look.stays(|c| {
        column(c, 0, "│⣿⣿│││", faint, OTHER);
        c.text(11, 1, "⣿", ink(RAISED, Color::DEFAULT));
    });
}

// ---- tick boxes

#[test]
fn a_tick_box_before_the_text_of_what_is_clicked_is_drawn() {
    let cases = [
        ("☐", 1, Sign::Check(false)),
        ("☑", 1, Sign::Check(true)),
        ("[ ]", 3, Sign::Check(false)),
        ("[x]", 3, Sign::Check(true)),
        ("( )", 3, Sign::Radio(false)),
        ("(•)", 3, Sign::Radio(true)),
    ];
    let mark = |sign, area| (Part::Mark { sign, ink: TEXT, ground: Color::DEFAULT }, area, REST);
    let drawn = |mut look: Look, text: &str, parts: &[(Part, Rect, PartState)]| {
        let mut list = look
            .paint(|c| (0..c.size().h).for_each(|y| _ = c.text(0, y, text, on(Color::DEFAULT))));
        for shape in &mut list {
            assert_eq!(shape.every, shape.kind == Kind::Box, "{text}: {shape:?}");
            shape.every = false;
        }
        assert_eq!(list, look.named(parts), "{text}");
    };
    for (glyph, w, sign) in cases {
        let text = format!("{glyph} remember");
        drawn(Look::pressable(16, 1), &text, &[mark(sign, Rect::new(0, 0, w, 1))]);
        let mut list = Look::pressable(16, 2);
        list.element = |at| at.y as u64;
        let both = [0, 1].map(|y| mark(sign, Rect::new(2, y, w, 1)));
        drawn(list, &format!("  {text}"), &both);
    }
}

#[test]
fn a_tick_box_is_found_behind_the_bar_and_the_chevron_of_its_row() {
    let accent = Theme::very_vague().accent;
    let mut look = Look::pressable(20, 3);
    look.element = |at| at.y as u64;
    let list = look.paint(|c| {
        rows(c, &["  ☐ one", "  ▾ ☐ two", "  ☐ three"]);
        c.text(0, 0, "▌", ink(accent, Color::DEFAULT));
    });
    let boxes: Vec<i32> =
        list.iter().filter(|s| s.kind == Kind::Box).map(|s| s.area.x - 4).collect();
    let strokes = list.iter().filter(|s| s.kind == Kind::Stroke).count();
    assert_eq!((&boxes[..], strokes), (&[2, 4, 2][..], 2), "{list:?}");
}

#[test]
fn tick_boxes_in_a_text_stay() {
    let text = ["- [ ] buy milk", "☐ call back", "( ) none"];
    Look::new(20, 3).stays(|c| rows(c, &text));
    // it is clicked, but as one whole
    Look::pressable(20, 3).stays(|c| rows(c, &text));
    // typed into
    let mut field = Look::pressable(20, 1);
    field.flags.captures_mouse = true;
    field.stays(|c| rows(c, &["[x] a query"]));
    // no text after it, no blank, something else in it
    for text in ["[x]", "[ ]one", "[a] key", "(x) no", "[] none", "[ x] none"] {
        Look::pressable(20, 1).stays(|c| rows(c, &[text]));
    }
}

// ---- lists

fn list_of(c: &mut Canvas<'_>, grounds: &[(i32, Color)]) {
    for (y, name) in ["one", "two", "three", "four", "five"].into_iter().enumerate() {
        let y = y as i32;
        let bg = grounds.iter().find(|(row, _)| *row == y).map_or(Color::DEFAULT, |on| on.1);
        c.text(0, y, &" ".repeat(20), on(bg));
        c.text(2, y, name, on(bg));
    }
}

fn row(y: i32) -> Rect {
    Rect::new(0, y, 20, 1)
}

#[test]
fn a_row_with_the_bar_of_the_current_one_is_it() {
    let accent = Theme::very_vague().accent;
    Look::new(20, 5).shows(&[(Part::Row(RAISED), row(2), CURRENT)], |c| {
        list_of(c, &[(2, RAISED)]);
        c.text(0, 2, "▌", ink(accent, RAISED));
    });
    // a quote has the bar in front of each of its lines
    Look::new(20, 5).stays(|c| {
        list_of(c, &[(2, RAISED)]);
        (1..4).for_each(|y| _ = c.text(0, y, "▌", ink(accent, RAISED)));
    });
}

#[test]
fn a_row_that_clicks_as_one_is_hovered_or_current() {
    let mut look = Look::pressable(20, 5);
    look.element = |at| at.y as u64 + 1;
    let paint = |c: &mut Canvas<'_>| list_of(c, &[(1, RAISED), (3, OTHER)]);
    look.at(5, 3)
        .shows(&[(Part::Row(RAISED), row(1), CURRENT), (Part::Row(OTHER), row(3), HOVER)], paint);
    // the current one stays it with the pointer on it
    look.at(5, 1);
    let both = PartState { hover: true, ..CURRENT };
    // and the row that was lit before can fade out
    let left = (Part::Row(Color::DEFAULT), row(3), REST);
    look.shows(&[(Part::Row(RAISED), row(1), both), left], |c| list_of(c, &[(1, RAISED)]));
    // until something is on its ground
    look.shows(&[(Part::Row(RAISED), row(1), both)], |c| {
        list_of(c, &[(1, RAISED)]);
        c.text(0, 3, "  ", on(OTHER));
    });
}

#[test]
fn the_current_row_has_the_looks_mark_where_nothing_else_is() {
    let accent = Theme::very_vague().accent;
    let mut look = Look::pressable(20, 5);
    look.element = |at| at.y as u64;
    let cases = [
        (" ", TEXT, Part::Row(RAISED)),
        ("▎", accent, Part::Row(RAISED)),
        ("▌", accent, Part::Row(RAISED)),
        // a glyph of its own, and a bar that says something with its colour
        ("•", TEXT, Part::BareRow(RAISED)),
        ("▎", OTHER, Part::BareRow(RAISED)),
    ];
    for (first, fg, part) in cases {
        look.shows(&[(part, row(2), CURRENT)], |c| {
            list_of(c, &[(2, RAISED)]);
            c.text(0, 2, first, ink(fg, RAISED));
        });
    }
}

#[test]
fn beside_a_row_with_the_bar_no_other_is_the_current_one() {
    let accent = Theme::very_vague().accent;
    let barred = |c: &mut Canvas<'_>| {
        list_of(c, &[(1, RAISED), (3, OTHER)]);
        c.text(0, 1, "▌", ink(accent, RAISED));
    };
    let current = (Part::Row(RAISED), row(1), CURRENT);
    let mut look = Look::pressable(20, 5);
    look.element = |at| at.y as u64;
    look.shows(&[current], barred);
    // also where the other was the current one before there was a bar
    look.shows(&[(Part::Row(OTHER), row(3), CURRENT)], |c| list_of(c, &[(3, OTHER)]));
    look.shows(&[current], barred);
    look.at(5, 3).shows(&[current, (Part::Row(OTHER), row(3), HOVER)], barred);
}

#[test]
fn a_plus_and_a_cross_are_signs_on_a_button_and_text_in_a_row() {
    let named = |sign, x| {
        let ink = Color::rgb(220, 220, 230);
        (Part::Mark { sign, ink, ground: RAISED }, Rect::new(x, 0, 1, 1), REST)
    };
    let whole = (button(RAISED), Rect::new(0, 0, 10, 1), REST);
    for (text, sign, x) in [("+ note", Sign::Plus, 2), ("note ×", Sign::Close, 7)] {
        Look::pressable(10, 1).shows(&[whole, named(sign, x)], |c| {
            c.fill(RAISED);
            c.text(2, 0, text, on(RAISED));
        });
    }
    let mut look = Look::pressable(20, 5);
    look.element = |at| at.y as u64;
    look.stays(|c| rows(c, &["+ let a = 2;", "× 3 of them", "⌕ needle", "", "  text"]));
    look.stays(|c| rows(c, &["⚙ inbox", "↑ a page up", "→ next", "↵ send", "  text"]));
}

#[test]
fn a_row_goes_on_behind_the_count_and_the_switch_on_it() {
    let mut look = Look::pressable(30, 5);
    look.element = |at| at.y as u64;
    let parts = [
        (Part::Row(RAISED), Rect::new(0, 2, 30, 1), CURRENT),
        (switch(OTHER, false), Rect::new(23, 2, 5, 1), REST),
        (COUNT, Rect::new(12, 2, 4, 1), REST),
    ];
    look.shows(&parts, |c| {
        rows(c, &["", " inbox", "", " sent"]);
        c.text(0, 2, " drafts                       ", on(RAISED));
        c.text(12, 2, " 12 ", on(OTHER));
        c.text(23, 2, " ●   ", on(OTHER));
    });
}

#[test]
fn a_row_lit_as_the_library_does_it_is_hovered() {
    let mut look = Look::pressable(20, 5);
    let lit = lit(&look.theme, Color::DEFAULT);
    look.at(5, 3).shows(&[(Part::Row(lit), row(3), HOVER)], |c| list_of(c, &[(3, lit)]));
}

#[test]
fn a_ground_that_goes_with_the_pointer_makes_it_a_list() {
    let mut look = Look::new(20, 5);
    look.at(5, 1).stays(|c| list_of(c, &[(1, RAISED)]));
    look.at(5, 2).shows(&[(Part::Row(RAISED), row(2), HOVER)], |c| list_of(c, &[(2, RAISED)]));
    // from then on without the pointer too
    (look.pointer, look.state.hover) = (None, false);
    let left = (Part::Row(Color::DEFAULT), row(2), REST);
    look.shows(&[(Part::Row(RAISED), row(4), CURRENT), left], |c| list_of(c, &[(4, RAISED)]));
}

#[test]
fn a_ground_that_a_press_or_a_key_moved_is_no_list() {
    let mut look = Look::new(20, 5);
    look.at(5, 1).stays(|c| list_of(c, &[(1, RAISED)]));
    // an editor's current line follows a press
    look.acts += 1;
    look.at(5, 3).stays(|c| list_of(c, &[(3, RAISED)]));
}

#[test]
fn stripes_and_changed_lines_stay() {
    let accent = Color::rgb(40, 70, 40);
    let mut look = Look::pressable(20, 5);
    look.element = |at| at.y as u64;
    look.stays(|c| list_of(c, &[(1, RAISED), (3, RAISED)]));
    Look::new(20, 5).stays(|c| list_of(c, &[(1, accent), (2, OTHER)]));
    Look::new(20, 5).stays(|c| list_of(c, &[(2, accent)]));
}

// ---- fields

#[test]
fn a_ground_with_a_caret_in_it_is_a_field_and_stays_it() {
    let whole = Rect::new(0, 0, 20, 1);
    let paint = |caret: bool| {
        move |c: &mut Canvas<'_>| {
            c.fill(RAISED);
            c.text(1, 0, "name", on(RAISED));
            if caret {
                c.text(5, 0, " ", on(Color::rgb(250, 250, 250)));
            }
        }
    };
    let mut look = Look::pressable(20, 1);
    look.state = FOCUS;
    look.shows(&[(Part::Field(RAISED), whole, FOCUS)], paint(true));
    // while it blinks, and when the keyboard has gone
    look.shows(&[(Part::Field(RAISED), whole, FOCUS)], paint(false));
    look.state = REST;
    look.shows(&[(Part::Field(RAISED), whole, REST)], paint(false));
}

#[test]
fn a_ground_beside_a_label_with_a_caret_in_it_is_a_field() {
    let mut look = Look::pressable(30, 3);
    look.state = FOCUS;
    look.shows(&[(Part::Field(RAISED), Rect::new(8, 1, 18, 1), FOCUS)], |c| {
        c.text(1, 1, "Name", on(Color::DEFAULT));
        c.text(8, 1, &" ".repeat(18), on(RAISED));
        c.text(9, 1, "qx", on(RAISED));
        c.text(11, 1, " ", on(Color::rgb(250, 250, 250)));
    });
}

/// A label with a ground beside it that `text` begins on, 24 wide.
fn entry(c: &mut Canvas<'_>, y: i32, text: &str) {
    c.text(1, y, "Name", on(PAGE));
    c.text(8, y, &format!(" {text:<23}"), on(RAISED));
}

#[test]
fn a_lone_ground_beside_a_label_is_a_field_before_it_has_a_caret() {
    let mut look = Look::pressable(40, 3);
    let field = Rect::new(8, 1, 24, 1);
    let rest = PartState::default();
    look.shows(&[(Part::Field(RAISED), field, rest)], |c| entry(c, 1, "click and type"));
    // with the keyboard it has a caret, or is no field
    let focus = PartState { focus: true, ..rest };
    let mut look = Look::pressable(40, 3);
    look.state.focus = true;
    look.stays(|c| entry(c, 1, "click and type"));
    look.shows(&[(Part::Field(RAISED), field, focus)], |c| {
        entry(c, 1, "Ann");
        c.text(12, 1, " ", on(TEXT));
    });
}

#[test]
fn a_field_keeps_a_ground_that_says_something() {
    let field = |y| Rect::new(8, y, 18, 1);
    let form = |grounds: [Color; 2]| {
        move |c: &mut Canvas<'_>| {
            for (y, ground) in [1, 3].into_iter().zip(grounds) {
                c.text(1, y, "Name", on(PAGE));
                c.text(8, y, &" ".repeat(18), on(ground));
            }
            c.text(9, 1, " ", on(TEXT));
        }
    };
    let look = || {
        let mut look = Look::pressable(30, 5);
        look.state = FOCUS;
        look
    };
    // what is wrong is red
    let parts = [(Part::Field(OTHER), field(1), FOCUS), (Part::Field(RAISED), field(3), REST)];
    look().shows(&parts, form([OTHER, RAISED]));
    // of two greys at rest, one may be that of a field that takes nothing
    let mut look = look();
    look.shows(
        &[(Part::Field(RAISED), field(1), FOCUS), (Part::Field(RAISED), field(3), REST)],
        form([RAISED; 2]),
    );
    look.state = REST;
    let fills = |list: &[Shape]| -> Vec<Color> {
        list.iter().filter(|s| s.kind == Kind::Box).map(|s| s.fill).collect()
    };
    let same = fills(&look.paint(form([RAISED; 2])));
    assert_eq!(same[0], same[1]);
    let other = Color::rgb(44, 44, 50);
    let apart = fills(&look.paint(form([RAISED, other])));
    assert!(apart[0] != apart[1] && !apart.contains(&same[0]), "{apart:?}");
}

#[test]
fn a_ground_beside_a_label_is_not_always_a_field() {
    // of what takes no keyboard
    Look::new(40, 3).stays(|c| entry(c, 1, "running"));
    // filled to its end, or with its text at the right
    Look::pressable(40, 3).stays(|c| entry(c, 1, "a value that is so"));
    Look::pressable(40, 3).stays(|c| entry(c, 1, "                 1 204"));
    // a cell of a table that is picked out: others are above, below and beside it
    for (x, y) in [(8, 0), (8, 2), (34, 1)] {
        Look::pressable(40, 3).stays(|c| {
            entry(c, 1, "main.rs");
            c.text(x, y, "12 kB", on(PAGE));
        });
    }
    // a bar that grows, with how far it is
    Look::pressable(40, 3).stays(|c| {
        entry(c, 1, "          40 %");
        c.text(8, 1, "       ", on(OTHER));
    });
    let mut look = Look::pressable(40, 3);
    look.selects = true;
    look.stays(|c| entry(c, 1, "selected"));
}

#[test]
fn an_editors_current_line_is_no_field() {
    let mut look = Look::pressable(30, 5);
    look.state = FOCUS;
    look.flags.captures_mouse = true;
    look.stays(|c| {
        for y in 0..5 {
            c.text(1, y, &format!("{}", y + 1), on(Color::DEFAULT));
            let bg = if y == 2 { RAISED } else { Color::DEFAULT };
            c.text(4, y, &" ".repeat(26), on(bg));
            c.text(4, y, "let a = 1;", on(bg));
        }
        c.text(14, 2, " ", on(Color::rgb(250, 250, 250)));
    });
}

// ---- in general

#[test]
fn a_part_the_widget_names_wins() {
    let whole = Rect::new(0, 0, 8, 1);
    Look::pressable(8, 1).shows(&[(Part::Badge(RAISED), whole, REST)], |c| {
        c.fill(RAISED);
        c.text(2, 0, "Save", on(RAISED));
        c.part(Part::Badge(RAISED), whole, REST);
    });
}

#[test]
fn a_widget_cut_off_by_what_is_around_it_is_measured_by_its_whole() {
    let mut look = Look::new(20, 5);
    look.rect.x = -6;
    let border = look.theme.border;
    // its left side can't be seen, so nothing says that the frame is closed
    look.stays(|c| framed(c, Rect::new(0, 0, 20, 5), &BoxStyle::SINGLE, border, Color::DEFAULT));
}

#[test]
fn painting_again_needs_no_more_room_than_the_first_times() {
    let mut look = Look::pressable(40, 9);
    (look.state.focus, look.element) = (true, |at: Point| at.y as u64);
    let mut rooms = Vec::new();
    for at in 0..12 {
        look.acts += 1;
        look.at(3, 1 + at % 5);
        let found = look.paint(|c| {
            framed(c, Rect::new(0, 0, 40, 9), &STYLES[1], Color::rgb(90, 90, 90), PAGE);
            c.text(1, 1 + at % 5, &" ".repeat(38), ink(Color::DEFAULT, RAISED));
            c.text(4, 7, "      ", ink(Color::DEFAULT, RAISED));
            c.text(5, 7, " ", ink(Color::DEFAULT, OTHER));
            c.text(20, 7, " tag ", ink(Color::DEFAULT, OTHER));
        });
        assert!(found.len() > 5, "{found:?}");
        let Scratch { runs, rows, blocks, joined, corners, frames, bands, places, line } =
            &look.scratch;
        let kept = look.memory.as_ref().map_or(0, |memory| memory.places.capacity());
        rooms.push([
            runs.capacity(),
            rows.capacity(),
            blocks.capacity(),
            joined.capacity(),
            corners.capacity(),
            frames.capacity(),
            bands.capacity(),
            // the two change places with one another
            places.capacity().min(kept),
            places.capacity().max(kept),
            line.capacity(),
        ]);
    }
    assert!(rooms[3..].iter().all(|room| *room == rooms[2]), "{rooms:?}");
}

#[test]
fn whatever_the_cells_hold_nothing_breaks_and_nothing_is_laid_outside() {
    const SIGNS: [&str; 30] = [
        "●", "○", " ", " ", " ", " ", " ", "a", "b", "漢", "─", "─", "│", "│", "┌", "┐", "└", "┘",
        "╭", "╮", "╰", "╯", "├", "┤", "▌", "▐", "▾", "▏", "█", "⣿",
    ];
    let theme = Theme::very_vague();
    let grounds = [Color::DEFAULT, Color::DEFAULT, PAGE, RAISED, OTHER, theme.accent];
    let mut seed = 7u64;
    let mut below = |n: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((seed >> 33) as usize) % n
    };
    let elements: [fn(Point) -> u64; 3] = [|_| 0, |at| at.y as u64, |at| at.x as u64 / 4];
    let mut found = 0;
    for _ in 0..4000 {
        let mut look = Look::new(below(24) as i32 + 1, below(7) as i32 + 1);
        (look.rect.x, look.rect.y) = (below(20) as i32 - 9, below(12) as i32 - 5);
        if look.rect.intersect(Rect::new(0, 0, look.screen.w, look.screen.h)).is_empty() {
            continue;
        }
        look.flags.clickable = below(2) == 0;
        look.flags.captures_mouse = below(3) == 0;
        look.state.focus = below(2) == 0;
        look.selects = below(4) == 0;
        look.element = elements[below(3)];
        for _ in 0..3 {
            if below(2) == 0 {
                look.at(below(24) as i32, below(7) as i32);
            }
            look.acts += below(2) as u32;
            let (w, h) = (look.rect.w, look.rect.h);
            let list = look.lists(|c| {
                for _ in 0..below(12) {
                    let (x, y) = (below(w as usize) as i32, below(h as usize) as i32);
                    let bg = grounds[below(grounds.len())];
                    let fg = if below(2) == 0 { theme.accent } else { theme.text };
                    let sign = SIGNS[below(SIGNS.len())];
                    let long = below(w as usize + 1);
                    c.text(x, y, &sign.repeat(long), ink(fg, bg));
                }
                if w > 2 && h > 2 && below(3) == 0 {
                    let bg = grounds[below(grounds.len())];
                    framed(c, Rect::new(0, 0, w, h), &STYLES[below(4)], theme.border, bg);
                }
            });
            found += usize::from(!list.is_empty());
        }
    }
    assert!(found > 500, "too little was recognised to say anything: {found}");
}
