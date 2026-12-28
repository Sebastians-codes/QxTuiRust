//! Two panes with a line between them that the user drags.

use crate::core::canvas::Canvas;
use crate::core::{App, Cx, Flags, Id, Node, Place, Styled, Ui, View, Widget, WidgetId};
use crate::layout::{Align, Direction, Style};
use crate::render::TextStyle;
use crate::terminal::{Key, KeyEvent, MouseEvent, MouseKind};
use crate::{Color, Point, Rect};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SplitEvent {
    /// The user moved the line: the first pane's share is this now.
    Moved(f32),
}

/// Two panes side by side, or one above the other, filled by [`Split::panes`]. The first takes
/// [`Split::ratio`] of the space, never less than `min_first` and never leaving the second less
/// than `min_second`. A double click on the line puts it back where it started.
#[derive(Debug)]
pub struct Split {
    /// Fewest cells the first pane keeps.
    pub min_first: i32,
    /// Fewest cells the second pane keeps.
    pub min_second: i32,
    /// Takes the keyboard, and the arrows move the line.
    pub focusable: bool,
    stacked: bool,
    ratio: f32,
    home: f32,
    dragging: bool,
    /// Where the line was taken.
    pressed: Point,
    /// The pointer left that cell: a drag, not a click.
    moved: bool,
    /// The line as last painted.
    painted: Rect,
    /// Where it was before that, to be wiped by the paint under way.
    erase: Option<Rect>,
}

impl Split {
    /// Panes side by side.
    pub fn new(ratio: f32) -> Node<Self> {
        Self::laid(ratio, false)
    }

    /// One pane above the other.
    pub fn stacked(ratio: f32) -> Node<Self> {
        Self::laid(ratio, true)
    }

    fn laid(ratio: f32, stacked: bool) -> Node<Self> {
        let split = Split {
            min_first: 4,
            min_second: 4,
            focusable: false,
            stacked,
            ratio,
            home: ratio,
            dragging: false,
            pressed: Point::new(0, 0),
            moved: false,
            painted: Rect::default(),
            erase: None,
        };
        split.styled(|s| {
            s.direction = if stacked { Direction::Column } else { Direction::Row };
            s.align = Align::Stretch;
            // the line's cell
            s.gap = 1;
        })
    }

    /// Gives `split` its two panes, which it sizes from then on.
    pub fn panes<A: App, M, N, P: Place<A, M>, Q: Place<A, N>>(
        ui: &mut Ui<A>,
        split: Id<Split>,
        first: P,
        second: Q,
    ) -> (Id<P::Widget>, Id<Q::Widget>) {
        let mut first = first.node();
        (first.style.grow, first.style.shrink) = (0.0, 0.0);
        let mut second = second.node();
        (second.style.grow, second.style.shrink) = (1.0, 1.0);
        let first = ui.add(split, first);
        let second = ui.add(split, second);
        // the line is all the split paints: the panes keep their cells as it moves or lights
        ui.set_survives_repaint(first, true);
        ui.set_survives_repaint(second, true);
        (first, second)
    }

    /// The first pane's share of the space, 0 to 1.
    pub fn ratio(&self) -> f32 {
        self.ratio
    }

    /// Moves the line to the share `ratio`.
    pub fn set_ratio<A: App>(ui: &mut Ui<A>, split: Id<Split>, ratio: f32) {
        // asked first: `get_mut` alone paints it again
        if ui.get(split).is_none_or(|widget| widget.ratio == ratio) {
            return;
        }
        let Some(widget) = ui.get_mut(split) else { return };
        widget.ratio = ratio;
        let sizing = widget.sizing();
        sizing.apply(ui, split.into());
    }

    fn sizing(&self) -> Sizing {
        Sizing {
            stacked: self.stacked,
            ratio: self.ratio,
            min_first: self.min_first,
            min_second: self.min_second,
        }
    }

    /// The user's move of the line.
    fn move_to<A: App>(&mut self, cx: &mut Cx<'_, A, SplitEvent>, ratio: f32) {
        if self.ratio == ratio {
            return;
        }
        self.ratio = ratio;
        let me = cx.ui.me();
        self.sizing().apply(&mut cx.ui, me);
        cx.ui.emit(SplitEvent::Moved(ratio));
    }

    /// The cells between the two panes' room.
    fn extent(&self, rect: Rect) -> i32 {
        self.sizing().extent(rect)
    }

    /// Where the line belongs: after the first pane.
    fn line(&self, rect: Rect, first: Rect) -> Rect {
        if self.stacked {
            Rect::new(rect.x, first.bottom(), rect.w, 1)
        } else {
            Rect::new(first.right(), rect.y, 1, rect.h)
        }
    }
}

/// What the first pane's size follows from.
#[derive(Clone, Copy)]
struct Sizing {
    stacked: bool,
    ratio: f32,
    min_first: i32,
    min_second: i32,
}

impl Sizing {
    fn extent(self, rect: Rect) -> i32 {
        (if self.stacked { rect.h } else { rect.w }).saturating_sub(1).max(0)
    }

    /// Hands the first pane its size, and asks for a layout when that changed.
    fn apply<A: App>(self, ui: &mut Ui<A>, me: WidgetId) {
        let total = self.extent(ui.rect(me));
        let Some(first) = ui.children(me).next() else { return };
        if total <= 0 {
            return;
        }
        let high = total.saturating_sub(self.min_second).max(0);
        let low = self.min_first.min(high);
        let size = ((self.ratio * total as f32).round_ties_even() as i32).clamp(low, high.max(low));
        let of = |style: &Style| if self.stacked { style.height } else { style.width };
        if ui.style(first).map(of) == Some(Some(size)) {
            return;
        }
        if let Some(style) = ui.style_mut(first) {
            if self.stacked {
                style.height = Some(size);
            } else {
                style.width = Some(size);
            }
        }
        ui.invalidate(me);
    }
}

/// The widget and all under it, to be painted again.
fn invalidate_tree<A: App>(ui: &mut Ui<A>, at: WidgetId) {
    ui.invalidate(at);
    let children: Vec<WidgetId> = ui.children(at).collect();
    for child in children {
        invalidate_tree(ui, child);
    }
}

impl Styled for Split {}

impl<A: App> Widget<A> for Split {
    type Event = SplitEvent;

    fn flags(&self) -> Flags {
        Flags {
            focusable: self.focusable,
            clickable: true,
            captures_mouse: true,
            ..Flags::default()
        }
    }

    fn resized(&mut self, cx: &mut Cx<'_, A, SplitEvent>, _from: Rect, _to: Rect) {
        let me = cx.ui.me();
        self.sizing().apply(&mut cx.ui, me);
    }

    fn prepare(&mut self, cx: &mut Cx<'_, A, SplitEvent>) {
        let (me, rect) = (cx.ui.me(), cx.ui.rect());
        if rect.w <= 0 || rect.h <= 0 {
            return;
        }
        // no `resized` tells of the first rect
        self.sizing().apply(&mut cx.ui, me);
        let mut panes = cx.ui.children(me);
        let (Some(first), second) = (panes.next(), panes.next()) else { return };
        drop(panes);
        let line = self.line(rect, cx.ui.rect_of(first));
        if self.painted != line && self.painted.w > 0 {
            // the old line may lie in a gap no pane paints: wiped, and the panes paint over
            self.erase = Some(self.painted);
            invalidate_tree(&mut cx.ui, first);
            if let Some(second) = second {
                invalidate_tree(&mut cx.ui, second);
            }
        }
        self.painted = line;
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let rect = cx.rect();
        let local = |r: Rect| Rect::new(r.x - rect.x, r.y - rect.y, r.w, r.h);
        if let Some(old) = self.erase.take() {
            canvas.fill_rect(local(old), Color::DEFAULT);
        }
        let theme = canvas.theme();
        let fg = if self.dragging || cx.focused() {
            theme.accent
        } else if cx.hovered() {
            theme.dim
        } else {
            theme.border
        };
        let style = TextStyle { fg, ..TextStyle::default() };
        let line = local(self.painted);
        let glyph = if self.stacked { "─" } else { "│" };
        for y in line.y..line.bottom() {
            for x in line.x..line.right() {
                canvas.text(x, y, glyph, style);
            }
        }
    }

    fn mouse(&mut self, cx: &mut Cx<'_, A, SplitEvent>, event: &MouseEvent) -> bool {
        match event.kind {
            MouseKind::Press => {
                let me = cx.ui.me();
                let Some(first) = cx.ui.children(me).next() else { return false };
                let first = cx.ui.rect_of(first);
                let on_line =
                    if self.stacked { event.y == first.bottom() } else { event.x == first.right() };
                if on_line {
                    self.dragging = true;
                    self.pressed = Point::new(event.x, event.y);
                    self.moved = false;
                }
                on_line
            }
            MouseKind::Motion if self.dragging => {
                self.moved |= self.pressed != Point::new(event.x, event.y);
                let rect = cx.ui.rect();
                let total = self.extent(rect);
                if total > 0 {
                    let at = if self.stacked {
                        event.y.saturating_sub(rect.y)
                    } else {
                        event.x.saturating_sub(rect.x)
                    };
                    self.move_to(cx, (at as f32 / total as f32).clamp(0.0, 1.0));
                }
                true
            }
            MouseKind::Release if self.dragging => {
                self.dragging = false;
                // the drag uses the release, so no click comes of it: two that stayed put
                // are paired here
                if self.moved || self.pressed != Point::new(event.x, event.y) {
                    cx.ui.forget_click();
                } else {
                    let me = cx.ui.me();
                    if cx.ui.pair_click(me, 0) {
                        self.move_to(cx, self.home);
                    }
                }
                true
            }
            MouseKind::Motion => {
                // the line lights under the pointer
                cx.ui.repaint();
                false
            }
            _ => false,
        }
    }

    fn double_click(&mut self, cx: &mut Cx<'_, A, SplitEvent>, _at: Point) {
        self.move_to(cx, self.home);
    }

    fn key(&mut self, cx: &mut Cx<'_, A, SplitEvent>, key: &KeyEvent) -> bool {
        let total = self.extent(cx.ui.rect());
        if cx.ui.focused() != Some(cx.ui.me()) || total <= 0 {
            return false;
        }
        let step = 1.0 / total as f32;
        let ratio = match (key.key, self.stacked) {
            (Key::Left, false) | (Key::Up, true) => (self.ratio - step).clamp(0.0, 1.0),
            (Key::Right, false) | (Key::Down, true) => (self.ratio + step).clamp(0.0, 1.0),
            (Key::Home, _) => self.home,
            _ => return false,
        };
        self.move_to(cx, ratio);
        true
    }
}

#[cfg(test)]
mod tests;
