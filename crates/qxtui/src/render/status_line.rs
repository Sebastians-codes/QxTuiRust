//! A status line: pieces on the left and pieces on the right, never drawn over each other.

use std::borrow::Cow;
use std::cmp::Reverse;

use super::chars::one_line;
use super::{Cell, CellBuffer, TextStyle, text, width};
use crate::{Color, Rect};

/// One piece of a status line. When the line is too narrow for everything, the pieces with the
/// lowest priority give way first: one that may shrink is cut short with `…` (down to
/// `min_width`), any other, or one that would have to be cut shorter still, goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusItem {
    pub text: String,
    /// Default: the line's.
    pub fg: Color,
    /// Default: the line's.
    pub bg: Color,
    pub bold: bool,
    pub priority: i32,
    pub shrink: bool,
    /// The fewest columns a shrinking piece is cut to before it is dropped.
    pub min_width: i32,
}

impl StatusItem {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            fg: Color::DEFAULT,
            bg: Color::DEFAULT,
            bold: false,
            priority: 0,
            shrink: false,
            min_width: 6,
        }
    }
}

/// A piece that is shown, and its text as it will be drawn.
pub type Shown<'a> = (&'a StatusItem, Cow<'a, str>);

#[derive(Clone, Copy, Debug)]
pub struct StatusLine<'a> {
    pub left: &'a [StatusItem],
    pub right: &'a [StatusItem],
    pub fg: Color,
    pub bg: Color,
    /// The columns kept free between the two sides.
    pub gap: i32,
}

impl Default for StatusLine<'_> {
    fn default() -> Self {
        Self { left: &[], right: &[], fg: Color::DEFAULT, bg: Color::DEFAULT, gap: 1 }
    }
}

impl<'a> StatusLine<'a> {
    /// Paints the line at (x, y), `width` columns wide, inside `clip`; answers the columns left
    /// empty between the two sides.
    pub fn paint(&self, buf: &mut CellBuffer, clip: Rect, x: i32, y: i32, width: i32) -> i32 {
        if width <= 0 {
            return 0;
        }
        let blank = Cell::new(' ', self.fg, self.bg);
        buf.fill_rect(Rect::new(x, y, width, 1).intersect(clip), blank);
        let columns = |items: &[StatusItem]| -> i32 {
            items.iter().map(|i| width::of_text(&i.text)).fold(0, i32::saturating_add)
        };
        let has_text = |items: &[StatusItem]| items.iter().any(|i| !i.text.is_empty());
        let (left, right) = (columns(self.left), columns(self.right));
        let gap = if has_text(self.left) && has_text(self.right) { self.gap } else { 0 };
        // everything fits (the usual case): painted as given, nothing made to fit it
        if left.saturating_add(right).saturating_add(gap) <= width {
            let as_given = |i: &'a StatusItem| (i, i.text.as_str());
            let end = self.run(buf, clip, x, y, self.left.iter().map(as_given));
            let start = x.saturating_add(width - right);
            self.run(buf, clip, start, y, self.right.iter().map(as_given));
            return start.saturating_sub(end);
        }
        let (l, r) = self.fit(width);
        let end = self.run(buf, clip, x, y, l.iter().map(|(i, t)| (*i, &**t)));
        let right = r.iter().map(|(_, t)| width::of_text(t)).sum::<i32>();
        let start = x.saturating_add(width).saturating_sub(right);
        self.run(buf, clip, start, y, r.iter().map(|(i, t)| (*i, &**t)));
        start.saturating_sub(end)
    }

    /// Draws pieces one after another from `x`; answers the column after the last.
    fn run<'t>(
        &self,
        buf: &mut CellBuffer,
        clip: Rect,
        mut x: i32,
        y: i32,
        pieces: impl Iterator<Item = (&'t StatusItem, &'t str)>,
    ) -> i32 {
        for (item, text) in pieces.filter(|(item, _)| !item.text.is_empty()) {
            let own = |c: Color, line| if c.is_default() { line } else { c };
            let style =
                TextStyle { fg: own(item.fg, self.fg), bg: own(item.bg, self.bg), bold: item.bold };
            buf.write_text_clipped(clip, x, y, &one_line(text), style);
            x = x.saturating_add(width::of_text(text));
        }
        x
    }

    /// What is shown of each side at a width: the pieces kept, in order.
    pub fn fit(&self, width: i32) -> (Vec<Shown<'a>>, Vec<Shown<'a>>) {
        let shown = |items: &'a [StatusItem]| -> Vec<Option<Cow<'a, str>>> {
            let text = |i: &'a StatusItem| (!i.text.is_empty()).then(|| Cow::Borrowed(&*i.text));
            items.iter().map(text).collect()
        };
        let mut sides = [shown(self.left), shown(self.right)];
        let items = [self.left, self.right];

        // the lowest priority gives way first. On a tie a shrinking piece goes first, then the
        // right side's pieces, then the left side's from its outer end: the middle of the line
        // empties first
        let mut order: Vec<(usize, usize)> =
            (0..2).flat_map(|side| (0..items[side].len()).map(move |i| (side, i))).collect();
        order.sort_by_key(|&(side, i)| {
            let item = &items[side][i];
            let rank = if side == 0 { -(i as i64) } else { i as i64 };
            (item.priority, Reverse(item.shrink), side == 0, rank)
        });
        for (side, i) in order {
            let used: i64 =
                sides.iter().flatten().flatten().map(|t| i64::from(width::of_text(t))).sum();
            let both = sides.iter().all(|s| s.iter().any(Option::is_some));
            let over = used + if both { i64::from(self.gap) } else { 0 } - i64::from(width);
            if over <= 0 {
                break;
            }
            let Some(now) = &sides[side][i] else { continue };
            let item = &items[side][i];
            let columns = i64::from(width::of_text(now));
            let left = columns - over;
            sides[side][i] =
                (item.shrink && left >= i64::from(item.min_width).min(columns)).then(|| {
                    let max = left.clamp(0, i64::from(i32::MAX)) as i32;
                    Cow::Owned(text::ellipsize(now, max).into_owned())
                });
        }
        let [left, right] = sides;
        let kept = |items: &'a [StatusItem], texts: Vec<Option<Cow<'a, str>>>| {
            items.iter().zip(texts).filter_map(|(i, t)| Some((i, t?))).collect()
        };
        (kept(self.left, left), kept(self.right, right))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(text: &str, priority: i32) -> StatusItem {
        StatusItem { priority, ..StatusItem::new(text) }
    }

    fn shrinking(text: &str, priority: i32) -> StatusItem {
        StatusItem { shrink: true, ..item(text, priority) }
    }

    fn texts<'a>(shown: &'a [Shown<'_>]) -> Vec<&'a str> {
        shown.iter().map(|(_, t)| &**t).collect()
    }

    #[test]
    fn one_side_is_never_drawn_over_the_other() {
        let left = [
            item(" NORMAL ", 10),
            shrinking(" TextBuffer.cs ", 9),
            shrinking("src/Edq/Document/TextBuffer.cs", 1),
        ];
        let right = [
            item("LSP roslyn  ", 2),
            item("vim  ", 3),
            item("Ln 1, Col 1 ", 8),
            item("C#  UTF-8  LF ", 4),
        ];
        let line = StatusLine { left: &left, right: &right, ..StatusLine::default() };
        for width in [120, 80, 60, 40, 30, 20, 10] {
            let mut buf = CellBuffer::new(width, 1);
            let (l, r) = line.fit(width);
            let used: i32 = l.iter().chain(&r).map(|(_, t)| width::of_text(t)).sum();
            let gap = i32::from(!l.is_empty() && !r.is_empty());
            assert!(used + gap <= width, "{width}: {used}");
            line.paint(&mut buf, Rect::new(0, 0, width, 1), 0, 0, width);
        }
        let (l, r) = line.fit(80);
        assert_eq!((l.len(), r.len()), (3, 4));
        let (l, r) = line.fit(40);
        assert!(texts(&l).contains(&" NORMAL "));
        assert!(texts(&r).contains(&"Ln 1, Col 1 "));
        assert!(!texts(&r).contains(&"LSP roslyn  "));
        assert_eq!(texts(&line.fit(20).0)[0], " NORMAL ");
    }

    #[test]
    fn a_line_that_fits_is_painted_as_given() {
        let left = [item(" NORMAL ", 10), item("", 3), item(" a.cs ", 9)];
        let right = [item("Ln 1, Col 1 ", 8), item("C# ", 4)];
        let line = StatusLine { left: &left, right: &right, ..StatusLine::default() };
        let mut buf = CellBuffer::new(40, 1);
        let free = line.paint(&mut buf, Rect::new(0, 0, 40, 1), 0, 0, 40);
        let row: String = buf.cells().iter().map(Cell::ch).collect();
        assert_eq!(row, format!(" NORMAL  a.cs {}Ln 1, Col 1 C# ", " ".repeat(11)));
        assert_eq!(free, 11);
    }

    #[test]
    fn a_shrinking_piece_is_cut_before_it_is_dropped_and_after_lower_priorities_go() {
        let left = [shrinking("a-very-long-file-name.cs", 0)];
        let right = [item("Ln 1 ", 0)];
        let line = StatusLine { left: &left, right: &right, ..StatusLine::default() };
        let (l, r) = line.fit(20);
        assert_eq!(texts(&r), ["Ln 1 "]);
        assert!(texts(&l)[0].ends_with('…'));
        assert_eq!(width::of_text(texts(&l)[0]), 14);

        let left = [shrinking("TextBuffer.cs ", 90)];
        let right = [item("LSP roslyn ", 20), item("Ln 1 ", 95)];
        let line = StatusLine { left: &left, right: &right, ..StatusLine::default() };
        let (l, r) = line.fit(22);
        assert_eq!((texts(&l), texts(&r)), (vec!["TextBuffer.cs "], vec!["Ln 1 "]));
    }

    #[test]
    fn a_tab_is_one_blank_of_a_piece() {
        let left = [item("a\tb", 1)];
        let right = [item("cd", 1)];
        let line = StatusLine { left: &left, right: &right, ..StatusLine::default() };
        let mut buf = CellBuffer::new(6, 1);
        assert_eq!(line.paint(&mut buf, Rect::new(0, 0, 6, 1), 0, 0, 6), 1);
        let row: String = buf.cells().iter().map(Cell::ch).collect();
        assert_eq!(row, "a b cd");
    }

    #[test]
    fn the_background_stays_within_the_line_and_the_clip() {
        let bg = Color::palette(4);
        let line = StatusLine { bg, ..StatusLine::default() };
        let mut buf = CellBuffer::new(12, 3);
        line.paint(&mut buf, Rect::new(4, 0, 8, 1), 1, 0, 6);
        line.paint(&mut buf, Rect::new(0, 0, 12, 1), 0, 2, 6);
        // wholly left of its clip: nothing filled, the row not dirty
        buf.clear_dirty();
        line.paint(&mut buf, Rect::new(8, 1, 4, 1), 0, 1, 6);
        assert!(!buf.row_dirty()[1]);
        let filled: Vec<usize> = (0..36).filter(|&i| buf.cells()[i].bg == bg).collect();
        assert_eq!(filled, [4, 5, 6]);
    }
}
