//! The hint that shows where the pointer rests. It takes no press and no key.

use super::*;
use crate::Point;
use crate::core::canvas::Canvas;
use crate::core::widget::{View, Widget};
use crate::render::frame::BoxStyle;
use crate::render::text::ellipsize;
use crate::render::{TextStyle, width};

/// The box of a tooltip; lines are apart by `\n`.
pub(super) struct TipBox {
    text: String,
    /// Where the pointer is.
    pub(super) anchor: Point,
    /// What the hint is about, to lie clear of.
    over: Option<Rect>,
    shadow: bool,
}

impl TipBox {
    pub(super) fn new(text: String, anchor: Point, over: Option<Rect>, shadow: bool) -> Self {
        Self { text, anchor, over, shadow }
    }

    /// Below the pointer, above it near the bottom edge: by the widget it would seem to show
    /// at random on a tall one.
    fn rect(&self, screen: Rect) -> Rect {
        let lines = self.text.split('\n').count() as i32;
        let widest = self.text.split('\n').map(width::of_text).max().unwrap_or(0);
        let w = widest.saturating_add(4).min(screen.w.saturating_sub(2).max(1));
        let h = lines.saturating_add(2).min(screen.h.max(3));
        let Point { x, y } = self.anchor;
        // the rows to stay clear of, and where the box would begin
        let (top, under, x) = match self.over {
            Some(over) => (over.y, over.bottom(), over.x.saturating_add((over.w - w) / 2)),
            None => (y, y.saturating_add(1), x),
        };
        let y = if under.saturating_add(h) <= screen.h { under } else { (top - h).max(0) };
        Rect::new(x.clamp(0, (screen.w - w).max(0)), y, w, h)
    }
}

impl<A: App> Widget<A> for TipBox {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { as_painted: true, ..Flags::default() }
    }

    fn overlay(&self) -> Overlay {
        // one that unfolded on every hover would flicker
        // its shadow would darken half of whatever button it lies over
        Overlay {
            kind: OverlayKind::Hint,
            animates: false,
            shadow: self.shadow,
            ..Overlay::default()
        }
    }

    fn overlay_box(&self, _cx: &View<'_, A>, screen: Rect) -> Option<Rect> {
        Some(self.rect(screen))
    }

    fn hit_test(&self, _cx: &View<'_, A>, _x: i32, _y: i32) -> bool {
        false
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let theme = canvas.theme();
        let (text, panel) = (theme.text, theme.panel_bg);
        let b = self.rect(cx.rect());
        for y in b.y..b.bottom() {
            for x in b.x..b.right() {
                if let Some(cell) = canvas.cell(x, y) {
                    *cell = Cell::new(' ', text, panel);
                }
            }
        }
        canvas.frame_clipped(b, &BoxStyle::ROUNDED, None, None, None);
        let look = TextStyle { fg: text, bg: panel, bold: false };
        let room = (b.h - 2).max(0) as usize;
        for (i, line) in self.text.split('\n').take(room).enumerate() {
            canvas.text(b.x + 2, b.y + 1 + i as i32, &ellipsize(line, (b.w - 4).max(0)), look);
        }
    }
}
