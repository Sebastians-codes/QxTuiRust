//! The parts the graphical look is made of: a widget names one, where it is and what state it
//! is in, and how it becomes shapes is decided here and nowhere else.

use super::Under;
use super::icons::{self, Drawn};
use crate::core::theme::{Theme, ThemeRole};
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
    /// A button: the one look of everything that is pressed to do something. `ground` is what
    /// its cells are painted with, which says only where it is; the main one of its likes is
    /// filled with the accent.
    Button { ground: Color, main: bool },
    /// Something of an app's own that can be pressed, in the colour of its ground.
    Control(Color),
    /// The one track of a choice between a few, side by side, on this ground.
    Trough(Color),
    /// One choice in such a track, on this ground; the current one is a piece in it.
    Segment(Color),
    /// What is typed into, on this ground.
    Field(Color),
    /// A row of a list or menu, on this ground.
    Row(Color),
    /// A row whose first cell has something of its own, which the mark at the left of the
    /// current one would lie on: as [`Part::Row`] without that.
    BareRow(Color),
    /// A rule through the cells along their longer side, on this ground, in this ink where it
    /// is not held: [`Color::DEFAULT`] for the edges' own.
    Line(Color, Color),
    /// The dots in the middle of a rule that can be dragged; with the pointer on it, a pill.
    Grip,
    /// What is dragged along a track, drawn over the characters on this ground.
    Thumb(Color),
    /// A small sign drawn in the middle of its area, in place of whatever is written there.
    Mark { sign: Sign, ink: Color, ground: Color },
    /// A count or a tag on a ground of its own.
    Badge(Color),
    /// A round chip of this ground off the page, beside or under what is dragged.
    Chip(Color),
    /// A count beside a name, in the hue of what it lies on. It takes the state of its row,
    /// and its area is the digits with a column either side; `tight` where the first of those
    /// is not free.
    /// Where the ground is the count's `own` colour, not a row's, it keeps that colour.
    Count { ground: Color, tight: bool, own: bool },
    /// The arrow of a tree's folder, in the middle of its cell and the blank one after it.
    Folder { open: bool, ink: Color, ground: Color },
    /// The line under a marked folder's arrow. Its area starts where the text look has its
    /// character and ends with the two columns the arrow is in the middle of.
    Guide { ink: Color, ground: Color },
    /// A key of the keyboard: its cells have `ground`, and it lies on `on`.
    Cap { ground: Color, on: Color },
    /// What tabs or the titles of menus stand on, from edge to edge.
    Bar(Color),
    /// One of the tabs on such a bar, on this ground: the current one is raised, with the
    /// accent under it.
    Tab(Color),
    /// What opens a search from a bar: a field sunk into that, on this ground.
    Search(Color),
    /// An upright mark at the left of what it is about, a row or more: a short bar, or for
    /// what is only inside something marked a thin line that goes on in the next row.
    Strip { ink: Color, ground: Color },
    /// A round spot in a light shade of `ink` behind a sign or an icon, while the state says
    /// the pointer is on it or it is the current one.
    Disc { ink: Color, ground: Color },
    /// Dots in a ring, the brightest `turn` of the way round, of 256.
    Spin { turn: u8, ink: Color, ground: Color },
    /// A whole scrollbar on its track, the thumb between two heights in sixteenths of a row
    /// from its top. The cells of the track have `ground` and those of the thumb `thumb`.
    Scrollbar { ground: Color, thumb: Color, from: i32, to: i32 },
    /// A slim rounded track on this ground, filled from the left for `filled` sixteenths of a
    /// column, in place of the characters.
    Meter { ground: Color, empty: Color, fill: Color, filled: i32 },
    /// What [`Part::Column`]s take the place of the characters of, on this ground.
    Plot(Color),
    /// A column from the foot of its cell, `height` sixteenths high.
    Column { ink: Color, height: u8 },
}

impl Part {
    /// The ground of what the widget itself paints, for a part that is a small thing on it.
    /// The others lie on what is there already.
    pub(super) fn lies_on(self) -> Option<Color> {
        match self {
            Self::Mark { sign: Sign::Switch(_), .. } => None,
            Self::Mark { ground, .. }
            | Self::Disc { ground, .. }
            | Self::Strip { ground, .. }
            | Self::Spin { ground, .. }
            | Self::Count { ground, own: false, .. }
            | Self::Folder { ground, .. }
            | Self::Guide { ground, .. }
            | Self::Meter { ground, .. }
            | Self::Plot(ground)
            | Self::TitleBar(ground) => Some(ground),
            Self::Cap { on, .. } => Some(on),
            _ => None,
        }
    }
}

/// Whether a piece of text is a count that has room for its shape, which is narrower than its
/// cells: digits with a blank either side.
pub(super) fn is_count(mut text: impl DoubleEndedIterator<Item = char>) -> bool {
    let room = text.next() == Some(' ') && text.next_back() == Some(' ');
    let mut digits = text.skip_while(|&c| c == ' ').peekable();
    let some = digits.peek().is_some_and(char::is_ascii_digit);
    while digits.next_if(char::is_ascii_digit).is_some() {}
    room && some && digits.all(|c| c == ' ')
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    ChevronUp,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    Close,
    Plus,
    Minus,
    Search,
    /// A box of which one half is filled: the panel on that side.
    HalfLeft,
    HalfRight,
    HalfBottom,
    /// The box with a line down its middle: two halves side by side.
    Halves,
    /// How a list is shown: as boxes beside each other, or row after row.
    Grid,
    List,
    /// It went well, and it didn't.
    Tick,
    Cross,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    /// Leads elsewhere: a link, or what another program opens.
    ArrowUpRight,
    /// The return key's.
    Enter,
    Check(bool),
    Radio(bool),
    /// Unlike the others not a character's stand-in: it takes all of its cells.
    Switch(bool),
    /// The rest are drawn only by a terminal that paints masks, where its cells are 12 pixels
    /// wide or more; elsewhere their character stays.
    Settings,
    Folder,
    File,
    Save,
    Warning,
    Info,
    Error,
    GitBranch,
    Terminal,
    Bell,
    Edit,
    Delete,
    Play,
    Home,
    Picture,
    Film,
    Music,
    /// A box that holds files packed into one.
    Archive,
    /// A file of source code.
    Code,
    /// A page of each kind: a document to look at, and one of plain writing.
    Pdf,
    Text,
    /// What has been fetched, as a folder of downloads.
    Download,
    Drive,
    Usb,
    /// A machine on the network.
    Server,
    /// What was used lately.
    Clock,
}

impl Sign {
    /// The sign drawn in place of `mark`, the character the text look has for it: of those
    /// whose character says other things too, as `▣` or `>`, none.
    pub fn of(mark: &str) -> Option<Self> {
        match mark {
            "▴" => Some(Self::ChevronUp),
            "▾" => Some(Self::ChevronDown),
            "‹" | "◂" => Some(Self::ChevronLeft),
            "›" | "▸" => Some(Self::ChevronRight),
            "×" => Some(Self::Close),
            "+" => Some(Self::Plus),
            "−" => Some(Self::Minus),
            "⌕" => Some(Self::Search),
            "◧" => Some(Self::HalfLeft),
            "◨" => Some(Self::HalfRight),
            "⬓" => Some(Self::HalfBottom),
            "◫" => Some(Self::Halves),
            "✓" => Some(Self::Tick),
            "✗" => Some(Self::Cross),
            "↑" => Some(Self::ArrowUp),
            "↓" => Some(Self::ArrowDown),
            "←" => Some(Self::ArrowLeft),
            "→" => Some(Self::ArrowRight),
            "↗" => Some(Self::ArrowUpRight),
            "↵" => Some(Self::Enter),
            "⚙" => Some(Self::Settings),
            "⚠" => Some(Self::Warning),
            "ℹ" => Some(Self::Info),
            "⊗" => Some(Self::Error),
            "⎇" => Some(Self::GitBranch),
            "✎" => Some(Self::Edit),
            "▶" => Some(Self::Play),
            "⌂" => Some(Self::Home),
            "♪" => Some(Self::Music),
            _ => None,
        }
    }

    /// Whether it is drawn at all where masks are painted in cells of the size `masks`.
    pub(super) fn is_drawn(self, masks: Option<(u16, u16)>) -> bool {
        use Sign::*;
        !matches!(
            self,
            Settings
                | Folder
                | File
                | Save
                | Warning
                | Info
                | Error
                | GitBranch
                | Terminal
                | Bell
                | Edit
                | Delete
                | Play
                | Home
                | Picture
                | Film
                | Music
                | Archive
                | Code
                | Pdf
                | Text
                | Download
                | Drive
                | Usb
                | Server
                | Clock
        ) || masks.is_some_and(icons::fit)
    }

    /// Whether it stands for a key.
    pub(super) fn is_key(self) -> bool {
        use Sign::{ArrowDown, ArrowLeft, ArrowRight, ArrowUp, Enter};
        matches!(self, ArrowUp | ArrowDown | ArrowLeft | ArrowRight | Enter)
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
/// A switch's knob: the light one on a track it shows on, the dark one on a light track.
const KNOB: Color = Color::rgb(246, 246, 248);
const DARK_KNOB: Color = Color::rgb(64, 64, 72);

/// The cells' colour a widget in the text look gives what the keys act on, over `ground`: a
/// [`Part::Row`] that is current knows it and takes its own light tint there.
pub(crate) fn chosen_ground(ground: Color, accent: Color) -> Color {
    ground.faded(accent, 0.16)
}

/// The greys a widget in the text look lights cells with: the entry under the pointer, what a
/// control stands on, and that under the pointer. A [`Part::Row`] on one takes its own colour
/// from the page's ground instead, which keeps the page's hue.
pub(crate) const HOVER_GREY: f32 = 0.06;
pub(crate) const TRACK_GREY: f32 = 0.16;
pub(crate) const LIT_GREY: f32 = 0.30;

/// `ground` taken `by` of the way to white where it is dark, else to black.
pub(crate) fn grey_on(ground: Color, by: f32) -> Color {
    let dark = ground.to_rgb().luma() < 128;
    let away = if dark { Color::rgb(255, 255, 255) } else { Color::rgb(0, 0, 0) };
    ground.faded(away, by)
}

/// `from` taken `by` of the way to `to`, in 24 bits also between colours of the palette: a shape
/// need not have a colour cells could. The terminal's own on either side leaves it as it is.
fn toward(from: Color, to: Color, by: f32) -> Color {
    if from.is_default() || to.is_default() { from } else { from.to_rgb().mix(to.to_rgb(), by) }
}

/// What a pressable thing of `own` has under the pointer: lifted as the look says, and further
/// where that would not be seen, as on a saturated accent.
fn hovered(own: Color, by: u8) -> Color {
    const SEEN: u8 = 10;
    let apart = |a: Color, b: Color| {
        let (a, b) = (a.to_rgb(), b.to_rgb());
        a.r().abs_diff(b.r()).max(a.g().abs_diff(b.g())).max(a.b().abs_diff(b.b()))
    };
    let seen = |lit: &Color| apart(*lit, own) >= SEEN;
    let steps = [1, 2, 4, 8].map(|times| own.lifted(by.saturating_mul(times)));
    steps.into_iter().find(seen).unwrap_or(steps[3])
}

/// A box of `ground`, or with no fill on the terminal's own.
fn filled(area: Rect, ground: Color) -> Shape {
    let fill_alpha = if ground.is_default() { 0 } else { 255 };
    Shape { area, fill: ground, fill_alpha, ..Shape::default() }
}

/// A box of `ground` that is lighter at its top, by `by` as [`Color::lifted`] counts. A light
/// one has no room above it, so there it is the bottom that is darker.
pub(super) fn shaded(area: Rect, ground: Color, by: u8) -> Shape {
    let other = ground.lifted(by);
    let (fill, fill_to) = match () {
        () if other.to_rgb() == ground.to_rgb() => (ground, None),
        () if ground.to_rgb().luma() < 128 => (other, Some(ground)),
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

/// Appends the shapes of `part` at `area` for the terminal that `under` tells of. Where that
/// lets glide what changes its place, the mark of the current one of several and the knob of a
/// switch are there once, over what each of them has at rest, and go from place to place. `row`
/// is the one it is known by, as [`Under::row_of`] has it.
///
/// A sign is a mask where the terminal paints those: what else would be drawn stands by, for
/// when its cells say something else.
pub(super) fn lay(
    part: Part,
    (area, row): (Rect, i32),
    state: PartState,
    theme: &Theme,
    under: Under,
    mut push: impl FnMut(Shape),
) {
    let icon = under.masks.and_then(|cell| icon(part, area, theme, cell));
    let Some(icon) = icon else { return drawn(part, (area, row), state, theme, under, push) };
    drawn(part, (area, row), state, theme, under, |shape| push(Shape { spare: true, ..shape }));
    push(icon);
}

/// The mask of `part`, if it is a sign that is drawn for cells as large as `cell`.
fn icon(part: Part, area: Rect, theme: &Theme, cell: (u16, u16)) -> Option<Shape> {
    let (drawn, fill) = match part {
        // its strokes fill the room it has, and its knob glides
        Part::Mark { sign: Sign::Switch(_), .. } => return None,
        Part::Mark { sign, ink, .. } => {
            let on = matches!(sign, Sign::Check(true) | Sign::Radio(true));
            (Drawn::Sign(sign), if on { theme.accent } else { ink })
        }
        Part::Folder { open, ink, .. } => {
            let sign = if open { Sign::ChevronDown } else { Sign::ChevronRight };
            (Drawn::Sign(sign), ink)
        }
        // to the nearest of its ten steps
        Part::Spin { turn, ink, .. } => {
            (Drawn::Ring(((u16::from(turn) * 10 + 128) / 256 % 10) as u8), ink)
        }
        _ => return None,
    };
    // halfway between a row's left edge and the name, as where it is drawn
    let by = if matches!(part, Part::Folder { .. }) { cell.0 / 8 } else { 0 };
    Some(Shape { fill, ..icons::shape(drawn, (area, by), cell)? })
}

/// [`lay`] without masks.
fn drawn(
    part: Part,
    (area, row): (Rect, i32),
    state: PartState,
    theme: &Theme,
    under: Under,
    mut push: impl FnMut(Shape),
) {
    let terminal = under.terminal;
    // it is known again by what stays as it goes: the columns of its list, the row of its tabs,
    // the track it is on
    let (mark, a, b) = match part {
        Part::Row(_) | Part::BareRow(_) => (0, area.x, area.w),
        Part::Tab(_) => (1, row, 0),
        Part::Mark { sign: Sign::Switch(_), .. } => (2, area.x, row),
        _ => return shapes(part, area, state, theme, terminal, push),
    };
    if !under.glides {
        return shapes(part, area, state, theme, terminal, push);
    }
    let place = a.wrapping_mul(31).wrapping_add(b) as u16 & 0x3FF;
    let (mut nth, mut rested) = (0, false);
    shapes(part, area, state, theme, terminal, |mut shape| {
        let shown = match shape.kind {
            Kind::Shadow => shape.strength > 0,
            _ => shape.fill_alpha > 0 || shape.line_alpha > 0,
        };
        let holds = shape.stands.is_some();
        // what is only there to fade in
        if !shown && !holds && shape.blocks.is_none() {
            return;
        }
        let glides = if mark == 2 { !holds } else { state.current };
        if glides {
            // the light of the pointer that was on it still goes out
            if holds && !std::mem::replace(&mut rested, true) {
                let (fill_alpha, line_alpha) = (0, 0);
                push(Shape { fill_alpha, line_alpha, stands: None, ..shape });
            }
            // as long on its way as rows that scroll
            shape.fade = theme.shapes.glide;
            shape.glides = Some(0x8000 | mark << 13 | place << 3 | nth);
            nth += 1;
        }
        push(shape);
    });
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
    // a ground that says nothing of its own, and what is behind it
    let plain = |ground: Color| {
        let page = ground.is_default() || ground == theme.panel_bg || ground == base;
        page || popped(ground)
    };
    let behind = |ground| if popped(ground) { seen(ground) } else { base };
    // the glow round what the keyboard is at
    let glow = |area, radius| {
        let strength = if state.focus { look.glow } else { 0 };
        let shadow = cast(area, radius, theme, theme.accent, strength);
        Shape { blur: look.glow_blur, fade: look.fade, ..shadow }
    };
    // what a row has for a colour, and whether it takes it from what is behind it
    let row_fill = |ground: Color, state: PartState| {
        let tints = [base, theme.overlay_ground()].map(|on| chosen_ground(on, theme.accent));
        let tinted = state.current && tints.contains(&ground);
        let greyed = [base, theme.overlay_ground()].iter().any(|&on| {
            [HOVER_GREY, TRACK_GREY, LIT_GREY].iter().any(|&by| ground == grey_on(on, by))
        });
        let plain = plain(ground) || tinted || greyed;
        // a tint or a grey is over the ground the list is on, as shown
        let mixed = (tinted || greyed) && popup.is_some();
        let base = behind(if mixed { theme.overlay_ground() } else { ground });
        let fill = match () {
            () if state.current && plain => {
                toward(base, theme.accent, f32::from(look.tint) / 255.0)
            }
            () if plain => base.lifted(lift.hover),
            // the grey a row on the page's own ground is lit with, of no hue of the page's
            () if !panel.is_default() && ground == theme.faint => base.lifted(lift.hover),
            // cells of a palette colour are not lit under the pointer
            () if state.hover && !ground.is_rgb() => seen(ground).lifted(lift.hover),
            () => seen(ground),
        };
        (fill, plain)
    };
    match part {
        Part::Surface(line) => {
            let radius = look.panel_radius;
            push(glow(area, radius));
            let line = if line == theme.border { edge } else { line };
            let mut card = lined(shaded(area, panel, look.gradient), line, look.line_width);
            (card.radius, card.inset) = (radius, [HALF; 4]);
            (card.stands, card.fade) = (Some(Color::DEFAULT), look.fade);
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
            // and either's line stays in sight round it
            (band.radius, band.inset) = match popup.is_default() {
                true => (look.panel_radius, [HALF + 2, 1, HALF + 2, 0]),
                false => (look.popup_radius, [2, 1, 2, 0]),
            };
            band.radius = band.radius.saturating_sub(look.line_width);
            band.cut.bottom = true;
            push(band);
        }
        Part::Button { ground, main } => {
            // one in a pop-up takes its grey from the pop-up, as what is on the page does
            let behind = behind(ground);
            let own = match main {
                true => theme.accent,
                false => look.control.unwrap_or(behind.lifted(lift.control)),
            };
            let line = if main { toward(own, theme.text, 0.25) } else { edge };
            pressable(area, state, theme, (own, behind, line), ground, &mut push);
        }
        Part::Control(ground) => {
            // one painted like the panel has to stand out from it all the same
            let behind = behind(ground);
            let own = if ground.is_default() || ground == theme.panel_bg || popped(ground) {
                look.control.unwrap_or(behind.lifted(lift.control))
            } else {
                ground
            };
            pressable(area, state, theme, (own, behind, edge), ground, &mut push);
        }
        Part::Trough(ground) => {
            // the colour of a button at rest, so that it shows as one piece on any ground
            let own = look.control.unwrap_or(base.lifted(lift.control));
            let mut track = lined(filled(area, own), edge, look.line_width);
            (track.radius, track.stands, track.blocks) = (u8::MAX, Some(ground), Some(ground));
            push(track);
        }
        Part::Segment(ground) => {
            let fill = match () {
                () if state.current && state.hover => hovered(theme.accent, lift.hover),
                () if state.current => theme.accent,
                // to be seen on a track and on a bar alike, it is lifted off the one that is itself
                // further that way: the lighter in a dark theme, the darker in a light one
                () => {
                    let bar = lift.title.saturating_add(look.gradient);
                    let panel = base.lifted(lift.control.max(bar));
                    let luma = |color: Color| color.to_rgb().luma();
                    let lighter = luma(panel) < 128;
                    let further = |own: &Color| (luma(*own) > luma(panel)) == lighter;
                    hovered(look.control.filter(further).unwrap_or(panel), lift.hover)
                }
            };
            let mut piece = filled(area, fill);
            piece.fill_alpha = if state.current || state.hover { 255 } else { 0 };
            (piece.radius, piece.inset) = (u8::MAX, [2, 1, 2, 1]);
            (piece.stands, piece.blocks, piece.fade) = (Some(ground), Some(ground), look.fade);
            if state.focus {
                piece = lined(piece, toward(theme.accent, theme.text, 0.5), look.line_width);
            }
            push(piece);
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
            push(glow(area, radius));
            let mut body = field(area, state, theme, (own, edge), ground);
            // a box of several rows stands clear of what ends below it
            if area.h > 1 {
                (body.radius, body.inset) = (look.panel_radius, [0, 0, 0, 1]);
            }
            push(body);
        }
        Part::Search(ground) => {
            push(field(area, state, theme, (base.lifted(lift.title), edge), ground));
        }
        Part::Row(ground) | Part::BareRow(ground) => {
            let radius = look.control_radius;
            let (fill, plain) = row_fill(ground, state);
            let shade = if state.current { look.shadow_strength } else { 0 };
            push(Shape { fade: look.fade, ..cast(area, radius, theme, SHADE, shade) });
            let mut body = filled(area, fill);
            (body.radius, body.stands) = (radius, Some(ground));
            body.fade = look.fade;
            // at rest it lets what it lies on through, a list's sunk box as the page
            let rests = plain || ground == theme.overlay_field();
            if rests && !state.current && !state.hover {
                body.fill_alpha = 0;
            }
            let rim = toward(fill, theme.accent, 0.55);
            body = lined(body, rim, look.line_width);
            body.line_alpha = if state.current { 255 } else { 0 };
            // the strip that says which, in the cells' first column
            let accent = if state.disabled { theme.dim } else { theme.accent };
            push(body);
            let strip = Rect::new(area.x, area.y, 1, area.h);
            let mut strip = filled(strip, Color::DEFAULT);
            (strip.fill, strip.radius, strip.fade) = (accent, 6, look.fade);
            let marked = state.current && !matches!(part, Part::BareRow(_));
            strip.fill_alpha = if marked { 255 } else { 0 };
            strip.inset = [5, 4, 8, 4];
            strip.blocks = state.current.then_some(accent);
            push(strip);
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
        Part::Thumb(ground) => {
            let color = if state.hover || state.pressed { theme.accent } else { theme.dim };
            let mut thumb = filled(area, color);
            (thumb.radius, thumb.inset) = (look.control_radius, [4, 0, 4, 0]);
            (thumb.stands, thumb.every, thumb.fade) = (Some(ground), true, look.fade);
            push(thumb);
        }
        Part::Mark { sign: Sign::Switch(on), ground, .. } => {
            switch(area, on, state, theme, (behind(ground), edge), ground, &mut push);
        }
        Part::Mark { sign, ink, ground } => mark(sign, area, ink, ground, theme, &mut push),
        Part::Badge(ground) => {
            let mut pill = lined(filled(area, seen(ground)), edge, look.line_width);
            (pill.radius, pill.stands) = (look.control_radius, Some(ground));
            push(pill);
        }
        Part::Chip(ground) => {
            if look.shadow_strength > 0 {
                push(cast(area, u8::MAX, theme, Color::DEFAULT, look.shadow_strength));
            }
            let mut pill = filled(area, ground);
            (pill.radius, pill.stands) = (u8::MAX, Some(ground));
            push(pill);
        }
        Part::Count { ground, own: true, .. } => {
            let mut pill = lined(filled(area, seen(ground)), edge, look.line_width);
            (pill.radius, pill.inset) = (look.control_radius, [2, 1, 2, 1]);
            pill.stands = Some(ground);
            push(pill);
        }
        Part::Count { ground, tight, .. } => {
            let (mut under, plain) = row_fill(ground, state);
            // a row at rest shows the page
            if plain && !state.current && !state.hover {
                under = behind(ground);
            }
            let fill = match state.current {
                true if plain => toward(under, theme.accent, 0.14),
                _ => under.lifted(lift.hover.saturating_mul(5) / 2),
            };
            let mut pill = filled(area, fill);
            // as far from the row's end as from its top: a cell is twice as high as wide
            (pill.radius, pill.inset) = (look.control_radius, [if tight { 0 } else { 2 }, 1, 2, 1]);
            (pill.stands, pill.fade) = (Some(ground), look.fade);
            push(pill);
        }
        Part::Folder { open, ink, ground } => {
            let sign = if open { Sign::ChevronDown } else { Sign::ChevronRight };
            // as heavy as the bold name beside it
            let width = look.line_width.saturating_add(4);
            mark(sign, area, ink, ground, theme, &mut |mut shape| {
                shape.line_width = width;
                // halfway between a row's left edge and the name
                (shape.ends[0], shape.ends[2]) = (shape.ends[0] + 2, shape.ends[2] + 2);
                push(shape);
            });
        }
        Part::Cap { ground, on } => {
            let own = match plain(on) {
                true => behind(on).lifted(lift.control.saturating_add(lift.hover)),
                false => ground,
            };
            // the key's front shows below its top
            let mut front = filled(area, toward(own, SHADE, 0.45));
            (front.radius, front.inset, front.stands) = (18, [3, 4, 3, 0], Some(ground));
            push(front);
            let mut top = lined(shaded(area, own, look.bevel), edge, look.line_width);
            (top.radius, top.inset, top.stands) = (18, [3, 1, 3, 2], Some(ground));
            push(top);
        }
        Part::Bar(ground) => {
            let mut bar = shaded(area, base.lifted(lift.title), look.gradient);
            bar.stands = Some(ground);
            push(bar);
            let mut rule = filled(Rect::new(area.x, area.bottom() - 1, area.w, 1), edge);
            rule.inset = [0, 15, 0, 0];
            push(rule);
        }
        Part::Tab(ground) => {
            let raised = lift.title.saturating_add(lift.control);
            let strong = if state.current { lift.hover } else { 0 };
            // one that stands on the accent is pointed out, as where a drag would go
            let own = match ground == theme.accent {
                true => ground,
                false => base.lifted(raised.saturating_add(strong)),
            };
            let shown = if state.current || state.hover { 255 } else { 0 };
            let mut body = lined(shaded(area, own, look.bevel), edge, look.line_width);
            (body.fill_alpha, body.radius, body.inset) = (shown, look.control_radius, [1, 1, 1, 0]);
            body.line_alpha = if state.current { 255 } else { 0 };
            (body.cut.bottom, body.stands, body.fade) = (true, Some(ground), look.fade);
            push(body);
            let mut under = filled(area, theme.accent);
            (under.radius, under.inset, under.fade) = (u8::MAX, [8, 14, 8, 0], look.fade);
            under.fill_alpha = match () {
                () if !state.current => 0,
                () if state.focus => 255,
                () => 170,
            };
            push(under);
        }
        Part::Strip { ink, ground } => {
            let mut strip = filled(area, ink);
            let ends = if area.h > 1 { HALF } else { 4 };
            (strip.radius, strip.inset) = (6, [5, ends, 8, ends]);
            (strip.stands, strip.every, strip.fade) = (Some(ground), true, look.fade);
            push(strip);
        }
        Part::Guide { ink, ground } => {
            // the arrow's middle is between the last two columns, too far from the first
            // for one record's inset
            let line = |area, inset, alpha| {
                let mut line = filled(area, ink);
                (line.fill_alpha, line.inset) = (alpha, inset);
                (line.stands, line.every, line.fade) = (Some(ground), true, look.fade);
                line
            };
            if area.w > 2 {
                push(line(Rect::new(area.x, area.y, 1, area.h), [0; 4], 0));
            }
            let under = Rect::new(area.right() - 2, area.y, 2, area.h);
            push(line(under, [17, 0, 13, 0], 255));
        }
        Part::Disc { ink, ground } => {
            // round: a row is about as high as two columns are wide
            let spare = ((area.w.clamp(2, 1024) - 2) * HALF as i32).min(255) as u8;
            let mut spot = filled(area, ink);
            spot.fill_alpha = if state.hover || state.current { 56 } else { 0 };
            (spot.radius, spot.inset) = (u8::MAX, [spare + 1, 1, spare + 1, 1]);
            (spot.stands, spot.fade) = (Some(ground), look.fade);
            push(spot);
        }
        Part::Spin { turn, ink, ground } => {
            const DOTS: [[i16; 2]; 8] =
                [[8, 5], [12, 6], [14, 8], [12, 10], [8, 11], [4, 10], [2, 8], [4, 6]];
            for (at, [x, y]) in DOTS.into_iter().enumerate() {
                let ends = [x, y, x, y];
                let dot = Shape { kind: Kind::Stroke, area, ends, ..Shape::default() };
                let mut dot = lined(dot, ink, 8);
                // the further behind the head, the paler
                let behind = turn.wrapping_sub(at as u8 * 32);
                dot.line_alpha = (255 - behind).max(40);
                (dot.stands, dot.fade) = (Some(ground), look.fade);
                push(dot);
            }
        }
        Part::Scrollbar { ground, thumb, from, to } => {
            let mut track = filled(area, SHADE);
            let deep = behind(ground).to_rgb().luma() < 128;
            track.fill_alpha = if deep { look.sink } else { look.sink / 4 };
            (track.radius, track.inset) = (u8::MAX, [4, 1, 4, 1]);
            (track.stands, track.every) = (Some(ground), true);
            push(track);
            let (top, end) = (from.div_euclid(16), (to + 15).div_euclid(16));
            // the cells the text look fills with the thumb's colour, from its first whole row
            let first = (from + 15).div_euclid(16);
            let rows =
                |from: i32, to: i32| Rect::new(area.x, area.y + from, area.w, (to - from).max(1));
            let stands = Some(thumb);
            push(Shape { every: true, stands, ..filled(rows(first, end), Color::DEFAULT) });
            let held = state.hover || state.pressed;
            let mut piece = filled(rows(top, end), if held { theme.accent } else { theme.dim });
            let ends = [from - top * 16, end * 16 - to].map(|by| by.clamp(0, 15) as u8);
            (piece.radius, piece.inset) = (u8::MAX, [4, ends[0], 4, ends[1]]);
            piece.fade = look.fade;
            push(piece);
        }
        Part::Meter { ground, empty, fill, filled: sixteenths } => {
            push(Shape { every: true, stands: Some(ground), ..filled(area, Color::DEFAULT) });
            let on = behind(ground);
            // the text look's empty cells are a quarter ink, which on a light ground is pale
            let ink = if fill.is_default() { theme.accent } else { fill };
            let empty = match () {
                () if empty.is_default() => edge,
                // in the fill's own colour the track would look like more of it
                () if on.to_rgb().luma() < 128 && empty != ink => empty,
                () => toward(on, empty, 0.25),
            };
            let pill = |area, color| {
                let mut pill = filled(area, color);
                (pill.radius, pill.inset) = (u8::MAX, [0, 5, 0, 5]);
                pill
            };
            // an empty track in the edges' colour says nothing that could go dim
            let pale = match () {
                () if on.to_rgb().luma() < 128 => theme.faint,
                () => toward(on, theme.faint, 0.25),
            };
            push(Shape { off: (empty != edge).then_some(pale), ..pill(area, empty) });
            if sixteenths > 0 {
                let columns = sixteenths.saturating_add(15) / 16;
                let done = Rect::new(area.x, area.y, columns, 1);
                let mut done = pill(done, ink);
                done.inset[2] = (columns.saturating_mul(16) - sixteenths).clamp(0, 15) as u8;
                done.off = Some(theme.get(ThemeRole::Dim));
                push(done);
            }
        }
        Part::Plot(ground) => {
            push(Shape { every: true, stands: Some(ground), ..filled(area, Color::DEFAULT) });
        }
        Part::Column { ink, height } => {
            let mut column = filled(area, if ink.is_default() { theme.accent } else { ink });
            (column.radius, column.inset) = (8, [2, 16 - height.min(16), 2, 0]);
            column.cut.bottom = true;
            column.off = Some(theme.get(ThemeRole::Dim));
            push(column);
        }
    }
}

/// What is typed into, sunk into `own`: darker.
fn field(
    area: Rect,
    state: PartState,
    theme: &Theme,
    (own, edge): (Color, Color),
    ground: Color,
) -> Shape {
    let look = &theme.shapes;
    // as deep on a light ground, it would be a dark slab with its text hard to read
    let sink = if own.to_rgb().luma() < 128 { look.sink } else { look.sink / 4 };
    let line = match () {
        () if state.focus => theme.accent,
        () if state.hover => edge.lifted(look.lift.hover),
        () => edge,
    };
    let sunk = toward(own, SHADE, f32::from(sink) / 255.0);
    let sunk = if state.hover { sunk.lifted(look.lift.control) } else { sunk };
    let mut body = lined(filled(area, sunk), line, look.line_width);
    (body.radius, body.stands, body.fade) = (look.control_radius, Some(ground), look.fade);
    body
}

/// The body every button and every pressable thing of an app's own has: the light round one the
/// keyboard is at, the shadow one not held down casts, and the box. `own` is its colour at rest,
/// `behind` what it lies on.
fn pressable(
    area: Rect,
    state: PartState,
    theme: &Theme,
    (own, behind, edge): (Color, Color, Color),
    ground: Color,
    push: &mut impl FnMut(Shape),
) {
    let look = &theme.shapes;
    let radius = look.control_radius;
    let own = match () {
        () if state.disabled => toward(own, behind, 0.5),
        () if state.pressed => toward(own, SHADE, 0.25),
        () if state.hover => hovered(own, look.lift.hover),
        () => own,
    };
    let glow = if state.focus { look.glow } else { 0 };
    let glow = cast(area, radius, theme, theme.accent, glow);
    // two side by side don't touch, and what lies round one starts at its line
    let inset = [2, 0, 2, 0];
    push(Shape { blur: look.glow_blur, fade: look.fade, inset, ..glow });
    let raised = !state.pressed && !state.disabled;
    let shade = if raised { look.shadow_strength } else { 0 };
    push(Shape { fade: look.fade, inset, ..cast(area, radius, theme, SHADE, shade) });
    let line = if state.focus { theme.accent } else { edge };
    let bevel = if raised { look.bevel } else { 0 };
    let mut body = lined(shaded(area, own, bevel), line, look.line_width);
    (body.radius, body.fade, body.inset) = (radius, look.fade, inset);
    (body.stands, body.blocks) = (Some(ground), Some(ground));
    push(body);
}

/// A pill with a knob at the end it is turned to. Both ends have a knob and one of them shows,
/// so that turning it fades the one into the other.
fn switch(
    area: Rect,
    on: bool,
    state: PartState,
    theme: &Theme,
    (behind, edge): (Color, Color),
    ground: Color,
    push: &mut impl FnMut(Shape),
) {
    // a knob at each end
    if area.w < 2 {
        return;
    }
    let look = &theme.shapes;
    // clear of the row it is on when that one is lit under the pointer
    let off = behind.lifted(look.lift.control.saturating_add(look.lift.hover.saturating_mul(2)));
    let knob = |track: Color| if track.to_rgb().luma() < 140 { KNOB } else { DARK_KNOB };
    let fill = if on { theme.accent } else { off };
    let fill = if state.hover { hovered(fill, look.lift.hover) } else { fill };
    let mut track = lined(filled(area, fill), edge, look.line_width);
    track.line_alpha = if on { 0 } else { 255 };
    (track.radius, track.inset, track.fade) = (u8::MAX, [0, 2, 0, 2], look.fade);
    (track.stands, track.blocks, track.every) = (Some(ground), Some(ground), true);
    push(track);
    // as far from the track's end as from its top: a cell is twice as high as wide
    let ends = [(false, area.x, [2, 3, 10, 3]), (true, area.right() - 2, [10, 3, 2, 3])];
    for (turned, x, inset) in ends {
        // by its own end's track, so that it keeps its colour as it fades
        let color = knob(if turned { theme.accent } else { off });
        let mut dot = filled(Rect::new(x, area.y, 2, area.h), color);
        dot.fill_alpha = if turned == on { 255 } else { 0 };
        (dot.radius, dot.inset, dot.fade) = (u8::MAX, inset, look.fade);
        push(dot);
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
    let thick = |more: u8, from: [i16; 2], to: [i16; 2]| {
        let line_width = width.saturating_add(more);
        Shape { line_width, ..stroke(from, to) }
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
        Sign::Close => {
            for [from, to] in [[[-4, -2], [4, 2]], [[-4, 2], [4, -2]]] {
                push(stroke(from, to));
            }
        }
        Sign::Plus => {
            for [from, to] in [[[-6, 0], [6, 0]], [[0, -3], [0, 3]]] {
                push(stroke(from, to));
            }
        }
        Sign::Minus => push(stroke([-6, 0], [6, 0])),
        Sign::Search => {
            // the ring a little up and to the left of the middle, for the handle to have room
            let mut ring = about(10, 5, Color::DEFAULT, ink);
            ring.inset[0] = ring.inset[0].saturating_sub(1);
            ring.inset[2] = ring.inset[2].saturating_add(1);
            (ring.inset[3], ring.radius, ring.line_width) = (6, u8::MAX, width);
            push(ring);
            push(stroke([2, 1], [6, 3]));
        }
        Sign::HalfLeft | Sign::HalfRight | Sign::HalfBottom => {
            push(about(16, 4, Color::DEFAULT, ink));
            let mut half = about(16, 4, ink, ink);
            // no stroke is there to take the character's place, and the last shape on a cell
            // says what is left of it
            half.every = true;
            let (side, to) = match sign {
                Sign::HalfLeft => (2, middle),
                Sign::HalfRight => (0, middle),
                _ => (1, 8),
            };
            half.inset[side] = to.clamp(0, 255) as u8;
            push(half);
        }
        Sign::Halves => {
            push(about(16, 4, Color::DEFAULT, ink));
            push(stroke([0, -4], [0, 4]));
        }
        Sign::Grid => {
            for (x, y) in [(-8, 4), (2, 4), (-8, 9), (2, 9)] {
                let mut one = about(16, 4, ink, Color::DEFAULT);
                let side = |spare: i16| spare.clamp(0, 255) as u8;
                one.inset = [side(middle + x), y, side(middle - x - 6), 13 - y];
                one.every = true;
                push(one);
            }
        }
        Sign::List => {
            for y in [-3, 0, 3] {
                push(stroke([-7, y], [-7, y]));
                push(stroke([-3, y], [7, y]));
            }
        }
        Sign::Tick => {
            for [from, to] in [[[-6, 0], [-2, 3]], [[-2, 3], [6, -3]]] {
                push(thick(2, from, to));
            }
        }
        Sign::Cross => {
            for [from, to] in [[[-6, -3], [6, 3]], [[-6, 3], [6, -3]]] {
                push(thick(2, from, to));
            }
        }
        Sign::ArrowUp | Sign::ArrowDown => {
            let up = if sign == Sign::ArrowUp { 1 } else { -1 };
            for [from, to] in [[[0, 4], [0, -4]], [[-5, -1], [0, -4]], [[0, -4], [5, -1]]] {
                push(stroke([from[0], from[1] * up], [to[0], to[1] * up]));
            }
        }
        Sign::ArrowLeft | Sign::ArrowRight => {
            let left = if sign == Sign::ArrowLeft { 1 } else { -1 };
            for [from, to] in [[[7, 0], [-7, 0]], [[-2, -3], [-7, 0]], [[-7, 0], [-2, 3]]] {
                push(stroke([from[0] * left, from[1]], [to[0] * left, to[1]]));
            }
        }
        Sign::ArrowUpRight => {
            for [from, to] in [[[-4, 2], [4, -2]], [[-1, -2], [4, -2]], [[4, -2], [4, 1]]] {
                push(stroke(from, to));
            }
        }
        Sign::Enter => {
            for [from, to] in
                [[[6, -3], [6, 1]], [[6, 1], [-6, 1]], [[-2, -1], [-6, 1]], [[-6, 1], [-2, 3]]]
            {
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
        // a switch is drawn by [`switch`], over all of its cells, and the others are masks alone
        _ => {}
    }
}
