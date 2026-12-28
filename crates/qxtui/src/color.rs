//! Cell colours, encoded as the C# version does, so values can be compared directly.

/// A colour: the terminal's default, a 256-colour palette index, or 24-bit RGB.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct Color(i32);

const RGB_BIT: i32 = 0x4000_0000;

const CUBE: [u8; 6] = [0, 95, 135, 175, 215, 255];
#[rustfmt::skip]
const ANSI: [[u8; 3]; 16] = [
    [0, 0, 0], [205, 0, 0], [0, 205, 0], [205, 205, 0],
    [0, 0, 238], [205, 0, 205], [0, 205, 205], [229, 229, 229],
    [127, 127, 127], [255, 0, 0], [0, 255, 0], [255, 255, 0],
    [92, 92, 255], [255, 0, 255], [0, 255, 255], [255, 255, 255],
];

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

    /// The 24-bit colour a palette index stands for, as xterm draws it: the first sixteen are
    /// the terminal's to choose. The default and RGB colours come back unchanged.
    pub fn to_rgb(self) -> Color {
        if self.is_default() || self.is_rgb() {
            return self;
        }
        match self.0 as u8 {
            n @ 0..16 => {
                let [r, g, b] = ANSI[usize::from(n)];
                Color::rgb(r, g, b)
            }
            n @ 16..232 => {
                let n = n - 16;
                let level = |i: u8| CUBE[usize::from(i)];
                Color::rgb(level(n / 36), level(n / 6 % 6), level(n % 6))
            }
            n => {
                let v = 8 + 10 * (n - 232);
                Color::rgb(v, v, v)
            }
        }
    }

    /// The palette index from 16 up that looks most like this colour.
    fn nearest_palette(self) -> Color {
        let rgb = [self.r(), self.g(), self.b()];
        let away = |other: [u8; 3]| {
            (0..3).map(|i| (i32::from(rgb[i]) - i32::from(other[i])).pow(2)).sum::<i32>()
        };
        let level = |v: u8| (0..6).min_by_key(|&i| v.abs_diff(CUBE[i])).unwrap_or(0);
        let [r, g, b] = rgb.map(level);
        let cube = [CUBE[r], CUBE[g], CUBE[b]];
        let mean = rgb.iter().map(|&v| u16::from(v)).sum::<u16>() / 3;
        let step = (mean.saturating_sub(3) / 10).min(23) as u8;
        if away([8 + 10 * step; 3]) < away(cube) {
            Color::palette(232 + step)
        } else {
            Color::palette((16 + 36 * r + 6 * g + b) as u8)
        }
    }

    /// This colour gone `t` of the way to `toward`. A palette colour stays one, for terminals
    /// that have no others. The default on either side leaves it as it is.
    pub fn faded(self, toward: Color, t: f32) -> Color {
        if self.is_default() || toward.is_default() {
            return self;
        }
        let mixed = self.to_rgb().mix(toward.to_rgb(), t);
        if self.is_rgb() { mixed } else { mixed.nearest_palette() }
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
