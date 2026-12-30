//! What follows the pointer: the app's picture, or else a sheet of paper, or a stack of them for
//! several files.

use qxdrag::Picture;

use crate::Pictures;

/// The icon's side in pixels.
pub const SIDE: i32 = 56;

/// The picture to show: `taken` is whether what is under the pointer takes the files.
pub fn chosen(pictures: &Pictures, taken: bool, files: usize) -> Picture {
    let given = pictures.refused.as_ref().filter(|_| !taken).or(pictures.shown.as_ref());
    given.cloned().unwrap_or_else(|| {
        let side = SIDE as u16;
        let half = (SIDE / 2) as i16;
        Picture { size: (side, side), shown: (side, side), hot: (half, half), pixels: draw(files) }
    })
}

/// Premultiplied ARGB, row by row.
pub fn draw(files: usize) -> Vec<u8> {
    let mut pixels = vec![0u32; (SIDE * SIDE) as usize];
    let sheets = files.clamp(1, 3) as i32;
    let (w, h, step) = (SIDE * 9 / 20, SIDE * 23 / 40, 4);
    let x = (SIDE - w - (sheets - 1) * step) / 2;
    let y = (SIDE - h - (sheets - 1) * step) / 2;
    let mut fill = |x: i32, y: i32, w: i32, h: i32, colour: u32| {
        for row in y..y + h {
            pixels[(row * SIDE + x) as usize..(row * SIDE + x + w) as usize].fill(colour);
        }
    };
    for sheet in (0..sheets).rev() {
        let (x, y) = (x + sheet * step, y + sheet * step);
        fill(x - 1, y - 1, w + 2, h + 2, 0xff30_303a);
        fill(x, y, w, h, 0xfff2_f2f5);
    }
    for line in 0..4 {
        let wide = if line == 3 { w / 2 } else { w * 2 / 3 };
        fill(x + w / 6, y + h / 4 + line * h / 7, wide, 2, 0xff8a_8a99);
    }
    pixels.into_iter().flat_map(u32::to_ne_bytes).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_apps_picture_goes_before_the_sheet_and_refused_only_where_refused() {
        let picture = |side| Picture {
            size: (side, side),
            shown: (side, side),
            hot: (0, 0),
            pixels: Vec::new(),
        };
        let side = |pictures: &Pictures, taken| chosen(pictures, taken, 1).size.0;
        let mut pictures = Pictures::default();
        assert_eq!(side(&pictures, false), SIDE as u16);
        pictures.shown = Some(picture(1));
        assert_eq!((side(&pictures, true), side(&pictures, false)), (1, 1));
        pictures.refused = Some(picture(2));
        assert_eq!((side(&pictures, true), side(&pictures, false)), (1, 2));
        pictures.shown = None;
        assert_eq!((side(&pictures, true), side(&pictures, false)), (SIDE as u16, 2));
    }

    #[test]
    fn more_files_make_a_stack_and_the_corners_stay_clear() {
        let painted = |files| draw(files).chunks(4).filter(|p| p[..] != [0; 4]).count();
        assert!(painted(1) < painted(2) && painted(2) < painted(3));
        assert_eq!(painted(3), painted(99));
        assert_eq!(draw(3)[..4], [0; 4]);
        assert_eq!(draw(1).len(), (SIDE * SIDE * 4) as usize);
    }
}
