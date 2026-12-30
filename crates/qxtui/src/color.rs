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

    /// This colour taken `by` 255ths of the way to a light one of its own hue, or to a dark one
    /// where it is light: a grey stays grey, and a bluish black doesn't turn grey. A palette
    /// colour gives the 24-bit one that many steps off it, the default stays what it is.
    pub fn lifted(self, by: u8) -> Color {
        if self.is_default() || by == 0 {
            return self;
        }
        let from = self.to_rgb();
        let far = match (from.luma() < 128, from.r().max(from.g()).max(from.b())) {
            (true, 0) => Color::rgb(255, 255, 255),
            (true, top) => {
                let full = |c: u8| (u16::from(c) * 255 / u16::from(top)) as u8;
                let pure = Color::rgb(full(from.r()), full(from.g()), full(from.b()));
                pure.mix(Color::rgb(255, 255, 255), 0.35)
            }
            (false, _) => from.mix(Color::rgb(0, 0, 0), 0.8),
        };
        from.mix(far, f32::from(by) / 255.0)
    }

    /// Perceived brightness, 0..=255 (RGB colours only).
    pub const fn luma(self) -> i32 {
        (299 * self.r() as i32 + 587 * self.g() as i32 + 114 * self.b() as i32) / 1000
    }

    /// The light it gives off, from 0 for black to 1 for white, as xterm draws a palette
    /// colour. The default has none of its own to tell.
    fn luminance(self) -> f32 {
        let rgb = self.to_rgb();
        let of = |c: u8| LINEAR[usize::from(c)];
        0.2126 * of(rgb.r()) + 0.7152 * of(rgb.g()) + 0.0722 * of(rgb.b())
    }

    /// How well text in one of two colours reads on the other, as the web's guidelines
    /// (WCAG 2) count it: from 1, not at all, to 21, black on white. Neither may be the default.
    pub(crate) fn contrast(self, other: Color) -> f32 {
        let (a, b) = (self.luminance() + 0.05, other.luminance() + 0.05);
        a.max(b) / a.min(b)
    }

    /// Whether text in `light` has more [`contrast`](Self::contrast) on this ground than text
    /// in `dark`, which must be the darker of the two.
    pub(crate) fn reads_better_under(self, light: Color, dark: Color) -> bool {
        // light / ground > ground / dark, without the divisions
        let ground = self.luminance() + 0.05;
        ground * ground < (light.luminance() + 0.05) * (dark.luminance() + 0.05)
    }
}

/// The light a channel of an sRGB colour gives off, for each of its values.
const LINEAR: [f32; 256] = {
    let mut table = [0.0; 256];
    let mut at = 0;
    while at < 256 {
        let v = at as f64 / 255.0;
        table[at] = if v <= 0.04045 {
            (v / 12.92) as f32
        } else {
            // to the power of 2.4: the square times the fifth root of the square
            let v = (v + 0.055) / 1.055;
            let square = v * v;
            let (mut root, mut step) = (1.0, 0);
            while step < 24 {
                let fourth = root * root * root * root;
                root -= (fourth * root - square) / (5.0 * fourth);
                step += 1;
            }
            (square * root) as f32
        };
        at += 1;
    }
    table
};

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lifted_colour_keeps_its_hue_and_a_light_one_goes_darker() {
        let bluish = Color::rgb(30, 30, 46);
        assert_eq!(bluish.lifted(0), bluish);
        let mut last = bluish;
        for by in [1, 5, 38, 120] {
            let up = bluish.lifted(by);
            assert!(up.luma() > last.luma(), "{by}: {up:?}");
            assert!(up.r() == up.g() && up.b() - up.r() >= 16, "{by}: {up:?}");
            last = up;
        }
        for grey in [0, 24, 127, 128, 255] {
            let near = Color::rgb(grey, grey, grey).lifted(20);
            assert!(near.r() == near.g() && near.g() == near.b(), "{near:?}");
            assert_eq!(near.r() > grey, grey < 128, "{near:?}");
        }
        assert_eq!(Color::DEFAULT.lifted(200), Color::DEFAULT);
        for index in [0, 7, 16, 233, 255] {
            let entry = Color::palette(index);
            assert_eq!(entry.lifted(0), entry);
            assert_eq!(entry.lifted(20), entry.to_rgb().lifted(20));
            assert_ne!(entry.lifted(20), entry.to_rgb());
        }
    }

    #[test]
    fn contrast_is_counted_as_the_webs_guidelines_do() {
        for (v, light) in LINEAR.iter().enumerate() {
            let v = v as f32 / 255.0;
            let exact = if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            assert!((light - exact).abs() < 1e-6, "{v}: {light} {exact}");
        }
        let (black, white) = (Color::rgb(0, 0, 0), Color::rgb(255, 255, 255));
        let near = |a: Color, b: Color, ratio: f32| {
            assert!((a.contrast(b) - ratio).abs() < 0.01, "{}", a.contrast(b));
            assert_eq!(a.contrast(b), b.contrast(a));
        };
        near(black, white, 21.0);
        near(white, white, 1.0);
        near(Color::rgb(0x77, 0x77, 0x77), white, 4.48);
        near(Color::rgb(255, 0, 0), white, 4.0);
        near(Color::palette(16), Color::palette(231), 21.0);
    }
}
