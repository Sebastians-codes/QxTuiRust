//! The library's own signs as masks, each drawn apart for five sizes of cell. Beside
//! [`parts`](super::parts), which says where a sign is and what colour it has, this knows which
//! drawing it is and which cells of the row stand for it.

use super::parts::Sign;
use crate::render::{Mask, Says, Shape};
use crate::{Rect, Size};

const COUNT: usize = 64;

/// One drawing, and the columns of its pixels that have anything in them.
struct Icon {
    mask: Mask,
    inked: (u8, u8),
}

/// The drawings of one size, for cells at least this wide and high.
struct Set {
    cell: (u16, u16),
    icons: [Icon; COUNT],
}

/// From the smallest to the largest. `icons/pack.py` writes the files and says how.
static SETS: [Set; 5] = [
    Set::read((12, 24), include_bytes!("icons/icons-16.bin")),
    Set::read((14, 28), include_bytes!("icons/icons-20.bin")),
    Set::read((16, 32), include_bytes!("icons/icons-22.bin")),
    Set::read((16, 36), include_bytes!("icons/icons-24.bin")),
    Set::read((20, 40), include_bytes!("icons/icons-28.bin")),
];

impl Set {
    const fn read(cell: (u16, u16), mut bytes: &'static [u8]) -> Self {
        const NONE: Icon = Icon { mask: Mask { bytes: &[], width: 0, height: 0 }, inked: (0, 0) };
        let mut icons = [NONE; COUNT];
        let mut at = 0;
        while at < COUNT {
            let (&[width, height, from, to, _, _], rest) = bytes.split_first_chunk().unwrap();
            let (pixels, rest) = rest.split_at(width as usize * height as usize);
            let mask = Mask { bytes: pixels, width: width as u16, height: height as u16 };
            icons[at] = Icon { mask, inked: (from, to) };
            bytes = rest;
            at += 1;
        }
        assert!(bytes.is_empty());
        Self { cell, icons }
    }

    /// The largest that fits a cell; none is drawn for one narrower than 12 pixels.
    fn fitting((width, height): (u16, u16)) -> Option<&'static Self> {
        SETS.iter().rev().find(|set| set.cell.0 <= width && set.cell.1 <= height)
    }
}

impl Sign {
    /// Its drawing for cells of this size, for a picture an app makes itself. `None` where they
    /// are too small for one.
    pub fn mask(self, cell: Size) -> Option<&'static Mask> {
        let side = |side: i32| u16::try_from(side.max(0)).unwrap_or(u16::MAX);
        let set = Set::fitting((side(cell.w), side(cell.h)))?;
        Some(&set.icons[Drawn::Sign(self).place()].mask)
    }
}

/// Whether the signs are drawn for cells of this size.
pub(super) fn fit(cell: (u16, u16)) -> bool {
    Set::fitting(cell).is_some()
}

/// What is drawn: a sign, or the ring of dots at one of its ten steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Drawn {
    Sign(Sign),
    Ring(u8),
}

impl Drawn {
    /// Its place among the drawings of a size.
    fn place(self) -> usize {
        let sign = match self {
            Self::Ring(step) => return 32 + usize::from(step.min(9)),
            Self::Sign(sign) => sign,
        };
        match sign {
            Sign::Settings => 0,
            Sign::Folder => 1,
            Sign::File => 2,
            Sign::Search => 3,
            Sign::Save => 4,
            Sign::Warning => 5,
            Sign::Info => 6,
            Sign::Error => 7,
            Sign::GitBranch => 8,
            Sign::Terminal => 9,
            Sign::Close => 10,
            Sign::Plus => 11,
            Sign::Tick => 12,
            Sign::Cross => 13,
            Sign::ChevronUp => 14,
            Sign::ChevronDown => 15,
            Sign::ChevronLeft => 16,
            Sign::ChevronRight => 17,
            Sign::ArrowUp => 18,
            Sign::ArrowDown => 19,
            Sign::ArrowLeft => 20,
            Sign::ArrowRight => 21,
            Sign::Enter => 22,
            Sign::HalfLeft => 23,
            Sign::HalfRight => 24,
            Sign::HalfBottom => 25,
            Sign::Check(on) => 26 + usize::from(on),
            Sign::Radio(on) => 28 + usize::from(on),
            Sign::Switch(on) => 30 + usize::from(on),
            Sign::Bell => 42,
            Sign::Edit => 43,
            Sign::Delete => 44,
            Sign::Play => 45,
            Sign::Home => 46,
            Sign::Picture => 47,
            Sign::Film => 48,
            Sign::Music => 49,
            Sign::Archive => 50,
            Sign::Code => 51,
            Sign::Pdf => 52,
            Sign::Text => 53,
            Sign::Download => 54,
            Sign::Drive => 55,
            Sign::Usb => 56,
            Sign::Server => 57,
            Sign::Clock => 58,
            Sign::ArrowUpRight => 59,
            Sign::Minus => 60,
            Sign::Halves => 61,
            Sign::Grid => 62,
            Sign::List => 63,
        }
    }

    /// What its cells may say for it: with anything else in them they are painted as they are.
    fn texts(self) -> &'static [&'static str] {
        let sign = match self {
            Self::Ring(_) => return &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"],
            Self::Sign(sign) => sign,
        };
        match sign {
            Sign::Settings => &["⚙"],
            Sign::Folder => &["▤"],
            Sign::File => &["▯"],
            Sign::Search => &["⌕"],
            Sign::Save => &["▣"],
            Sign::Warning => &["⚠", "!"],
            Sign::Info => &["ℹ", "i"],
            Sign::Error => &["⊗"],
            Sign::GitBranch => &["⎇"],
            Sign::Terminal => &[">"],
            Sign::Close => &["×"],
            Sign::Plus => &["+"],
            Sign::Tick => &["✓"],
            Sign::Cross => &["✗"],
            Sign::ChevronUp => &["▴", "▲"],
            Sign::ChevronDown => &["▾", "▼"],
            Sign::ChevronLeft => &["‹", "◂"],
            Sign::ChevronRight => &["›", "▸"],
            Sign::ArrowUp => &["↑"],
            Sign::ArrowDown => &["↓"],
            Sign::ArrowLeft => &["←"],
            Sign::ArrowRight => &["→"],
            Sign::Enter => &["↵"],
            Sign::HalfLeft => &["◧"],
            Sign::HalfRight => &["◨"],
            Sign::HalfBottom => &["⬓"],
            Sign::Check(false) => &["☐", "[ ]"],
            Sign::Check(true) => &["☑", "[x]", "[X]", "[✓]", "[✔]"],
            Sign::Radio(false) => &["○", "( )"],
            Sign::Radio(true) => &["◉", "(•)", "(●)"],
            Sign::Switch(false) => &["▐●▌", "●", "▐○▌", "○"],
            Sign::Switch(true) => &["▐●▌", "●"],
            Sign::Bell => &["◔"],
            Sign::Edit => &["✎"],
            Sign::Delete => &["⌫"],
            Sign::Play => &["▶"],
            Sign::Home => &["⌂"],
            Sign::Picture => &["▨"],
            Sign::Film => &["▥"],
            Sign::Music => &["♪"],
            Sign::Archive => &["▦"],
            Sign::Code => &["λ"],
            Sign::Pdf => &["¶"],
            Sign::Text => &["≡"],
            Sign::Download => &["↧"],
            Sign::Drive => &["⊟"],
            Sign::Usb => &["⏏"],
            Sign::Server => &["⇄"],
            Sign::Clock => &["◷"],
            Sign::ArrowUpRight => &["↗"],
            Sign::Minus => &["−", "-"],
            Sign::Halves => &["◫"],
            Sign::Grid => &["▦"],
            Sign::List => &["≡"],
        }
    }

    /// Whether all the cells it is given are its own, so that none of what is in them shows
    /// beside it.
    fn takes_all(self) -> bool {
        matches!(self, Self::Sign(Sign::Check(_) | Sign::Radio(_) | Sign::Switch(_)))
    }
}

/// `icon` as the sign a widget names for all of `area`: it stands for whatever is written there.
pub(super) fn named(mut icon: Shape, area: Rect) -> Shape {
    let left = icon.area.x.min(area.x);
    let right = icon.area.right().max(area.right());
    let moved = (icon.area.x - left).saturating_mul(i32::from(icon.mask.made_for.0));
    icon.mask.x = icon.mask.x.saturating_add(i16::try_from(moved).unwrap_or(i16::MAX));
    icon.area = Rect::new(left, area.y, right - left, 1);
    (icon.mask.cells, icon.mask.says) = (area, Says::Written(0));
    icon
}

/// The mask of `drawn` in the middle of `area`, one row high, or `by` pixels to the right of
/// there, where cells are as large as `cell`: it may reach into the cells beside the area. Its
/// colour is still to be given.
pub(super) fn shape(drawn: Drawn, (area, by): (Rect, u16), cell: (u16, u16)) -> Option<Shape> {
    let icon = Set::fitting(cell).map(|set| &set.icons[drawn.place()])?;
    if area.h != 1 || area.w < 1 {
        return None;
    }
    let (width, height) = (i32::from(cell.0), i32::from(cell.1));
    // half a pixel has to go one way, and to the left and up it goes everywhere
    let left = (area.w.saturating_mul(width) - i32::from(icon.mask.width)).div_euclid(2);
    let left = left + i32::from(by);
    let top = (height - i32::from(icon.mask.height)).div_euclid(2);
    let from = (left + i32::from(icon.inked.0)).div_euclid(width);
    let to = (left + i32::from(icon.inked.1) + width - 1).div_euclid(width);
    let cells = |from, to| Rect::new(area.x.saturating_add(from), area.y, to - from, 1);
    // text may stand right beside a sign that needs less than its cells
    let (own, reach) = match drawn.takes_all() {
        true => (area, cells(from.min(0), to.max(area.w))),
        false => (cells(from.max(0), to.min(area.w)), cells(from, to)),
    };
    let x = left - (reach.x - area.x).saturating_mul(width);
    let at = [i16::try_from(x).ok()?, i16::try_from(top).ok()?];
    let mask = Shape::mask(own, Says::Any(drawn.texts()), &icon.mask, at, Size::new(width, height));
    Some(Shape { area: reach, ..mask })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::width;

    const SIGNS: [Sign; 54] = [
        Sign::Settings,
        Sign::Folder,
        Sign::File,
        Sign::Search,
        Sign::Save,
        Sign::Warning,
        Sign::Info,
        Sign::Error,
        Sign::GitBranch,
        Sign::Terminal,
        Sign::Close,
        Sign::Plus,
        Sign::Tick,
        Sign::Cross,
        Sign::ChevronUp,
        Sign::ChevronDown,
        Sign::ChevronLeft,
        Sign::ChevronRight,
        Sign::ArrowUp,
        Sign::ArrowDown,
        Sign::ArrowLeft,
        Sign::ArrowRight,
        Sign::Enter,
        Sign::HalfLeft,
        Sign::HalfRight,
        Sign::HalfBottom,
        Sign::Check(false),
        Sign::Check(true),
        Sign::Radio(false),
        Sign::Radio(true),
        Sign::Switch(false),
        Sign::Switch(true),
        Sign::Bell,
        Sign::Edit,
        Sign::Delete,
        Sign::Play,
        Sign::Home,
        Sign::Picture,
        Sign::Film,
        Sign::Music,
        Sign::Archive,
        Sign::Code,
        Sign::Pdf,
        Sign::Text,
        Sign::Download,
        Sign::Drive,
        Sign::Usb,
        Sign::Server,
        Sign::Clock,
        Sign::ArrowUpRight,
        Sign::Minus,
        Sign::Halves,
        Sign::Grid,
        Sign::List,
    ];

    fn all() -> impl Iterator<Item = Drawn> {
        SIGNS.into_iter().map(Drawn::Sign).chain((0..10).map(Drawn::Ring))
    }

    #[test]
    fn every_drawing_is_one_sign_and_its_ink_is_where_the_file_says() {
        let mut places: Vec<usize> = all().map(Drawn::place).collect();
        places.sort_unstable();
        assert_eq!(places, (0..COUNT).collect::<Vec<_>>());
        for (set, side) in SETS.iter().zip([16, 20, 22, 24, 28]) {
            for (at, icon) in set.icons.iter().enumerate() {
                let (width, height) = (usize::from(icon.mask.width), icon.mask.height);
                assert_eq!(height, side, "{at}");
                assert_eq!(icon.mask.bytes.len(), width * usize::from(height), "{at}");
                let inked =
                    |x: &usize| icon.mask.bytes.iter().skip(*x).step_by(width).any(|b| *b > 0);
                let first = (0..width).find(inked).unwrap();
                let last = (0..width).rfind(inked).unwrap();
                assert_eq!(icon.inked, (first as u8, last as u8 + 1), "{at} of {side}");
            }
        }
    }

    /// The characters the drawings were made to stand for are those the cells may say.
    #[test]
    fn each_drawing_stands_for_the_character_in_its_file() {
        let file: &[u8] = include_bytes!("icons/icons-16.bin");
        let (mut at, mut characters) = (0, Vec::new());
        while at < file.len() {
            let [width, height, _, _, low, high] = file[at..at + 6].try_into().unwrap();
            characters.push(char::from_u32(u16::from_le_bytes([low, high]).into()).unwrap());
            at += 6 + usize::from(width) * usize::from(height);
        }
        for drawn in all() {
            let own = characters[drawn.place()].to_string();
            let texts = drawn.texts();
            assert!(texts.contains(&own.as_str()), "{drawn:?} is no {own}");
            // no blank or wide character: those are not looked for one by one
            assert!(texts.iter().all(|text| text.chars().all(|c| width::of(c) == 1)));
        }
    }

    #[test]
    fn the_largest_drawing_that_fits_the_cell_is_taken() {
        for (cell, side) in [
            ((11, 23), None),
            ((10, 22), None),
            ((11, 40), None),
            ((40, 23), None),
            ((12, 24), Some(16)),
            ((13, 27), Some(16)),
            ((14, 27), Some(16)),
            ((14, 28), Some(20)),
            ((16, 31), Some(20)),
            ((16, 32), Some(22)),
            ((16, 35), Some(22)),
            ((16, 36), Some(24)),
            ((19, 40), Some(24)),
            ((20, 40), Some(28)),
            ((60, 120), Some(28)),
        ] {
            let found = Set::fitting(cell).map(|set| set.icons[0].mask.height);
            assert_eq!(found, side, "{cell:?}");
            assert_eq!(fit(cell), side.is_some());
        }
    }

    #[test]
    fn an_app_gets_the_drawing_of_a_sign_for_its_own_pictures() {
        let mask = Sign::Folder.mask(Size::new(12, 24)).unwrap();
        let place = Drawn::Sign(Sign::Folder).place();
        assert!(std::ptr::eq(mask, &SETS[0].icons[place].mask));
        assert_eq!(Sign::Folder.mask(Size::new(70_000, 70_000)).unwrap().height, 28);
        assert!(Sign::Folder.mask(Size::new(8, 16)).is_none());
        assert!(Sign::Folder.mask(Size::new(-12, 24)).is_none());
    }

    #[test]
    fn a_sign_lies_in_the_middle_of_its_cells_and_reaches_into_those_beside_them() {
        let place = |drawn, area, by, cell| {
            let shape = shape(drawn, (area, by), cell).unwrap();
            (shape.area, shape.mask.cells, [shape.mask.x, shape.mask.y])
        };
        let one = Rect::new(5, 3, 1, 1);
        // 16 pixels in a cell of 12 and 13: two on either side, and the odd one to the right
        let gear = Drawn::Sign(Sign::Settings);
        let round = Rect::new(4, 3, 3, 1);
        assert_eq!(place(gear, one, 0, (12, 24)), (round, one, [10, 4]));
        assert_eq!(place(gear, one, 0, (13, 27)), (round, one, [11, 5]));
        // a small one stays in its cell, also in the middle of three
        let close = Drawn::Sign(Sign::Close);
        assert_eq!(place(close, one, 0, (12, 24)), (one, one, [-2, 4]));
        assert_eq!(place(close, Rect::new(4, 3, 3, 1), 0, (12, 24)), (one, one, [-2, 4]));
        assert_eq!(place(close, Rect::new(5, 3, 2, 1), 2, (12, 24)).2, [6, 4]);
        // a box takes the whole of `[x]`, however small it is
        let three = Rect::new(4, 3, 3, 1);
        let ticked = Drawn::Sign(Sign::Check(true));
        assert_eq!(place(ticked, three, 0, (12, 24)), (three, three, [10, 4]));
        // nothing where there is no row for it
        assert_eq!(shape(gear, (Rect::new(5, 3, 1, 2), 0), (12, 24)), None);
        assert_eq!(shape(gear, (one, 0), (11, 23)), None);
        assert!(shape(gear, (Rect::new(i32::MAX, 0, i32::MAX, 1), 0), (12, 24)).is_none());
    }
}
