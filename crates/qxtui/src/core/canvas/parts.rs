//! The parts the graphical look is made of: a widget names one, where it is and what state it
//! is in, and how it becomes shapes is decided here and nowhere else.

use crate::core::theme::Theme;
use crate::render::{Kind, Shape};
use crate::{Color, Rect};

/// A piece of a widget that the graphical look draws. A colour that comes with one is what its
/// cells are painted with, which only the widget knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// A card or a pane, its line through the middle of the outer cells in this colour.
    Surface(Color),
    /// What floats over the page: a box with a line round it, on a shadow.
    Popup(Color),
    /// The band behind a surface's title, its first row: on a pop-up's ground, or with
    /// [`Color::DEFAULT`] on a panel's.
    TitleBar(Color),
    /// What can be pressed, on this ground.
    Control(Color),
    /// What is typed into, on this ground.
    Field(Color),
    /// A row of a list or menu, on this ground.
    Row(Color),
    /// A rule through the cells along their longer side, on this ground, in this ink where it
    /// is not held: [`Color::DEFAULT`] for the edges' own.
    Line(Color, Color),
    /// The dots in the middle of a rule that can be dragged; with the pointer on it, a pill.
    Grip,
    /// What is dragged along a track.
    Thumb,
    /// A small sign drawn in place of a character.
    Mark { sign: Sign, ink: Color, ground: Color },
    /// A count or a tag on a ground of its own.
    Badge(Color),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    ChevronUp,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    Check(bool),
    Radio(bool),
    Switch(bool),
}

impl Sign {
    /// The sign drawn in place of `mark`, the character the text look has for it.
    pub fn of(mark: &str) -> Option<Self> {
        match mark {
            "▴" => Some(Self::ChevronUp),
            "▾" => Some(Self::ChevronDown),
            "‹" | "◂" => Some(Self::ChevronLeft),
            "›" | "▸" => Some(Self::ChevronRight),
            _ => None,
        }
    }
}

/// How a part is being used just now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PartState {
    pub hover: bool,
    /// The keyboard is here.
    pub focus: bool,
    pub pressed: bool,
    /// The one chosen among its likes.
    pub current: bool,
    pub disabled: bool,
}

/// Shadows of parts that stand on the page, told from a pop-up's by having a colour.
const SHADE: Color = Color::rgb(0, 0, 0);
const HALF: u8 = 8;

/// `from` taken `by` of the way to `to`, where both are colours that can be mixed.
fn toward(from: Color, to: Color, by: f32) -> Color {
    if from.is_rgb() && to.is_rgb() { from.mix(to, by) } else { from }
}

/// A box of `ground`, or with no fill on the terminal's own.
fn filled(area: Rect, ground: Color) -> Shape {
    let fill_alpha = if ground.is_default() { 0 } else { 255 };
    Shape { area, fill: ground, fill_alpha, ..Shape::default() }
}

/// A box of `ground` that is lighter at its top, by `by` as [`Color::lifted`] counts. A light
/// one has no room above it, so there it is the bottom that is darker.
fn shaded(area: Rect, ground: Color, by: u8) -> Shape {
    let other = ground.lifted(by);
    let (fill, fill_to) = match () {
        () if other == ground => (ground, None),
        () if ground.luma() < 128 => (other, Some(ground)),
        () => (ground, Some(other)),
    };
    Shape { fill, fill_to, ..filled(area, ground) }
}

fn lined(mut shape: Shape, color: Color, width: u8) -> Shape {
    (shape.line, shape.line_width, shape.line_alpha) = (color, width, 255);
    shape
}

fn cast(area: Rect, radius: u8, theme: &Theme, color: Color, strength: u8) -> Shape {
    // on a light ground a shadow as strong as on a dark one is a grey band
    let dark_ink = !theme.text.is_default() && theme.text.to_rgb().luma() < 128;
    let shade = color == SHADE || color.is_default();
    let strength = if dark_ink && shade { strength / 3 } else { strength };
    let (kind, blur) = (Kind::Shadow, theme.shapes.shadow_blur);
    Shape { kind, area, radius, blur, strength, fill: color, ..Shape::default() }
}

/// The colour of the edges' lines: the theme's, or off the terminal's own ground where the
/// theme leaves panels on that and the terminal has said what it looks like.
pub(crate) fn edge(theme: &Theme, terminal: Color) -> Color {
    let derived = theme.panel_bg.is_default() && terminal.is_rgb();
    let own = || if derived { terminal.lifted(theme.shapes.lift.edge) } else { theme.border };
    theme.shapes.edge.unwrap_or_else(own)
}

/// What a pop-up's ground is shown as, where the theme leaves panels on the terminal's own
/// ground and the terminal has said what that looks like: off that, as the panels are, so that
/// a near black of another hue does not lie on the page.
pub(crate) fn popup_ground(theme: &Theme, terminal: Color) -> Option<(Color, Color)> {
    let own = theme.panel_bg.is_default() && terminal.is_rgb();
    own.then(|| (theme.overlay_ground(), terminal.lifted(theme.shapes.lift.popup)))
}

/// Appends the shapes of `part` at `area`, lowest first.
pub(crate) fn shapes(
    part: Part,
    area: Rect,
    state: PartState,
    theme: &Theme,
    terminal: Color,
    mut push: impl FnMut(Shape),
) {
    let look = &theme.shapes;
    let lift = &look.lift;
    // a theme that leaves panels on the terminal's own ground has them a little off what that
    // looks like, so that they show as panels
    let derived = theme.panel_bg.is_default() && terminal.is_rgb();
    let panel = if derived { terminal.lifted(lift.panel) } else { theme.panel_bg };
    let edge = edge(theme, terminal);
    // what a part on the panel's ground takes its colours from
    let base = if panel.is_default() { theme.overlay_ground() } else { panel };
    let popup = popup_ground(theme, terminal);
    let popped = |ground| popup.is_some_and(|(own, _)| ground == own);
    let seen = |ground| match popup {
        Some((own, shown)) if ground == own => shown,
        _ => ground,
    };
    // the glow round what the keyboard is at
    let glow = |area, radius| {
        let shadow = cast(area, radius, theme, theme.accent, look.glow);
        Shape { blur: look.glow_blur, ..shadow }
    };
    match part {
        Part::Surface(line) => {
            let radius = look.panel_radius;
            if state.focus {
                push(glow(area, radius));
            }
            let line = if line == theme.border { edge } else { line };
            let mut card = lined(shaded(area, panel, look.gradient), line, look.line_width);
            (card.radius, card.inset) = (radius, [HALF; 4]);
            card.stands = Some(Color::DEFAULT);
            push(card);
        }
        Part::Popup(ground) => {
            let radius = look.popup_radius;
            if look.shadow_strength > 0 {
                push(cast(area, radius, theme, Color::DEFAULT, look.shadow_strength));
            }
            let boxed = shaded(area, seen(ground), look.gradient);
            let mut boxed = lined(boxed, edge, look.line_width);
            (boxed.radius, boxed.stands) = (radius, Some(ground));
            push(boxed);
        }
        Part::TitleBar(popup) => {
            let on = if popup.is_default() { panel } else { seen(popup) };
            let row = Rect::new(area.x, area.y, area.w, 1);
            let mut band = shaded(row, on.lifted(lift.title), look.bevel);
            // a panel's card lies half a cell in, a pop-up's box fills its cells
            (band.radius, band.inset) = match popup.is_default() {
                true => (look.panel_radius, [HALF, 0, HALF, 0]),
                false => (look.popup_radius, [0; 4]),
            };
            band.cut.bottom = true;
            push(band);
        }
        Part::Control(ground) => {
            let radius = look.control_radius;
            // one painted like the panel has to stand out from it all the same
            let behind = if popped(ground) { seen(ground) } else { base };
            let own = if ground.is_default() || ground == theme.panel_bg || popped(ground) {
                look.control.unwrap_or(behind.lifted(lift.control))
            } else {
                ground
            };
            let own = match () {
                () if state.disabled => toward(own, behind, 0.5),
                () if state.pressed => toward(own, SHADE, 0.25),
                () if state.hover => own.lifted(lift.hover),
                () => own,
            };
            if state.focus {
                push(glow(area, radius));
            }
            let raised = !state.pressed && !state.disabled;
            if raised {
                push(cast(area, radius, theme, SHADE, look.shadow_strength));
            }
            let line = if state.focus { theme.accent } else { edge };
            let bevel = if raised { look.bevel } else { 0 };
            let mut body = lined(shaded(area, own, bevel), line, look.line_width);
            (body.radius, body.stands) = (radius, Some(ground));
            push(body);
        }
        Part::Field(ground) => {
            let radius = look.control_radius;
            // sunk into what it is on: darker. One in an overlay has a lighter ground in cells,
            // which can't show it sunk
            let stepped = theme.field != Some(ground) && ground == theme.overlay_field();
            let own = match () {
                () if ground.is_default() => base,
                () if stepped => seen(theme.overlay_ground()),
                () => seen(ground),
            };
            // as deep on a light ground, it would be a dark slab with its text hard to read
            let sink = if own.to_rgb().luma() < 128 { look.sink } else { look.sink / 4 };
            let sunk = toward(own, SHADE, f32::from(sink) / 255.0);
            if state.focus {
                push(glow(area, radius));
            }
            let line = if state.focus { theme.accent } else { edge };
            let mut body = lined(filled(area, sunk), line, look.line_width);
            (body.radius, body.stands) = (radius, Some(ground));
            push(body);
        }
        Part::Row(ground) => {
            let radius = look.control_radius;
            let plain = ground.is_default() || ground == theme.panel_bg || ground == base;
            let plain = plain || popped(ground);
            let base = if popped(ground) { seen(ground) } else { base };
            let fill = match () {
                () if state.current && plain => {
                    toward(base, theme.accent, f32::from(look.tint) / 255.0)
                }
                () if plain && state.hover => base.lifted(lift.hover),
                // the grey a row on the page's own ground is lit with, of no hue of the page's
                () if !panel.is_default() && ground == theme.faint => base.lifted(lift.hover),
                () => seen(ground),
            };
            if state.current {
                push(cast(area, radius, theme, SHADE, look.shadow_strength));
            }
            let mut body = filled(area, fill);
            (body.radius, body.stands) = (radius, Some(ground));
            body.fade = look.fade;
            if state.current {
                let rim = toward(fill, theme.accent, 0.55);
                body = lined(body, rim, look.line_width);
            }
            push(body);
            if state.current {
                // the strip that says which, in the cells' first column
                let accent = if state.disabled { theme.dim } else { theme.accent };
                let strip = Rect::new(area.x, area.y, 1, area.h);
                let mut strip = filled(strip, Color::DEFAULT);
                (strip.fill, strip.fill_alpha, strip.radius) = (accent, 255, 6);
                strip.inset = [5, 4, 8, 4];
                push(strip);
            }
        }
        Part::Line(ground, ink) => {
            let held = state.hover || state.pressed || state.focus;
            let color = match () {
                () if held => theme.accent,
                () if ink.is_default() => edge,
                () => ink,
            };
            let width = look.line_width.saturating_mul(if held { 2 } else { 1 });
            let line = Shape { kind: Kind::Line, area, ..Shape::default() };
            let mut line = lined(line, color, width);
            (line.stands, line.fade) = (Some(ground), look.fade);
            push(line);
        }
        Part::Grip => {
            grip(area, state.hover || state.pressed || state.focus, theme, &mut push);
        }
        Part::Thumb => {
            let color = if state.hover || state.pressed { theme.accent } else { theme.dim };
            let mut thumb = filled(area, color);
            (thumb.radius, thumb.inset) = (look.control_radius, [4, 0, 4, 0]);
            thumb.stands = Some(Color::DEFAULT);
            push(thumb);
        }
        Part::Mark { sign, ink, ground } => mark(sign, area, ink, ground, edge, theme, &mut push),
        Part::Badge(ground) => {
            let mut pill = lined(filled(area, seen(ground)), edge, look.line_width);
            (pill.radius, pill.stands) = (look.control_radius, Some(ground));
            push(pill);
        }
    }
}

/// The dots in the middle of a divider that say it can be dragged, on a pill when it is held.
fn grip(line: Rect, held: bool, theme: &Theme, push: &mut impl FnMut(Shape)) {
    let upright = line.h > line.w;
    let length = if upright { line.h } else { line.w };
    if length < 3 {
        return;
    }
    let area = if upright {
        Rect::new(line.x, line.y + (line.h - 1) / 2, 1, 2)
    } else {
        Rect::new(line.x + (line.w - 3) / 2, line.y, 3, 1)
    };
    if held {
        let mut pill = filled(area, theme.accent);
        pill.inset = if upright { [3, 0, 3, 0] } else { [0, 5, 0, 5] };
        pill.radius = theme.shapes.control_radius;
        push(pill);
    }
    let ink = if held { toward(theme.accent, SHADE, 0.8) } else { theme.dim };
    let dots: [[i16; 2]; 3] =
        if upright { [[8, 11], [8, 16], [8, 21]] } else { [[14, 8], [24, 8], [34, 8]] };
    for [x, y] in dots {
        let dot = Shape { kind: Kind::Stroke, area, ends: [x, y, x, y], ..Shape::default() };
        push(lined(dot, ink, 10));
    }
}

/// A sign in the middle of `area`, a row high, drawn with strokes and small boxes.
fn mark(
    sign: Sign,
    area: Rect,
    ink: Color,
    ground: Color,
    edge: Color,
    theme: &Theme,
    push: &mut impl FnMut(Shape),
) {
    let width = theme.shapes.line_width.saturating_add(2);
    let middle = (area.w.clamp(1, 1024) * 8) as i16;
    let stroke = |[x, y]: [i16; 2], [to_x, to_y]: [i16; 2]| {
        let ends = [middle + x, 8 + y, middle + to_x, 8 + to_y];
        let shape = Shape { kind: Kind::Stroke, area, ends, ..Shape::default() };
        let mut shape = lined(shape, ink, width);
        shape.stands = Some(ground);
        shape
    };
    // a round or square box about a cell wide, centred: what is left over on each side
    let about = |wide: u8, top: u8, fill: Color, line: Color| {
        let spare = (middle - i16::from(wide / 2)).clamp(0, 255) as u8;
        let alpha = if fill.is_default() { 0 } else { 255 };
        let shape = Shape { area, fill, fill_alpha: alpha, ..Shape::default() };
        let mut shape = lined(shape, line, theme.shapes.line_width);
        (shape.inset, shape.stands) = ([spare, top, spare, top], Some(ground));
        shape
    };
    let turned = |on: bool| if on { theme.accent } else { Color::DEFAULT };
    match sign {
        Sign::ChevronDown => {
            for [from, to] in [[[-7, -2], [0, 2]], [[0, 2], [7, -2]]] {
                push(stroke(from, to));
            }
        }
        Sign::ChevronUp => {
            for [from, to] in [[[-7, 2], [0, -2]], [[0, -2], [7, 2]]] {
                push(stroke(from, to));
            }
        }
        Sign::ChevronRight => {
            for [from, to] in [[[-3, -3], [3, 0]], [[3, 0], [-3, 3]]] {
                push(stroke(from, to));
            }
        }
        Sign::ChevronLeft => {
            for [from, to] in [[[3, -3], [-3, 0]], [[-3, 0], [3, 3]]] {
                push(stroke(from, to));
            }
        }
        Sign::Check(on) => {
            let mut boxed = about(20, 3, turned(on), if on { theme.accent } else { ink });
            boxed.radius = 10;
            push(boxed);
            if on {
                for [from, to] in [[[-5, 0], [-2, 2]], [[-2, 2], [6, -2]]] {
                    let mut tick = stroke(from, to);
                    tick.line = toward(theme.accent, SHADE, 0.8);
                    push(tick);
                }
            }
        }
        Sign::Radio(on) => {
            let mut ring = about(20, 3, Color::DEFAULT, if on { theme.accent } else { ink });
            ring.radius = u8::MAX;
            push(ring);
            if on {
                let mut dot = about(8, 6, theme.accent, theme.accent);
                dot.radius = u8::MAX;
                push(dot);
            }
        }
        Sign::Switch(on) => {
            let fill = if on { theme.accent } else { theme.faint };
            let mut track = about(32, 3, fill, edge);
            track.radius = u8::MAX;
            push(track);
            let mut knob = about(12, 5, theme.text, theme.text);
            knob.radius = u8::MAX;
            // to the end it is turned to
            let [left, top, right, bottom] = knob.inset;
            let slide = 8.min(left);
            knob.inset = if on {
                [left + slide, top, right - slide, bottom]
            } else {
                [left - slide, top, right + slide, bottom]
            };
            push(knob);
        }
    }
}
