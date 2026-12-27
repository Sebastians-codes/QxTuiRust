//! Painting a laid-out Markdown text in a theme's colours.

use std::ops::Range;

use super::theme::{Theme, ThemeRole};
use crate::render::{Cell, CellBuffer, Style, TextStyle, width};
use crate::text::markdown::{Attr, Layout, Piece};
use crate::text::syntax::TokenKind;
use crate::{Color, Rect};

/// Paints the lines numbered `lines` from `at` down, within `clip`, on the background `bg`.
/// Headings take the title colour, code spans the colour named
/// `markdown.code` (the accent unless set), fenced blocks the code colours on
/// `markdown.codeBlock`, links the link colour, quotes and bullets the dim one, rules and
/// table lines the border's.
pub fn paint(
    layout: &Layout,
    buffer: &mut CellBuffer,
    clip: Rect,
    at: (i32, i32),
    lines: Range<usize>,
    theme: &Theme,
    bg: Color,
) {
    let (x, y) = at;
    let code = theme.named("markdown.code", ThemeRole::Accent);
    let code_bg = theme.named("markdown.codeBlock", ThemeRole::Field);
    let shown = layout.lines().iter().skip(lines.start).take(lines.len());
    for (row, line) in shown.enumerate() {
        let ly = y.saturating_add(row as i32);
        if ly < clip.y || ly >= clip.bottom() {
            continue;
        }
        let mut line_bg = bg;
        if line.code_block && !code_bg.is_default() && code_bg != bg {
            line_bg = code_bg;
            let left = x.max(clip.x);
            let right = x.saturating_add(layout.width()).min(clip.right());
            buffer.fill_rect(
                Rect::new(left, ly, right.saturating_sub(left), 1),
                Cell::new(' ', theme.text, code_bg),
            );
        }
        let mut cx = x;
        for piece in &line.pieces {
            let (fg, bold, style, strike) = look(piece, theme, code);
            let w = width::of_text(&piece.text);
            let text = TextStyle { fg, bg: line_bg, bold };
            buffer.write_text_clipped(clip, cx, ly, &piece.text, text);
            let add = if strike { style | Style::STRIKE } else { style };
            if add != Style::NONE {
                for k in cx.max(clip.x)..cx.saturating_add(w).min(clip.right()) {
                    let Some(cell) = buffer.get_mut(k, ly) else { continue };
                    if !piece.attr.has(Attr::LINK) && !cell.is_pad() && cell.ch() == ' ' {
                        continue;
                    }
                    cell.set_style(cell.style() | add);
                }
            }
            cx = cx.saturating_add(w);
        }
    }
}

/// A piece's colour, boldness, other styles and whether it is struck through.
fn look(piece: &Piece, theme: &Theme, code: Color) -> (Color, bool, Style, bool) {
    let a = piece.attr;
    let block = a.has(Attr::CODE_BLOCK);
    let fg = if block {
        theme.syntax_color(piece.token)
    } else if a.has(Attr::RULE) {
        theme.border
    } else if a.has(Attr::MUTED) {
        theme.dim
    } else if a.has(Attr::LINK) {
        theme.syntax_color(TokenKind::Link)
    } else if a.has(Attr::CODE) {
        code
    } else if a.has(Attr::HEADING) {
        if piece.level <= 2 { theme.title } else { theme.accent }
    } else if a.has(Attr::QUOTE) {
        theme.dim
    } else {
        theme.text
    };
    let bold = a.has(Attr::BOLD | Attr::HEADING) || block && piece.token.bold();
    let mut style = Style::NONE;
    if a.has(Attr::ITALIC) {
        style = style | Style::ITALIC;
    }
    if a.has(Attr::LINK) || a.has(Attr::HEADING) && piece.level == 1 {
        style = style | Style::UNDERLINE;
    }
    if block && let Some(syntax) = &theme.syntax {
        style = style | syntax.style(piece.token);
    }
    (fg, bold, style, a.has(Attr::STRIKE))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::markdown::parse;

    fn painted(markdown: &str, width: i32, height: i32, theme: &Theme) -> CellBuffer {
        let layout = parse(markdown).layout(width);
        let mut buffer = CellBuffer::new(width, height);
        let clip = Rect::new(0, 0, width, height);
        paint(&layout, &mut buffer, clip, (0, 0), 0..height as usize, theme, Color::DEFAULT);
        buffer
    }

    fn cell(buffer: &CellBuffer, x: i32, y: i32) -> Cell {
        *buffer.get(x, y).expect("in the buffer")
    }

    #[test]
    fn each_kind_gets_its_look() {
        let theme = Theme::NIGHT_RGB;
        let buffer = painted("# Head\n\n**b** *i* `c` [l](u) ~~s~~", 30, 3, &theme);
        assert_eq!(cell(&buffer, 0, 0).fg, theme.title);
        assert!(cell(&buffer, 0, 0).style().has(Style::BOLD));
        assert!(cell(&buffer, 0, 2).style().has(Style::BOLD));
        assert!(cell(&buffer, 2, 2).style().has(Style::ITALIC));
        assert_eq!(cell(&buffer, 4, 2).fg, theme.accent);
        assert_eq!(cell(&buffer, 6, 2).fg, theme.syntax_color(TokenKind::Link));
        assert!(cell(&buffer, 6, 2).style().has(Style::UNDERLINE));
        assert!(cell(&buffer, 8, 2).style().has(Style::STRIKE));
        let named = theme.with("markdown.code", Color::palette(7));
        assert_eq!(cell(&painted("`c`", 10, 1, &named), 0, 0).fg, Color::palette(7));
    }

    #[test]
    fn fenced_code_is_highlighted_with_blocks_carried_across_lines() {
        let theme = Theme::NIGHT_RGB;
        let text = "text\n```rust\nfn main() { /* a\nb */ let x = 1; }\n```\nafter";
        let layout = parse(text).layout(40);
        assert_eq!(layout.lines()[2].text(), "  fn main() { /* a");
        assert_eq!(layout.lines().last().map(|line| line.text()).as_deref(), Some("after"));
        let buffer = painted(text, 40, 8, &theme);
        assert_eq!(cell(&buffer, 2, 2).fg, theme.syntax_color(TokenKind::Keyword));
        assert_eq!(cell(&buffer, 2, 3).fg, theme.syntax_color(TokenKind::Comment));
        assert_eq!(cell(&buffer, 7, 3).fg, theme.syntax_color(TokenKind::Keyword));
    }

    #[test]
    fn places_at_the_ends_of_i32_paint_without_overflow() {
        let layout = parse("**bold** and [link](u)\n\n```\nfn main() {}\n```").layout(20);
        let (lo, hi) = (i32::MIN, i32::MAX);
        let clips = [
            Rect::new(0, 0, 10, 10),
            Rect::new(100, 0, 5, 5),
            Rect::new(5, 5, hi, hi),
            Rect::new(lo, lo, hi, hi),
        ];
        let mut buffer = CellBuffer::new(10, 10);
        for x in [lo, lo + 5, hi - 5, hi] {
            for y in [lo, 0, hi] {
                for clip in clips {
                    let theme = &Theme::NIGHT;
                    paint(&layout, &mut buffer, clip, (x, y), 0..99, theme, Color::DEFAULT);
                }
            }
        }
    }

    #[test]
    fn nothing_is_painted_outside_the_clip() {
        let theme = Theme::NIGHT;
        let layout = parse("```\ncode\n```\n\n*i*").layout(10);
        let mut buffer = CellBuffer::new(20, 4);
        let clip = Rect::new(4, 1, 3, 1);
        paint(&layout, &mut buffer, clip, (0, 0), 0..4, &theme, Color::DEFAULT);
        for y in 0..4 {
            for x in 0..20 {
                if !(4..7).contains(&x) || y != 1 {
                    assert!(cell(&buffer, x, y) == Cell::EMPTY, "({x}, {y})");
                }
            }
        }
    }
}
