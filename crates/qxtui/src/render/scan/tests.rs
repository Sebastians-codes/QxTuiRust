use super::*;
use crate::Color;
use crate::render::Style;

struct Random(u64);

impl Random {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(1);
        (self.0 >> 33) % n
    }

    /// Cells that are simple and not, about the limit and with every flag.
    fn cell(&mut self) -> Cell {
        let colours = [Color::DEFAULT, Color::palette(0), Color::rgb(255, 255, 255)];
        let colour = |r: &mut Self| colours[r.below(3) as usize];
        let (fg, bg) = (colour(self), colour(self));
        let chars = [' ', 'a', '\u{10FF}', '\u{1100}', '\u{2500}', '中', '\u{10FFFF}'];
        let mut cell = match self.below(12) {
            0 => Cell::pad(fg, bg),
            1 => Cell::image(self.below(1024) as u32, self.below(1024) as u32, fg, bg),
            _ => Cell::new(chars[self.below(chars.len() as u64) as usize], fg, bg),
        };
        cell.set_style(Style::from_bits(if self.below(3) == 0 { 0xFF } else { 0 }));
        cell
    }

    fn change(&mut self, cell: &mut Cell) {
        match self.below(4) {
            0 => cell.fg = Color::palette(7),
            1 => cell.bg = Color::rgb(0, 0, 1),
            2 => cell.underline = Color::palette(1),
            _ => cell.set_style(Style::from_bits(cell.style().bits() ^ 0x80)),
        }
    }
}

/// The run as the plainest code finds it.
fn counted<const SIMPLE: bool>(a: &[Cell], b: &[Cell]) -> usize {
    a.iter().zip(b).take_while(|(x, y)| *x == *y && (!SIMPLE || x.is_simple())).count()
}

#[test]
fn runs_end_where_a_cell_by_cell_count_ends() {
    let mut r = Random(1);
    for round in 0..20_000 {
        let len = r.below(19) as usize;
        // mostly the same simple cells, so that runs get long
        let blank = Cell::new('x', Color::palette(2), Color::DEFAULT);
        let mut a = vec![blank; len];
        for cell in &mut a {
            if r.below(12) == 0 {
                *cell = r.cell();
            }
        }
        let mut b = a.clone();
        for cell in &mut b {
            if r.below(14) == 0 {
                r.change(cell);
            }
        }
        // from any place, as the callers start them
        let from = r.below(len as u64 + 1) as usize;
        let (a, b) = (&a[from..], &b[from..]);
        assert_eq!(equal_run(a, b), counted::<false>(a, b), "round {round}: {a:?} {b:?}");
        assert_eq!(unchanged_simple_run(a, b), counted::<true>(a, b), "round {round}: {a:?} {b:?}");
    }
}

#[test]
fn changed_runs_end_at_a_like_cell_or_one_past_the_first_plane() {
    let mut r = Random(7);
    let mut long = 0;
    for round in 0..20_000 {
        let a: Vec<Cell> = (0..r.below(19))
            .map(|_| match r.below(10) {
                0 => r.cell(),
                _ => Cell::new('\u{FFFF}', Color::palette(2), Color::DEFAULT),
            })
            .collect();
        let mut b = a.clone();
        for cell in &mut b {
            if r.below(10) != 0 {
                r.change(cell);
            }
        }
        let from = r.below(a.len() as u64 + 1) as usize;
        let (a, b) = (&a[from..], &b[from..]);
        let plain = changed_portable(a, b);
        assert_eq!(changed_run(a, b), plain, "round {round}: {a:?} {b:?}");
        long += usize::from(plain > 2 * BLOCK);
    }
    assert!(long > 500, "{long}");
}

#[test]
fn the_next_marked_row_is_the_one_a_plain_search_finds() {
    let mut r = Random(3);
    for round in 0..20_000 {
        let few = 1 + r.below(60);
        let rows: Vec<bool> = (0..r.below(70)).map(|_| r.below(few) == 0).collect();
        let from = r.below(rows.len() as u64 + 1) as usize;
        let plain = (from..rows.len()).find(|&y| rows[y]).unwrap_or(rows.len());
        assert_eq!(next_marked(&rows, from), plain, "round {round}: from {from} in {rows:?}");
    }
}

#[test]
fn both_block_comparisons_agree() {
    let mut r = Random(2);
    for round in 0..20_000 {
        let a: [Cell; BLOCK] = std::array::from_fn(|_| r.cell());
        let mut b = a;
        for cell in &mut b {
            if r.below(5) == 0 {
                r.change(cell);
            }
        }
        assert_eq!(block::<false>(&a, &b), portable::<false>(&a, &b), "round {round}");
        assert_eq!(block::<true>(&a, &b), portable::<true>(&a, &b), "round {round}");
    }
}

#[test]
fn a_block_of_one_cell_is_told_from_one_with_another_in_it() {
    let mut r = Random(6);
    for _ in 0..20_000 {
        let cell = r.cell();
        let mut block = [cell; BLOCK];
        assert!(all_are(&block, &cell));
        let place = r.below(BLOCK as u64) as usize;
        r.change(&mut block[place]);
        assert_eq!(all_are(&block, &cell), block[place] == cell);
    }
}
