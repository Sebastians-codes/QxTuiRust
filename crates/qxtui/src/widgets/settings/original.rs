//! The page in the original's look.

use std::fmt::Write as _;

use crate::core::canvas::Canvas;
use crate::core::theme::ThemeRole;
use crate::core::{App, View};
use crate::render::frame::BoxStyle;
use crate::render::{TextStyle, text, width};
use crate::{Color, Rect};

use super::{Control, Entry, Press, RowKind, SettingsView, fill, pieces, plain};

/// Dark text on the accent background.
const DARK: Color = Color::palette(232);
const HINT: &str = "↑↓ move  ←→ change  Space toggle  Esc close";

impl<A: App> SettingsView<A> {
    fn paint_search(&self, canvas: &mut Canvas<'_>, inner: Rect) {
        let (bg, border) = (canvas.color(ThemeRole::PanelBg), canvas.color(ThemeRole::Border));
        let Rect { x, y, w, .. } = inner;
        let typed = !self.filter.is_empty();
        let hint = width::of_text(HINT);
        let show_hint = w - hint > 30;
        let mark = if typed { ThemeRole::Accent } else { ThemeRole::Dim };
        canvas.text(x + 1, y, "⌕", plain(canvas.color(mark), bg));
        if typed {
            let room = w - 6 - if show_hint { hint } else { 0 };
            let style = plain(canvas.color(ThemeRole::Title), bg);
            let (kept, tail) = text::ellipsized(&self.filter, room);
            canvas.text(x + 3, y, kept, style);
            if !tail.is_empty() {
                canvas.text(x + 3 + width::of_text(kept), y, tail, style);
            }
            let before = width::of_text(&self.filter);
            let caret = x + 3 + before;
            if caret < x + w {
                canvas.text(caret, y, "▏", plain(canvas.color(ThemeRole::Accent), bg));
            }
        } else {
            canvas.text(x + 3, y, "Search settings", plain(canvas.color(ThemeRole::Faint), bg));
        }
        if show_hint {
            canvas.text(x + w - hint - 1, y, HINT, plain(canvas.color(ThemeRole::Faint), bg));
        }
        for x in x..x + w {
            canvas.text(x, y + 1, "─", plain(border, bg));
        }
    }

    /// The sections down the left of `body`, those the search leaves something of.
    fn paint_sections(&mut self, canvas: &mut Canvas<'_>, body: Rect, width: i32) {
        let bg = canvas.color(ThemeRole::PanelBg);
        let current = self.shown.get(self.selected).map(|e| e.section);
        let mut y = body.y + 1;
        let mut at = 0;
        while at < self.shown.len() && y < body.bottom() {
            let section = self.shown[at].section;
            let on = current == Some(section);
            let row_bg = if on { canvas.color(ThemeRole::Field) } else { bg };
            if on {
                let text = canvas.color(ThemeRole::Text);
                fill(canvas, Rect::new(body.x, y, width, 1), text, row_bg);
                canvas.text(body.x, y, "▎", plain(canvas.color(ThemeRole::Accent), row_bg));
            }
            let role = if on { ThemeRole::Title } else { ThemeRole::Text };
            let style = TextStyle { fg: canvas.color(role), bg: row_bg, bold: on };
            canvas.text_fit(body.x + 2, y, width - 3, &self.sections[section].title, style);
            self.presses.push((Rect::new(body.x, y, width, 1), Press::Choose(at)));
            y += 1;
            while at < self.shown.len() && self.shown[at].section == section {
                at += 1;
            }
        }
        let border = canvas.color(ThemeRole::Border);
        for y in body.y..body.bottom() {
            canvas.text(body.x + width, y, "│", plain(border, bg));
        }
    }

    /// Draws a setting's control at the right end of `span`, its row from where the list
    /// begins, and says where the control starts.
    fn paint_control(
        &mut self,
        cx: &View<'_, A>,
        canvas: &mut Canvas<'_>,
        entry: Entry,
        span: Rect,
        selected: bool,
    ) -> i32 {
        let (left, right, y) = (span.x, span.right(), span.y);
        let accent = canvas.color(ThemeRole::Accent);
        let track = canvas.color(ThemeRole::Faint);
        let text = canvas.color(ThemeRole::Text);
        let title = canvas.color(ThemeRole::Title);
        let value_fg = if selected { title } else { text };
        let setting = &self.sections[entry.section].items[entry.item];
        match &setting.control {
            // a switch: the knob at the left on a grey track, at the right on the accent
            Control::Toggle { get, .. } => {
                let on = get(cx.app);
                let x = right - 5;
                let style = TextStyle {
                    fg: if on { DARK } else { text },
                    bg: if on { accent } else { track },
                    bold: true,
                };
                canvas.text(x, y, if on { "   ● " } else { " ●   " }, style);
                self.presses.push((Rect::new(x, y, 5, 1), Press::Flip(entry)));
                x
            }
            Control::Choice { options, get, .. } => {
                let current = get(cx.app).min(options.len().saturating_sub(1));
                let strip = options.iter().map(|o| width::of_text(o) + 3).sum::<i32>() - 1;
                let strip = strip.max(0);
                if strip > ((right - left) / 2).max(24) {
                    let value = options.get(current).map_or("", String::as_str);
                    // both arrows look live, though one does nothing at either end
                    let back = (true, Press::Cycle(entry, current, false));
                    let forth = (true, Press::Cycle(entry, current, true));
                    return paint_cycler(
                        canvas,
                        &mut self.presses,
                        &mut self.line,
                        value,
                        value_fg,
                        (right, y),
                        [back, forth],
                    );
                }
                let start = right - strip;
                let mut x = start;
                let dim = canvas.color(ThemeRole::Dim);
                for (i, option) in options.iter().enumerate() {
                    let on = i == current;
                    let fg = if on { DARK } else { value_fg };
                    let style = TextStyle { fg, bg: if on { accent } else { track }, bold: on };
                    let wide = width::of_text(option) + 2;
                    pieces(canvas, &mut self.line, x, y, &[" ", option, " "], style);
                    self.presses.push((Rect::new(x, y, wide, 1), Press::Pick(entry, i)));
                    x += wide;
                    if i + 1 < options.len() {
                        let edge = if on || i + 1 == current { " " } else { "│" };
                        canvas.text(x, y, edge, plain(dim, track));
                        x += 1;
                    }
                }
                start
            }
            Control::Number { min, max, unit, get, .. } => {
                let now = get(cx.app);
                self.number.clear();
                // a String takes any write
                let _ = match unit {
                    Some(unit) => write!(self.number, "{now} {unit}"),
                    None => write!(self.number, "{now}"),
                };
                let back = (now > *min, Press::Step(entry, false));
                let forth = (now < *max, Press::Step(entry, true));
                paint_cycler(
                    canvas,
                    &mut self.presses,
                    &mut self.line,
                    &self.number,
                    value_fg,
                    (right, y),
                    [back, forth],
                )
            }
            Control::List { options, get, .. } => {
                let current = get(cx.app).min(options.len().saturating_sub(1));
                let value = options.get(current).map_or("", String::as_str);
                let back = (true, Press::Cycle(entry, current, false));
                let forth = (true, Press::Cycle(entry, current, true));
                let line = &mut self.line;
                paint_cycler(
                    canvas,
                    &mut self.presses,
                    line,
                    value,
                    value_fg,
                    (right, y),
                    [back, forth],
                )
            }
            Control::Action { label, .. } => {
                let wide = width::of_text(label) + 2;
                let x = right - wide;
                let style = TextStyle {
                    fg: if selected { DARK } else { title },
                    bg: if selected { accent } else { track },
                    bold: selected,
                };
                pieces(canvas, &mut self.line, x, y, &[" ", label, " "], style);
                self.presses.push((Rect::new(x, y, wide, 1), Press::Run(entry)));
                x
            }
        }
    }

    /// The settings on the right: the rows of `list` in view.
    fn paint_list(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>, list: Rect) {
        let bg = canvas.color(ThemeRole::PanelBg);
        let height = usize::try_from(list.h).unwrap_or(0);
        self.lay_rows(list.w, true);
        self.keep_in_view(height, None);
        self.scroll = self.scroll.min(self.rows.len().saturating_sub(height));
        let drawn = Rect::new(list.x - 1, list.y, list.w + 2, list.h);
        let mut canvas = canvas.clipped(drawn);
        canvas.scrolls(drawn, self.scroll as i32);
        let end = self.rows.len().min(self.scroll + height);
        for r in self.scroll..end {
            let y = list.y + (r - self.scroll) as i32;
            let entry = self.rows[r].entry;
            let selected = entry == Some(self.selected)
                && matches!(self.rows[r].kind, RowKind::Title | RowKind::Description(_));
            let row_bg = if selected { canvas.color(ThemeRole::Field) } else { bg };
            if selected {
                let text = canvas.color(ThemeRole::Text);
                fill(&mut canvas, Rect::new(list.x - 1, y, list.w + 1, 1), text, row_bg);
                canvas.text(list.x - 1, y, "▎", plain(canvas.color(ThemeRole::Accent), row_bg));
            }
            let Some(at) = entry else { continue };
            let entry = self.shown[at];
            match self.rows[r].kind {
                RowKind::Section => {
                    let fg = canvas.color(ThemeRole::Accent);
                    let title = &self.sections[entry.section].title;
                    canvas.text(list.x + 1, y, title, TextStyle { fg, bg, bold: true });
                }
                RowKind::Title => {
                    let span = Rect::new(list.x - 1, y, list.w, 1);
                    let control = self.paint_control(cx, &mut canvas, entry, span, selected);
                    let role = if selected { ThemeRole::Title } else { ThemeRole::Text };
                    let style = TextStyle { fg: canvas.color(role), bg: row_bg, bold: true };
                    let room = (control - list.x - 3).max(0);
                    let title = &self.sections[entry.section].items[entry.item].title;
                    canvas.text_fit(list.x + 1, y, room, title, style);
                    // a press on the row left of its control chooses it
                    let row = Rect::new(list.x - 1, y, control - list.x, 1);
                    self.under.push((row, Press::Choose(at)));
                }
                RowKind::Description(ref bytes) => {
                    let setting = &self.sections[entry.section].items[entry.item];
                    let line = setting.description.as_deref().map_or("", |d| &d[bytes.clone()]);
                    let style = plain(canvas.color(ThemeRole::Dim), row_bg);
                    canvas.text(list.x + 1, y, line, style);
                    let row = Rect::new(list.x - 1, y, list.w + 1, 1);
                    self.under.push((row, Press::Choose(at)));
                }
                RowKind::Gap | RowKind::Head | RowKind::Control | RowKind::Choices(_) => {}
            }
        }
    }

    pub(super) fn paint_original(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let screen = canvas.bounds();
        let b = if self.over { self.box_in(screen) } else { screen };
        let bg = canvas.color(ThemeRole::PanelBg);
        let text_fg = canvas.color(ThemeRole::Text);
        fill(canvas, b, text_fg, bg);
        let mut canvas = canvas.clipped(b);
        let canvas = &mut canvas;
        let border = canvas.color(ThemeRole::Border);
        let mut inner = b;
        if self.over {
            canvas.frame_clipped(b, &BoxStyle::ROUNDED, Some(border), None, None);
            let title = TextStyle { fg: canvas.color(ThemeRole::Title), bg, bold: true };
            pieces(canvas, &mut self.line, b.x + 2, b.y, &[" ", &self.title, " "], title);
            const CLOSE: &str = " × ";
            let x = b.right() - 4;
            canvas.text(x, b.y, CLOSE, plain(canvas.color(ThemeRole::Dim), bg));
            self.presses.push((Rect::new(x, b.y, 3, 1), Press::Close));
            inner = Rect::new(b.x + 1, b.y + 1, b.w - 2, b.h - 2);
        }
        if inner.w < 10 || inner.h < 4 {
            return;
        }

        // the rows the search line and the rule under it take
        let head = if self.search { 2 } else { 0 };
        if self.search {
            self.paint_search(canvas, inner);
            if self.over {
                canvas.text(b.x, inner.y + 1, "├", plain(border, bg));
                canvas.text(b.right() - 1, inner.y + 1, "┤", plain(border, bg));
            }
        }

        self.selected = self.selected.min(self.shown.len().saturating_sub(1));
        let body = Rect::new(inner.x, inner.y + head, inner.w, inner.h - head);
        let mut left = 0;
        if self.sections_width > 0 && inner.w > self.sections_width.saturating_add(30) {
            left = self.sections_width;
            self.paint_sections(canvas, body, left);
            if self.over {
                // where the line between the two leaves what is above them
                let above = inner.y + head - 1;
                canvas.text(inner.x + left, above, "┬", plain(border, bg));
                canvas.text(inner.x + left, b.bottom() - 1, "┴", plain(border, bg));
            }
            left += 1;
        }

        self.list = Rect::new(inner.x + left + 1, body.y, inner.w - left - 2, body.h);
        if self.shown.is_empty() {
            let style = plain(canvas.color(ThemeRole::Dim), bg);
            let (x, y) = (self.list.x + 1, body.y + 1);
            self.line.clear();
            self.line.extend(["No settings match \"", &self.filter, "\""]);
            canvas.text(x, y, &self.line, style);
            return;
        }
        self.paint_list(cx, canvas, self.list);

        // where the list is, when it is longer than the view
        let height = usize::try_from(body.h).unwrap_or(0);
        if self.rows.len() > height {
            let thumb = (height * height / self.rows.len()).max(1);
            let top = (height - thumb) * self.scroll / (self.rows.len() - height);
            let style = plain(canvas.color(ThemeRole::Faint), bg);
            for y in top..top + thumb {
                canvas.text(inner.right() - 1, body.y + y as i32, "▐", style);
            }
        }
    }
}

/// ‹ value › ending before `right`, the value at least a few columns wide; answers where it
/// starts. Each arrow says whether it leads anywhere and what a press on it does.
fn paint_cycler(
    canvas: &mut Canvas<'_>,
    presses: &mut Vec<(Rect, Press)>,
    line: &mut String,
    value: &str,
    value_fg: Color,
    (right, y): (i32, i32),
    [(can_back, back), (can_forth, forth)]: [(bool, Press); 2],
) -> i32 {
    const LEAST: i32 = 4;
    let track = canvas.color(ThemeRole::Faint);
    let text = canvas.color(ThemeRole::Text);
    let columns = width::of_text(value);
    let wide = columns.max(LEAST);
    // centred, the odd column before it
    let before = if columns < LEAST { (LEAST - columns + 1) / 2 } else { 0 };
    let x = right - (wide + 6);
    let arrow = |can: bool| plain(if can { text } else { track }, track);
    canvas.text(x, y, " ‹ ", arrow(can_back));
    let style = TextStyle { fg: value_fg, bg: track, bold: true };
    // at most three blanks to either side of the shortest values
    const BLANKS: &str = "    ";
    let blanks = |count: i32| &BLANKS[..usize::try_from(count).unwrap_or(0)];
    let after = wide - before - columns;
    pieces(canvas, line, x + 3, y, &[blanks(before), value, blanks(after)], style);
    canvas.text(x + 3 + wide, y, " › ", arrow(can_forth));
    presses.push((Rect::new(x, y, 3, 1), back));
    presses.push((Rect::new(x + 3 + wide, y, 3, 1), forth));
    x
}
