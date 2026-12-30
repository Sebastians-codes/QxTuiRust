//! Two panes with a line between them that the user drags.

use crate::Color;
use crate::core::canvas::Canvas;
use crate::core::canvas::{Part, PartState};
use crate::core::{App, Cx, Flags, Id, Node, Place, Styled, Ui, View, Widget, WidgetId};
use crate::layout::{Align, Direction, Style};
use crate::render::TextStyle;
use crate::terminal::PointerShape;
use crate::terminal::{Key, KeyEvent, MouseEvent, MouseKind};
use crate::{Point, Rect};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SplitEvent {
    /// The user moved the line: the first pane's share is this now.
    Moved(f32),
}

/// Two panes side by side, or one above the other, filled by [`Split::panes`]. The first takes
/// [`Split::ratio`] of the space, never less than `min_first` and never leaving the second less
/// than `min_second`. A double click on the line puts it back where it started.
///
/// With [`Split::hold_second`] it is the second pane that keeps its cells as the space changes,
/// as a panel at the side does, and the first takes the whole space where the second is
/// collapsed or both no longer have their fewest.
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
    /// Where the paint under way puts the line.
    line: Rect,
    held: Option<Held>,
}

/// The second pane's size in cells: the user's, or else half the space and no more than `usual`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Held {
    usual: i32,
    chosen: Option<i32>,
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
            line: Rect::default(),
            held: None,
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

    /// Has the second pane keep `chosen` cells from now on; `None` is half the space, no more
    /// than `usual`, which a double click on the line goes back to.
    pub fn hold_second<A: App>(ui: &mut Ui<A>, split: Id<Split>, usual: i32, chosen: Option<i32>) {
        let held = Some(Held { usual, chosen });
        if ui.get(split).is_none_or(|widget| widget.held == held) {
            return;
        }
        let Some(widget) = ui.get_mut(split) else { return };
        widget.held = held;
        let sizing = widget.sizing();
        sizing.apply(ui, split.into());
    }

    /// The cells the second pane was given by [`Split::hold_second`] or the user's line.
    pub fn held(&self) -> Option<i32> {
        self.held?.chosen
    }

    /// Turns the panes side by side into one above the other, or back.
    pub fn set_stacked<A: App>(ui: &mut Ui<A>, split: Id<Split>, stacked: bool) {
        if ui.get(split).is_none_or(|widget| widget.stacked == stacked) {
            return;
        }
        let me: WidgetId = split.into();
        let first = ui.children(me).next();
        if let Some(first) = first {
            ui.vacate(me, ui.get(split).map_or_else(Rect::default, |widget| widget.line));
            if let Some(style) = ui.style_mut(first) {
                (style.width, style.height) = (None, None);
            }
        }
        if let Some(style) = ui.style_mut(split) {
            style.direction = if stacked { Direction::Column } else { Direction::Row };
        }
        let Some(widget) = ui.get_mut(split) else { return };
        widget.stacked = stacked;
        let sizing = widget.sizing();
        sizing.apply(ui, me);
    }

    fn sizing(&self) -> Sizing {
        Sizing {
            stacked: self.stacked,
            ratio: self.ratio,
            min_first: self.min_first,
            min_second: self.min_second,
            held: self.held,
        }
    }

    /// The user's move of the line.
    fn move_to<A: App>(&mut self, cx: &mut Cx<'_, A, SplitEvent>, ratio: f32) {
        if let Some(held) = self.held {
            let total = self.extent(cx.ui.rect());
            if total < self.min_first.saturating_add(self.min_second) {
                return;
            }
            let second = total - (ratio * total as f32).round_ties_even() as i32;
            let second = second.clamp(self.min_second, total - self.min_first);
            if held.chosen == Some(second) {
                return;
            }
            self.held = Some(Held { chosen: Some(second), ..held });
        } else if self.ratio == ratio {
            return;
        }
        self.ratio = ratio;
        let me = cx.ui.me();
        self.sizing().apply(&mut cx.ui, me);
        cx.ui.emit(SplitEvent::Moved(ratio));
    }

    /// Puts the line back where it started.
    fn go_home<A: App>(&mut self, cx: &mut Cx<'_, A, SplitEvent>) {
        let Some(held) = self.held else {
            self.move_to(cx, self.home);
            return;
        };
        if held.chosen.is_none() {
            return;
        }
        self.held = Some(Held { chosen: None, ..held });
        let me = cx.ui.me();
        self.sizing().apply(&mut cx.ui, me);
        cx.ui.emit(SplitEvent::Moved(self.ratio));
    }

    /// The cells between the two panes' room.
    fn extent(&self, rect: Rect) -> i32 {
        self.sizing().extent(rect)
    }
}

/// What the first pane's size follows from.
#[derive(Clone, Copy)]
struct Sizing {
    stacked: bool,
    ratio: f32,
    min_first: i32,
    min_second: i32,
    held: Option<Held>,
}

impl Sizing {
    /// Where the line belongs: after the first pane.
    fn line(self, rect: Rect, first: Rect) -> Rect {
        if self.stacked {
            Rect::new(rect.x, first.bottom(), rect.w, 1)
        } else {
            Rect::new(first.right(), rect.y, 1, rect.h)
        }
    }

    fn extent(self, rect: Rect) -> i32 {
        (if self.stacked { rect.h } else { rect.w }).saturating_sub(1).max(0)
    }

    /// Hands the first pane its size, and asks for a layout when that changed.
    fn apply<A: App>(self, ui: &mut Ui<A>, me: WidgetId) {
        let total = self.extent(ui.rect(me));
        let mut panes = ui.children(me);
        let Some(first) = panes.next() else { return };
        let second = panes.next();
        drop(panes);
        if total <= 0 {
            return;
        }
        let high = total.saturating_sub(self.min_second).max(0);
        let low = self.min_first.min(high);
        let size = match self.held {
            None => {
                ((self.ratio * total as f32).round_ties_even() as i32).clamp(low, high.max(low))
            }
            // the line's cell too, when the first has it all
            Some(_) if second.is_none_or(|id| ui.style(id).is_some_and(|s| s.collapsed)) => {
                total + 1
            }
            Some(_) if total < self.min_first.saturating_add(self.min_second) => total + 1,
            Some(held) => {
                let cells = held.chosen.unwrap_or((total / 2).min(held.usual));
                total - cells.clamp(self.min_second, total - self.min_first)
            }
        };
        let of = |style: &Style| if self.stacked { style.height } else { style.width };
        if ui.style(first).map(of) == Some(Some(size)) {
            return;
        }
        // where the line is now, which no pane may paint: the ground gets it back
        ui.vacate(me, self.line(ui.rect(me), ui.rect_of(first)));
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

impl Styled for Split {}

impl<A: App> Widget<A> for Split {
    type Event = SplitEvent;

    fn flags(&self) -> Flags {
        Flags {
            focusable: self.focusable,
            clickable: true,
            captures_mouse: true,
            paints_by_children: true,
            fits_children: self.held.is_some(),
            as_painted: true,
            ..Flags::default()
        }
    }

    fn pointer_shape(&self, _cx: &View<'_, A>, at: Point) -> Option<PointerShape> {
        (self.dragging || self.line.contains(at.x, at.y)).then_some(if self.stacked {
            PointerShape::ResizeDown
        } else {
            PointerShape::ResizeAcross
        })
    }

    fn resized(&mut self, cx: &mut Cx<'_, A, SplitEvent>, _from: Rect, _to: Rect) {
        let me = cx.ui.me();
        self.sizing().apply(&mut cx.ui, me);
    }

    fn fit(&mut self, cx: &mut Cx<'_, A, SplitEvent>) {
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
        let first = cx.ui.children(me).next();
        if let Some(first) = first {
            self.line = self.sizing().line(rect, cx.ui.rect_of(first));
            // a first pane folded away leaves nothing for a line to part
            if cx.ui.style(first).is_some_and(|s| s.collapsed) {
                (self.line.x, self.line.y) = (rect.right(), rect.bottom());
            }
        }
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let rect = cx.rect();
        let theme = canvas.theme();
        let fg = if self.dragging || cx.focused() {
            theme.accent
        } else if cx.hovered() {
            theme.dim
        } else {
            theme.border
        };
        let style = TextStyle { fg, ..TextStyle::default() };
        let at = self.line;
        // folded away: the first pane has the line's cell too
        if at.x >= rect.right() || at.y >= rect.bottom() {
            return;
        }
        let line = Rect::new(at.x - rect.x, at.y - rect.y, at.w, at.h);
        let (hover, pressed, focus) = (cx.hovered(), self.dragging, cx.focused());
        let state = PartState { hover, pressed, focus, ..PartState::default() };
        canvas.part(Part::Line(Color::DEFAULT, Color::DEFAULT), line, state);
        canvas.part(Part::Grip, line, state);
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
                if event.is_lost_release()
                    || self.moved
                    || self.pressed != Point::new(event.x, event.y)
                {
                    cx.ui.forget_click();
                } else {
                    let me = cx.ui.me();
                    if cx.ui.pair_click(me, 0) {
                        self.go_home(cx);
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
        self.go_home(cx);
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
            (Key::Home, _) => {
                self.go_home(cx);
                return true;
            }
            _ => return false,
        };
        self.move_to(cx, ratio);
        true
    }
}

#[cfg(test)]
mod tests;
