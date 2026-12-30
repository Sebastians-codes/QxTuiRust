//! Named colour roles: widgets say what they paint, never a palette index, so a theme switch
//! recolours the whole app.

pub mod file;
mod json;
mod named;
#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::ops::BitOr;

use crate::color::Color;
use crate::render::key_hints::KeyHintStyle;
use crate::text::syntax::{SyntaxColors, TokenKind};
pub use named::NamedColors;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeRole {
    Border,
    Title,
    Text,
    Dim,
    Faint,
    Accent,
    Success,
    Warning,
    Danger,
    PanelBg,
    /// The background of a text field: [`Theme::field`], or the panel's.
    Field,
    /// The background of a bar, such as a menu's or one of tabs: [`Theme::bar`], or the faint
    /// colour.
    Bar,
}

/// How a list popup marks its current row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RowMark {
    /// Filled with the accent colour, dark text on top.
    #[default]
    Fill,
    /// Accent text and a bar in the first column, for looks that paint no backgrounds.
    Bar,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShadowStyle {
    /// Two columns down the right side and a row along the bottom, darkened by half.
    #[default]
    Block,
    /// An edge half a cell deep, the same over every background.
    Soft,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollbarStyle {
    /// A thin track and a braille thumb that moves in quarter rows. Paints no backgrounds.
    #[default]
    Braille,
    /// A filled gutter and a solid thumb that moves in eighths of a row.
    Solid,
}

/// The marks of checkboxes and radio buttons: which characters look right depends on the font.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlGlyphs {
    pub check_on: Cow<'static, str>,
    pub check_off: Cow<'static, str>,
    pub radio_on: Cow<'static, str>,
    pub radio_off: Cow<'static, str>,
}

impl ControlGlyphs {
    /// In every font.
    pub const CLASSIC: Self = Self::new("[x]", "[ ]", "(•)", "( )");
    /// Geometric shapes, one cell each.
    pub const SHAPES: Self = Self::new("■", "□", "●", "○");

    const fn new(a: &'static str, b: &'static str, c: &'static str, d: &'static str) -> Self {
        Self {
            check_on: Cow::Borrowed(a),
            check_off: Cow::Borrowed(b),
            radio_on: Cow::Borrowed(c),
            radio_off: Cow::Borrowed(d),
        }
    }
}

/// What a control is doing right now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WidgetState(u8);

impl WidgetState {
    pub const NONE: Self = Self(0);
    pub const HOVERED: Self = Self(1);
    pub const FOCUSED: Self = Self(2);
    pub const PRESSED: Self = Self(4);
    pub const DISABLED: Self = Self(8);

    pub const fn from_bits(bits: u8) -> Self {
        Self(bits)
    }

    /// Whether any of `other` holds.
    pub const fn has(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }
}

impl BitOr for WidgetState {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// Text, background and border of a control in one state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControlColors {
    pub fg: Color,
    pub bg: Color,
    pub border: Color,
}

/// A list popup row's colours. `bar`: the caller draws [`Theme::ROW_BAR_GLYPH`] in the accent
/// colour in the row's first column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowColors {
    pub fg: Color,
    pub bg: Color,
    pub bar: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme {
    pub border: Color,
    pub title: Color,
    pub text: Color,
    pub dim: Color,
    pub faint: Color,
    pub accent: Color,
    pub success: Color,
    pub warning: Color,
    pub danger: Color,
    pub panel_bg: Color,
    /// Unset: derived from the roles, see [`Theme::syntax_color`].
    pub syntax: Option<SyntaxColors>,
    pub scrollbar: ScrollbarStyle,
    pub glyphs: ControlGlyphs,
    /// The background of text fields. Unset: the panel's.
    pub field: Option<Color>,
    /// The background of bars: the menu bar, the tabs, and a status line that takes it. Unset:
    /// the faint colour.
    pub bar: Option<Color>,
    /// What an overlay's shadow darkens toward. Unset: black, and cells with the terminal's own
    /// background keep it, since it may be see-through.
    pub shadow: Option<Color>,
    /// What overlays stand on: inside their boxes a default background means this one.
    /// `None`: the panel's, or where that is the terminal's own a solid colour that suits the
    /// text. `Some(Color::DEFAULT)` leaves them see-through.
    pub overlay: Option<Color>,
    pub shadow_style: ShadowStyle,
    pub current_row: RowMark,
    pub key_hints: KeyHintStyle,
    /// Colours set by name: a token kind's ([`TokenKind::role`]), or one of the app's own.
    pub custom: NamedColors,
    /// How the graphical look draws, where the terminal has one.
    pub shapes: ShapeLook,
}

/// The numbers of the graphical look (docs/GRAPHICS.md). Lengths are in quarter pixels, and
/// strengths go to 255.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShapeLook {
    pub control_radius: u8,
    pub panel_radius: u8,
    pub popup_radius: u8,
    pub line_width: u8,
    /// In whole pixels, unlike the other lengths.
    pub shadow_blur: u8,
    pub shadow_strength: u8,
    /// How much lighter than its bottom the top of a panel or a pop-up is, as
    /// [`Color::lifted`] counts.
    pub gradient: u8,
    /// The same for what is a row high: title bars and buttons.
    pub bevel: u8,
    /// How far a field is sunk into what it is on, towards black.
    pub sink: u8,
    /// How much of the accent is in the current row.
    pub tint: u8,
    pub lift: Lift,
    /// The strength of the light around what has the focus, and in whole pixels how far it
    /// reaches. The line round the part says where the focus is; the light only supports it.
    pub glow: u8,
    pub glow_blur: u8,
    /// How long, in milliseconds, what hover leaves takes to fade out; 0: at once.
    pub fade: u16,
    /// How long, in milliseconds, rows that scroll and marks that change their place (the bar of
    /// the current row, the front tab, the knob of a switch) take to glide there; 0: they are
    /// there at once.
    pub glide: u16,
    /// The ground of a raised control. Unset: one that stands out from the panel's.
    pub control: Option<Color>,
    /// The colour of borders. Unset: the theme's.
    pub edge: Option<Color>,
}

/// How far the neutrals of the look stand off what they lie on, as [`Color::lifted`] counts.
/// Text loses contrast by each: with these, plain and dim text on the first theme read no worse
/// anywhere than on the row the text look lights.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lift {
    /// Off the terminal's ground, in a theme that leaves panels on it. One with a panel colour
    /// of its own has that, and its own colours for pop-ups and borders.
    pub panel: u8,
    pub popup: u8,
    pub edge: u8,
    /// Off the panel or the pop-up they are in.
    pub title: u8,
    pub control: u8,
    /// A row under the pointer, and a button there off its own colour.
    pub hover: u8,
}

impl ShapeLook {
    pub const STRONG: ShapeLook = ShapeLook {
        control_radius: 24,
        panel_radius: 44,
        popup_radius: 48,
        line_width: 4,
        shadow_blur: 10,
        shadow_strength: 230,
        gradient: 3,
        bevel: 5,
        sink: 70,
        tint: 14,
        lift: Lift { panel: 1, popup: 3, edge: 38, title: 5, control: 5, hover: 9 },
        glow: 55,
        glow_blur: 6,
        fade: 100,
        glide: 90,
        control: None,
        edge: None,
    };
}

impl Default for ShapeLook {
    fn default() -> Self {
        Self::STRONG
    }
}

const fn p(index: u8) -> Color {
    Color::palette(index)
}

const fn rgb(hex: u32) -> Color {
    Color::rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

impl Theme {
    /// Greys and a few stable accents: terminal themes remap the colour cube at will but leave
    /// greys alone.
    pub const NIGHT: Theme = {
        // purple keywords, blue calls, green strings, orange numbers, teal types
        let mut code =
            SyntaxColors::new([p(141), p(75), p(114), p(215), p(243), p(80), p(176), p(221)], &[]);
        code.operator = Some(p(117));
        code.punctuation = Some(p(247));
        code.doc_comment = Some(p(66));
        code.marker = Some(p(221));
        Theme::new(
            [p(238), p(39), p(250), p(244), p(236), p(45), p(42), p(214), p(196), p(233)],
            Some(code),
        )
    };

    /// Grey only.
    pub const MONO: Theme = {
        let mut code = SyntaxColors::new(
            [p(255), p(253), p(248), p(252), p(242), p(254), p(250), p(252)],
            &[p(255), p(250), p(246)],
        );
        code.operator = Some(p(250));
        code.punctuation = Some(p(245));
        code.doc_comment = Some(p(246));
        code.marker = Some(p(255));
        Theme::new(
            [p(238), p(255), p(250), p(244), p(236), p(252), p(248), p(252), p(255), p(233)],
            Some(code),
        )
    };

    /// Night in exact 24-bit hues, whatever the terminal's palette says.
    pub const NIGHT_RGB: Theme = {
        let mut code = SyntaxColors::new(
            [
                rgb(0xbb9af7),
                rgb(0x7aa2f7),
                rgb(0x9ece6a),
                rgb(0xff9e64),
                rgb(0x6b7394),
                rgb(0x73daca),
                rgb(0xc0a8e8),
                rgb(0xe0af68),
            ],
            &[rgb(0xffc777), rgb(0xbb9af7), rgb(0x7dcfff), rgb(0x9ece6a)],
        );
        code.escape = Some(rgb(0x89ddff));
        code.operator = Some(rgb(0x89ddff));
        code.punctuation = Some(rgb(0x9aa5ce));
        code.doc_comment = Some(rgb(0x6f9a8a));
        code.marker = Some(rgb(0xffc777));
        code.link = Some(rgb(0x7dcfff));
        code.italic_comments = true;
        let mut theme = Theme::new(
            [
                rgb(0x464646),
                rgb(0x00afff),
                rgb(0xdcdcdc),
                rgb(0x969696),
                rgb(0x303030),
                rgb(0x00afff),
                rgb(0x00d75f),
                rgb(0xffaf00),
                rgb(0xff3c3c),
                rgb(0x121212),
            ],
            Some(code),
        );
        theme.field = Some(rgb(0x202020));
        theme
    };

    /// The colorscheme Edi starts in, and the default. Surfaces are the terminal's own, so
    /// overlays have a ground of their own.
    pub fn very_vague() -> Theme {
        let mut code = SyntaxColors::new(
            [
                rgb(0x7c90a0),
                rgb(0xb18d8d),
                rgb(0xcdb097),
                rgb(0xbf9e7c),
                rgb(0x686875),
                rgb(0x9dabaf),
                rgb(0xbdbdc8),
                rgb(0xaeaec2),
            ],
            const {
                &[
                    rgb(0xba7b89),
                    rgb(0xb18d8d),
                    rgb(0xd3b48f),
                    rgb(0x819572),
                    rgb(0x8f9ecb),
                    rgb(0xaf9fb0),
                    rgb(0x7c90a0),
                ]
            },
        );
        code.constant = Some(rgb(0xaeaec2));
        code.directive = Some(rgb(0x7c90a0));
        code.escape = Some(rgb(0xb2c5c2));
        code.operator = Some(rgb(0x949da8));
        code.punctuation = Some(rgb(0x949da8));
        code.doc_comment = Some(rgb(0x7c90a0));
        code.marker = Some(rgb(0xb18d8d));
        code.link = Some(rgb(0x8f9ecb));
        code.tag = Some(rgb(0xb2c5c2));
        code.attribute = Some(rgb(0xbdbdc8));
        code.heading = Some(rgb(0x8f9ecb));
        code.inserted = Some(rgb(0x819572));
        code.deleted = Some(rgb(0xba7b89));
        code.control = Some(rgb(0xbb9dbd));
        code.jump = Some(rgb(0xba7b89));
        code.italic_comments = true;
        let mut theme = Theme::new(
            [
                rgb(0x27272e),
                rgb(0xbdbdc8),
                rgb(0xc8c8c8),
                rgb(0x686875),
                rgb(0x27272e),
                rgb(0xb18d8d),
                rgb(0x819572),
                rgb(0xd3b48f),
                rgb(0xba7b89),
                Color::DEFAULT,
            ],
            Some(code),
        );
        theme.field = Some(Color::DEFAULT);
        // a step off the page, where the faint colour is one off the lines and marks on it
        theme.bar = Some(rgb(0x1e1e22));
        theme.overlay = Some(rgb(0x19191e));
        theme.shadow_style = ShadowStyle::Soft;
        theme.current_row = RowMark::Bar;
        for (name, hex) in [
            ("Line", 0x27272e),
            ("Visual", 0x343637),
            ("Inactive", 0x1e1e22),
            ("Search", 0x47515e),
            ("FloatBorder", 0x868686),
            ("Backdrop", 0x0b0b0d),
            ("PopupBg", 0x19191e),
        ] {
            theme = theme.with(name, rgb(hex));
        }
        theme
    }

    /// The glyph a [`RowMark::Bar`] row starts with.
    pub const ROW_BAR_GLYPH: &'static str = "▌";

    /// The background of an overlay, see [`Theme::overlay`].
    pub fn overlay_ground(&self) -> Color {
        self.overlay.unwrap_or_else(|| {
            if self.panel_bg.is_default() { self.solid_ground() } else { self.panel_bg }
        })
    }

    /// The background of a text field in an overlay: [`Theme::field`], or where that would
    /// not show against the overlay's ground, a step off it.
    pub(crate) fn overlay_field(&self) -> Color {
        let ground = self.overlay_ground();
        if let Some(field) = self.field.filter(|&field| field != ground && !field.is_default()) {
            return field;
        }
        let dark = ground.to_rgb().luma() < 128;
        let toward = if dark { Color::rgb(255, 255, 255) } else { Color::rgb(0, 0, 0) };
        ground.faded(toward, 0.12)
    }

    /// A near black, or a near white under dark text.
    fn solid_ground(&self) -> Color {
        let dark_ink = !self.text.is_default() && self.text.to_rgb().luma() < 128;
        Color::palette(if dark_ink { 255 } else { 235 })
    }

    /// What the screen behind a dimming overlay fades into.
    pub(crate) fn fade_into(&self) -> Color {
        let ground = self.overlay_ground();
        if ground.is_default() { self.solid_ground() } else { ground }
    }

    /// A theme of these ten colours, in the order of the fields, and code colours.
    pub const fn new(roles: [Color; 10], syntax: Option<SyntaxColors>) -> Theme {
        let [border, title, text, dim, faint, accent, success, warning, danger, panel_bg] = roles;
        Theme {
            border,
            title,
            text,
            dim,
            faint,
            accent,
            success,
            warning,
            danger,
            panel_bg,
            syntax,
            scrollbar: ScrollbarStyle::Braille,
            glyphs: ControlGlyphs::CLASSIC,
            field: None,
            bar: None,
            shadow: None,
            overlay: None,
            shadow_style: ShadowStyle::Block,
            current_row: RowMark::Fill,
            key_hints: KeyHintStyle::Text,
            custom: NamedColors::NONE,
            shapes: ShapeLook::STRONG,
        }
    }

    /// The colour a kind of token is painted in: one set by name, else from
    /// [`Theme::syntax`], else from the theme's own roles.
    pub fn syntax_color(&self, kind: TokenKind) -> Color {
        use TokenKind as K;
        if kind == K::Text {
            return self.text;
        }
        if let Some(named) = self.custom.kind(kind) {
            return named;
        }
        let syntax = self.syntax.as_ref();
        // jumps fall back to the control keywords, and those to the keywords, however each was set
        if kind == K::Jump && syntax.and_then(|s| s.jump).is_none() {
            return self.syntax_color(K::Control);
        }
        if kind == K::Control && syntax.and_then(|s| s.control).is_none() {
            return self.syntax_color(K::Keyword);
        }
        if let Some(set) = syntax.and_then(|s| s.of(kind)).filter(|c| !c.is_default()) {
            return set;
        }
        match kind {
            K::Inserted => self.success,
            K::Deleted => self.danger,
            K::Operator | K::Punctuation => self.text,
            _ if syntax.is_some() => self.text,
            K::Keyword | K::Control | K::Jump | K::Directive | K::Tag | K::Heading => self.accent,
            K::Function | K::Link => self.title,
            K::String => self.success,
            K::Number | K::Constant | K::Escape | K::Marker => self.warning,
            K::Comment | K::DocComment => self.dim,
            // nine roles leave no hue for types, members and variables
            _ => self.text,
        }
    }

    /// The colour of a bracket nested `depth` deep: the code colours', else three of the roles
    /// in turn.
    pub fn bracket_color(&self, depth: i32) -> Color {
        match &self.syntax {
            Some(syntax) => syntax.bracket(depth),
            None => [self.warning, self.accent, self.success][depth.rem_euclid(3) as usize],
        }
    }

    pub fn get(&self, role: ThemeRole) -> Color {
        match role {
            ThemeRole::Border => self.border,
            ThemeRole::Title => self.title,
            ThemeRole::Text => self.text,
            ThemeRole::Dim => self.dim,
            ThemeRole::Faint => self.faint,
            ThemeRole::Accent => self.accent,
            ThemeRole::Success => self.success,
            ThemeRole::Warning => self.warning,
            ThemeRole::Danger => self.danger,
            ThemeRole::PanelBg => self.panel_bg,
            ThemeRole::Field => self.field.unwrap_or(self.panel_bg),
            ThemeRole::Bar => self.bar.unwrap_or(self.faint),
        }
    }

    /// A named colour, or `fallback`'s where this theme does not define it.
    pub fn named(&self, role: &str, fallback: ThemeRole) -> Color {
        self.custom.get(role).unwrap_or_else(|| self.get(fallback))
    }

    /// This theme with one more named colour, or a new value for it.
    #[must_use]
    pub fn with(mut self, role: &str, color: Color) -> Theme {
        self.custom.set(role, color);
        self
    }

    /// The colours of a control in a state, the same for every control. `accent` is the
    /// control's own (danger for a delete button), `surface` what it sits on.
    pub fn control(
        &self,
        state: WidgetState,
        accent: ThemeRole,
        surface: ThemeRole,
    ) -> ControlColors {
        let bg = self.get(surface);
        let of = |fg, bg, border| ControlColors { fg, bg, border };
        if state.has(WidgetState::DISABLED) {
            of(self.dim, bg, self.faint)
        } else if state.has(WidgetState::PRESSED) {
            let fill = self.get(accent);
            of(ink_on(fill), fill, fill)
        } else if state.has(WidgetState::FOCUSED | WidgetState::HOVERED) {
            of(self.title, bg, self.get(accent))
        } else {
            of(self.text, bg, self.border)
        }
    }

    /// A list popup row's colours; `idle` is the text colour of the rows not current.
    pub fn row_colors(&self, current: bool, idle: Color) -> RowColors {
        let of = |fg, bg, bar| RowColors { fg, bg, bar };
        match self.current_row {
            _ if !current => of(idle, self.panel_bg, false),
            RowMark::Bar => of(self.accent, self.panel_bg, true),
            RowMark::Fill => of(ink_on(self.accent), self.accent, false),
        }
    }

    /// The faint colour as the ink of words on a pop-up. It is chosen as a ground, and words in
    /// it may hardly show: then it goes toward the dim colour, just far enough to be read.
    pub(crate) fn faint_ink(&self) -> Color {
        const READABLE: f32 = 2.2;
        let faint = self.faint;
        let ground = if self.panel_bg.is_default() { self.overlay_ground() } else { self.panel_bg };
        let reads = |ink: &Color| ink.contrast(ground) >= READABLE;
        if [faint, self.dim, ground].iter().any(|c| c.is_default()) || reads(&faint) {
            return faint;
        }
        let mut steps = (1..16).map(|step| faint.faded(self.dim, step as f32 / 16.0));
        steps.find(reads).unwrap_or(self.dim)
    }
}

/// The ink of text on a solid `fill` in cells: near black, but white on a fill too dark for
/// that. The default and the first sixteen of the palette are the terminal's to choose, so
/// nothing is known of them.
pub(crate) fn ink_on(fill: Color) -> Color {
    let (dark, light) = (p(232), p(231));
    let known = fill.is_rgb() || fill.raw() >= 16;
    if known && fill.reads_better_under(light, dark) { light } else { dark }
}

impl Default for Theme {
    fn default() -> Self {
        Theme::very_vague()
    }
}
