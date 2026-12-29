//! The painters of `render` on a widget's surface: the same cells as on the buffer, and where
//! shapes are drawn the parts that go under them.

use super::{Canvas, Part, PartState};
use crate::render::RingHistory;
use crate::render::bar::Bar;
use crate::render::sparkline::Sparkline;
use crate::render::status_line::StatusLine;
use crate::{Color, Rect};

impl Canvas<'_> {
    /// [`Bar::draw`] at (x, y): as shapes a rounded track, filled to the sixteenth of a column.
    pub fn bar(&mut self, bar: &Bar, x: i32, y: i32, width: i32, fraction: f64) {
        if width <= 0 || y < 0 || y >= self.rect.h {
            return;
        }
        if self.has_shapes() {
            let columns = width.min(self.rect.w.saturating_sub(x).max(0));
            let sixteenths = (fraction * f64::from(width) * 16.0) as i32;
            let filled = sixteenths.clamp(0, columns.saturating_mul(16));
            let part =
                Part::Meter { ground: Color::DEFAULT, empty: bar.empty_fg, fill: bar.fg, filled };
            self.part(part, Rect::new(x, y, columns, 1), PartState::default());
        }
        let (clip, x, y) = (self.visible(), self.screen_x(x), self.screen_y(y));
        bar.draw(self.buf, clip, x, y, width, fraction);
    }

    /// [`Sparkline::draw`] at (x, y): as shapes a smooth column for each sample.
    pub fn sparkline(
        &mut self,
        look: &Sparkline,
        x: i32,
        y: i32,
        width: i32,
        history: &RingHistory,
    ) {
        if y < 0 || y >= self.rect.h {
            return;
        }
        if self.has_shapes()
            && let Some((n, max)) = look.samples(width, history)
        {
            let start = x.saturating_add(width - n);
            let ground = Color::DEFAULT;
            self.part(Part::Plot(ground), Rect::new(start, y, n, 1), PartState::default());
            for at in start.max(0)..start.saturating_add(n).min(self.rect.w) {
                let share = look.value(history, n, at - start) / max;
                let height = ((share * 16.0).round() as i32).clamp(2, 16) as u8;
                let part = Part::Column { ink: look.fg, height };
                self.part(part, Rect::new(at, y, 1, 1), PartState::default());
            }
        }
        let (clip, x, y) = (self.visible(), self.screen_x(x), self.screen_y(y));
        look.draw(self.buf, clip, x, y, width, history);
    }

    /// [`StatusLine::paint`] at (x, y): as shapes a bar, where the line's ground is one of the
    /// theme's own, and a badge for every piece on a ground of its own.
    pub fn status_line(&mut self, line: &StatusLine<'_>, x: i32, y: i32, width: i32) -> i32 {
        if width <= 0 || y < 0 || y >= self.rect.h {
            return 0;
        }
        if self.has_shapes() {
            self.status_shapes(line, x, y, width);
        }
        let (clip, x, y) = (self.visible(), self.screen_x(x), self.screen_y(y));
        line.paint(self.buf, clip, x, y, width)
    }

    fn status_shapes(&mut self, line: &StatusLine<'_>, x: i32, y: i32, width: i32) {
        let theme = self.theme;
        let state = PartState::default();
        // a line in a colour that says something keeps it, flat as its cells are
        if [Color::DEFAULT, theme.faint, theme.panel_bg].contains(&line.bg) {
            self.part(Part::Bar(line.bg), Rect::new(x, y, width, 1), state);
        }
        let own = |bg: Color| !bg.is_default() && bg != line.bg;
        if !line.left.iter().chain(line.right).any(|item| own(item.bg)) {
            return;
        }
        let (left, right) = line.fit(width);
        let columns = |text: &str| crate::render::width::of_text(text);
        let right_wide = right.iter().map(|(_, text)| columns(text)).sum::<i32>();
        let ends = x.saturating_add(width).saturating_sub(right_wide);
        for (mut at, side) in [(x, left), (ends, right)] {
            for (item, text) in side {
                let wide = columns(&text);
                if own(item.bg) {
                    // a count's shape is narrower than its cells: only digits with room
                    // round them take it
                    let digits = text.trim();
                    let count = !digits.is_empty()
                        && digits.bytes().all(|b| b.is_ascii_digit())
                        && text.starts_with(' ')
                        && text.ends_with(' ');
                    let part = match count {
                        true => Part::Count { ground: item.bg, tight: false, own: true },
                        false => Part::Badge(item.bg),
                    };
                    self.part(part, Rect::new(at, y, wide, 1), state);
                }
                at = at.saturating_add(wide);
            }
        }
    }
}

#[cfg(test)]
mod tests;
