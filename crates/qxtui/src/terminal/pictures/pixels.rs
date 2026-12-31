//! Pixels in memory, four bytes each, and turning one order of them into another.

use std::sync::Arc;

use super::memory::Mapped;
use super::{Format, Still};
use crate::Size;

/// Bytes a picture lies in.
#[derive(Debug)]
pub enum Memory {
    /// Made by the terminal and seen by it.
    Shared(Mapped),
    Own(Vec<u8>),
    /// The app's own, never written to here.
    Still(Arc<[u8]>),
}

impl Memory {
    pub fn bytes(&self) -> &[u8] {
        match self {
            Self::Shared(mapped) => mapped.bytes(),
            Self::Own(bytes) => bytes,
            Self::Still(bytes) => bytes,
        }
    }

    pub fn bytes_mut(&mut self) -> &mut [u8] {
        match self {
            Self::Shared(mapped) => mapped.bytes_mut(),
            Self::Own(bytes) => bytes,
            Self::Still(_) => &mut [],
        }
    }
}

/// A finished picture. Nobody writes to its memory while this is held.
#[derive(Clone, Debug)]
pub struct Held {
    pub memory: Arc<Memory>,
    pub size: Size,
    /// Bytes from one row to the next.
    pub stride: usize,
    pub format: Format,
}

impl Held {
    /// `None` for a PNG file, whose pixels are not known yet.
    pub fn of(still: &Still) -> Option<Self> {
        match still {
            Still::Png(_) => None,
            Still::Pixels { size, format, bytes } => Some(Self {
                memory: Arc::new(Memory::Still(bytes.clone())),
                size: *size,
                stride: size.w as usize * 4,
                format: *format,
            }),
        }
    }

    /// The rows, each cut to the picture's width.
    pub fn rows(&self) -> impl Iterator<Item = &[u8]> {
        let wide = self.size.w as usize * 4;
        let rows = self.memory.bytes().chunks(self.stride.max(1));
        rows.take(self.size.h as usize).map(move |row| &row[..wide])
    }

    /// Writes it into `into`, whose rows are `stride` bytes apart, in the order `to`.
    pub fn copy(&self, into: &mut [u8], stride: usize, to: Format) {
        for (from, into) in self.rows().zip(into.chunks_mut(stride)) {
            convert(from, self.format, &mut into[..from.len()], to);
        }
    }
}

/// Turns a row of one format into another. What has no alpha becomes opaque.
fn convert(from: &[u8], have: Format, into: &mut [u8], want: Format) {
    let swap = have.blue_first() != want.blue_first();
    let opaque = !have.alpha() && want.alpha();
    if !swap && !opaque {
        into.copy_from_slice(from);
        return;
    }
    let solid = if opaque { 0xFF00_0000 } else { 0 };
    let pairs = from.as_chunks::<4>().0.iter().zip(into.as_chunks_mut::<4>().0);
    if swap {
        for (from, into) in pairs {
            *into = (swapped(u32::from_le_bytes(*from)) | solid).to_le_bytes();
        }
    } else {
        for (from, into) in pairs {
            *into = (u32::from_le_bytes(*from) | solid).to_le_bytes();
        }
    }
}

/// Swaps red and blue where they lie.
pub fn swap_in_place(bytes: &mut [u8]) {
    for pixel in bytes.as_chunks_mut::<4>().0 {
        *pixel = swapped(u32::from_le_bytes(*pixel)).to_le_bytes();
    }
}

/// Halves how opaque pixels are whose last byte says that.
pub fn halve(bytes: &mut [u8]) {
    for pixel in bytes.as_chunks_mut::<4>().0 {
        pixel[3] = pixel[3].div_ceil(2);
    }
}

/// Scales `from` to `size`, each pixel taken from the one nearest to it.
pub fn scale<'a>(
    pixels: &[u8],
    stride: usize,
    from: Size,
    rows: impl Iterator<Item = &'a mut [u8]>,
    size: Size,
) {
    let at = |n: usize, parts: i32, of: i32| (n * 2 + 1) * of as usize / (parts as usize * 2);
    for (y, row) in rows.enumerate() {
        let line = pixels[at(y, size.h, from.h) * stride..].as_chunks::<4>().0;
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *pixel = line[at(x, size.w, from.w)];
        }
    }
}

fn swapped(p: u32) -> u32 {
    p & 0xFF00_FF00 | p >> 16 & 0xFF | (p & 0xFF) << 16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orders_turn_into_each_other() {
        let still = |format, bytes: [u8; 8]| {
            Held::of(&Still::pixels(Size::new(1, 2), format, bytes)).unwrap()
        };
        let mut into = [9; 16];
        still(Format::Bgrx, [1, 2, 3, 4, 5, 6, 7, 8]).copy(&mut into, 8, Format::Rgba);
        assert_eq!(into, [3, 2, 1, 255, 9, 9, 9, 9, 7, 6, 5, 255, 9, 9, 9, 9]);
        still(Format::Bgra, [1, 2, 3, 4, 5, 6, 7, 8]).copy(&mut into, 8, Format::Rgba);
        assert_eq!(into[..4], [3, 2, 1, 4]);
        still(Format::Rgbx, [1, 2, 3, 4, 5, 6, 7, 8]).copy(&mut into, 8, Format::Rgba);
        assert_eq!(into[..4], [1, 2, 3, 255]);
        still(Format::Rgba, [1, 2, 3, 4, 5, 6, 7, 8]).copy(&mut into, 8, Format::Rgba);
        assert_eq!(into[8..12], [5, 6, 7, 8]);
        swap_in_place(&mut into[..4]);
        assert_eq!(into[..4], [3, 2, 1, 4]);
    }

    #[test]
    fn scaling_takes_the_nearest_pixel() {
        let line: Vec<u8> = (0..6).flat_map(|n| [n; 4]).collect();
        let mut into = [9; 8 * 4];
        scale(&line, 12, Size::new(3, 2), into.chunks_mut(16), Size::new(4, 2));
        let got: Vec<u8> = into.chunks(4).map(|p| p[0]).collect();
        assert_eq!(got, [0, 1, 1, 2, 3, 4, 4, 5]);
        scale(&line, 12, Size::new(3, 2), into.chunks_mut(4).take(1), Size::new(1, 1));
        assert_eq!(into[..4], [4; 4]);
    }
}
