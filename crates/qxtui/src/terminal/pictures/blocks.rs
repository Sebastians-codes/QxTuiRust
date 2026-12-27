//! A picture as cells of two colours, for terminals that have nothing better.

use super::pixels::Held;
use crate::render::{Cell, CellBuffer};
use crate::{Color, Rect};

/// The most pixels looked at for one of a cell's halves, along each side.
const SAMPLES: usize = 4;

/// Writes `picture` over `rect`, cut to `clip`: each half of a cell in the mean colour of what
/// lies under it, on `bg` where the picture lets it through.
pub fn paint(buffer: &mut CellBuffer, rect: Rect, clip: Rect, picture: &Held, bg: Color) {
    let area = rect.intersect(clip).intersect(Rect::new(0, 0, buffer.width(), buffer.height()));
    if area.is_empty() || picture.size.w <= 0 || picture.size.h <= 0 {
        return;
    }
    let bytes = picture.memory.bytes();
    let across = |x: i32| span(x, rect.w, picture.size.w);
    let down = |half: i32| span(half, rect.h.saturating_mul(2), picture.size.h);
    let mean = |xs: (usize, usize), ys: (usize, usize)| {
        let mut sum = [0u32; 4];
        let mut seen = 0;
        for y in picks(ys) {
            for x in picks(xs) {
                let at = y * picture.stride + x * 4;
                let pixel = [bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]];
                let alpha = if picture.format.alpha() { u32::from(pixel[3]) } else { 255 };
                for (sum, part) in sum.iter_mut().zip(&pixel[..3]) {
                    *sum += u32::from(*part) * alpha;
                }
                sum[3] += alpha;
                seen += 1;
            }
        }
        over(sum, seen, picture.format.blue_first(), bg)
    };
    for y in area.y..area.bottom() {
        let (top, bottom) = (down((y - rect.y) * 2), down((y - rect.y) * 2 + 1));
        for x in area.x..area.right() {
            let xs = across(x - rect.x);
            if let Some(cell) = buffer.get_mut(x, y) {
                *cell = halves(mean(xs, top), mean(xs, bottom), bg);
            }
        }
    }
}

/// Which pixels of `pixels` the `n`th of `parts` covers: the first, and how many.
fn span(n: i32, parts: i32, pixels: i32) -> (usize, usize) {
    let (n, parts, pixels) = (n as usize, parts as usize, pixels as usize);
    let first = n * pixels / parts;
    (first, ((n + 1) * pixels / parts - first).max(1))
}

/// At most [`SAMPLES`] pixels of a span, evenly spread.
fn picks((first, count): (usize, usize)) -> impl Iterator<Item = usize> {
    let picked = count.min(SAMPLES);
    (0..picked).map(move |i| first + (i * 2 + 1) * count / (picked * 2))
}

/// The mean of `seen` pixels, summed with their alpha, over `bg`; `None` where nothing or only
/// `bg` is seen.
fn over(sum: [u32; 4], seen: u32, blue_first: bool, bg: Color) -> Option<Color> {
    let [a, g, c, alpha] = sum;
    if alpha == 0 || !bg.is_rgb() && alpha < seen * 128 {
        return None;
    }
    let (r, b) = if blue_first { (c, a) } else { (a, c) };
    // a background whose colour isn't known can't be mixed in: there the picture is solid
    let whole = if bg.is_rgb() { seen * 255 } else { alpha };
    let mix = |sum: u32, under: u8| ((sum + u32::from(under) * (whole - alpha)) / whole) as u8;
    Some(Color::rgb(mix(r, bg.r()), mix(g, bg.g()), mix(b, bg.b())))
}

fn halves(top: Option<Color>, bottom: Option<Color>, bg: Color) -> Cell {
    match (top, bottom) {
        (None, None) => Cell::new(' ', Color::DEFAULT, bg),
        // in the foreground: a see-through window makes backgrounds translucent, never text
        (Some(top), Some(bottom)) if top == bottom => Cell::new('█', top, top),
        (Some(top), bottom) => Cell::new('▀', top, bottom.unwrap_or(bg)),
        (None, Some(bottom)) => Cell::new('▄', bottom, bg),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Size;
    use crate::terminal::pictures::{Format, Still};

    const BG: Color = Color::palette(3);

    fn painted(format: Format, size: Size, bytes: &[u8], cells: Size, bg: Color) -> CellBuffer {
        let mut buffer = CellBuffer::new(cells.w, cells.h);
        let all = Rect::new(0, 0, cells.w, cells.h);
        let held = Held::of(&Still::pixels(size, format, bytes)).unwrap();
        paint(&mut buffer, all, all, &held, bg);
        buffer
    }

    #[test]
    fn a_cell_shows_the_pixel_above_and_the_one_below() {
        let pixels = [1, 2, 3, 0, 4, 5, 6, 0];
        let b = painted(Format::Bgrx, Size::new(1, 2), &pixels, Size::new(1, 1), BG);
        let cell = b.get(0, 0).unwrap();
        assert_eq!((cell.ch(), cell.fg, cell.bg), ('▀', Color::rgb(3, 2, 1), Color::rgb(6, 5, 4)));
    }

    #[test]
    fn many_pixels_are_seen_as_their_mean() {
        let pixels: Vec<u8> = [[0, 100, 200, 0], [10, 200, 0, 0]].concat().repeat(8);
        let b = painted(Format::Rgbx, Size::new(4, 4), &pixels, Size::new(1, 1), BG);
        let cell = b.get(0, 0).unwrap();
        assert_eq!((cell.ch(), cell.fg), ('█', Color::rgb(5, 150, 100)));
    }

    #[test]
    fn what_lets_through_shows_the_background() {
        let pixels = [200, 0, 0, 0, 200, 100, 50, 51];
        let size = Size::new(1, 2);
        let known = painted(Format::Rgba, size, &pixels, Size::new(1, 1), Color::rgb(100, 0, 0));
        let cell = known.get(0, 0).unwrap();
        assert_eq!((cell.ch(), cell.fg), ('▄', Color::rgb(120, 20, 10)));
        // a fifth of a colour nobody knows how to mix: nothing of it
        let unknown = painted(Format::Rgba, size, &pixels, Size::new(1, 1), BG);
        assert_eq!(unknown.get(0, 0).unwrap().ch(), ' ');
    }

    #[test]
    fn a_part_shows_what_the_whole_would_there() {
        let size = Size::new(7, 9);
        let pixels: Vec<u8> = (0..7 * 9 * 4).map(|i| (i * 37 % 251) as u8).collect();
        let held = Held::of(&Still::pixels(size, Format::Bgrx, pixels)).unwrap();
        let rect = Rect::new(-2, -1, 12, 6);
        let mut whole = CellBuffer::new(9, 4);
        paint(&mut whole, rect, Rect::new(0, 0, 9, 4), &held, BG);
        let mut part = CellBuffer::new(9, 4);
        let clip = Rect::new(3, 1, 2, 2);
        paint(&mut part, rect, clip, &held, BG);
        for (x, y) in (0..4).flat_map(|y| (0..9).map(move |x| (x, y))) {
            let blank = Cell::default();
            let want = if clip.contains(x, y) { whole.get(x, y).unwrap() } else { &blank };
            assert_eq!(part.get(x, y).unwrap(), want, "{x} {y}");
        }
    }
}
