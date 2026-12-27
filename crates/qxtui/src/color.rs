//! Cell colours, encoded as the C# version does, so values can be compared directly.

/// A colour: the terminal's default, a 256-colour palette index, or 24-bit RGB.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct Color(i32);

const RGB_BIT: i32 = 0x4000_0000;

impl Color {
    /// The terminal's own colour (or, for an underline, the text's).
    pub const DEFAULT: Color = Color(-1);

    pub const fn palette(index: u8) -> Self {
        Self(index as i32)
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self(RGB_BIT | (r as i32) << 16 | (g as i32) << 8 | b as i32)
    }

    /// The C# encoding: -1 default, 0..=255 palette, `0x4000_0000 | rgb`. Any negative
    /// value is the default.
    pub const fn from_raw(raw: i32) -> Self {
        if raw < 0 { Self::DEFAULT } else { Self(raw) }
    }

    pub const fn raw(self) -> i32 {
        self.0
    }

    pub const fn is_default(self) -> bool {
        self.0 < 0
    }

    pub const fn is_rgb(self) -> bool {
        self.0 >= 0 && self.0 & RGB_BIT != 0
    }

    pub const fn r(self) -> u8 {
        (self.0 >> 16) as u8
    }

    pub const fn g(self) -> u8 {
        (self.0 >> 8) as u8
    }

    pub const fn b(self) -> u8 {
        self.0 as u8
    }

    /// `over` laid on this colour at weight `t` (0 this, 1 `over`). Only RGB colours blend:
    /// with a palette index or the default on either side, this colour comes back unchanged.
    pub fn mix(self, over: Color, t: f32) -> Color {
        if !self.is_rgb() || !over.is_rgb() {
            return self;
        }
        let t = t.clamp(0.0, 1.0);
        let ch = |a: u8, b: u8| {
            let (a, b) = (f32::from(a), f32::from(b));
            (a + (b - a) * t).round_ties_even() as u8
        };
        Color::rgb(ch(self.r(), over.r()), ch(self.g(), over.g()), ch(self.b(), over.b()))
    }

    /// Perceived brightness, 0..=255 (RGB colours only).
    pub const fn luma(self) -> i32 {
        (299 * self.r() as i32 + 587 * self.g() as i32 + 114 * self.b() as i32) / 1000
    }
}

impl Default for Color {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl std::fmt::Debug for Color {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.is_default() {
            f.write_str("default")
        } else if self.is_rgb() {
            write!(f, "#{:06x}", self.0 & 0xFF_FFFF)
        } else {
            write!(f, "palette {}", self.0)
        }
    }
}
