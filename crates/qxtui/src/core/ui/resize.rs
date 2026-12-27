//! Right-dragging a widget to another size.

use super::*;
use crate::Point;
use crate::layout::{Direction, NodeId};

/// The ways a right drag may resize a widget.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Resizable {
    #[default]
    No,
    Width,
    Height,
    Both,
}

impl Resizable {
    fn width(self) -> bool {
        matches!(self, Self::Width | Self::Both)
    }

    fn height(self) -> bool {
        matches!(self, Self::Height | Self::Both)
    }
}

/// A resize under way.
pub(super) struct Resize {
    pub(super) id: WidgetId,
    how: Resizable,
    /// The pointer's cell at the last step.
    from: Point,
    size: Size,
    /// Whether the pointer's way along x and y grows the widget: the edge nearest the grab
    /// follows it.
    sign: Point,
    /// What the style said before: given back to the axes that may not be resized.
    style: (Option<i32>, Option<i32>),
    applied: bool,
}

impl<A: App> Ui<A> {
    /// Lets a right drag resize the widget, or stops it.
    pub fn set_resizable(&mut self, id: impl Into<WidgetId>, how: Resizable) {
        if let Some(index) = self.store.find(id.into()) {
            self.store.slots[index].resizable = how;
        }
    }

    /// The nearest widget at or around `from` that may be resized.
    pub(super) fn resize_owner(&self, from: WidgetId, at: Point) -> Option<WidgetId> {
        let mut next = Some(from);
        while let Some(id) = next {
            let slot = &self.store.slots[self.store.find(id)?];
            if slot.resizable != Resizable::No {
                return slot.rect.contains(at.x, at.y).then_some(id);
            }
            next = self.parent(id);
        }
        None
    }

    /// Takes hold of the widget where the right button went down.
    pub(super) fn begin_resize(&mut self, id: WidgetId, at: Point) -> Option<Resize> {
        let index = self.store.find(id)?;
        let slot = &self.store.slots[index];
        let (node, rect, how) = (slot.node, slot.rect, slot.resizable);
        let parent_row = self
            .layout
            .parent(node)
            .is_some_and(|p| self.layout.style(p).direction == Direction::Row);
        let style = self.layout.style_mut(node);
        let before = (style.width, style.height);
        // only the axes that may change are pinned: a pinned one would stop stretching
        if how.width() {
            style.width = Some(rect.w);
        }
        if how.height() {
            style.height = Some(rect.h);
        }
        // grow is along the parent's direction: from here on the size set by hand wins
        if if parent_row { how.width() } else { how.height() } {
            style.grow = 0.0;
        }
        self.needs_layout = true;
        let centre = Point::new(rect.x + rect.w / 2, rect.y + rect.h / 2);
        let sign = |grab: i32, centre: i32| if grab >= centre { 1 } else { -1 };
        Some(Resize {
            id,
            how,
            from: at,
            size: Size::new(rect.w, rect.h),
            sign: Point::new(sign(at.x, centre.x), sign(at.y, centre.y)),
            style: before,
            applied: false,
        })
    }

    pub(super) fn apply_resize(&mut self, resize: &mut Resize, to: Point) {
        let Some(index) = self.store.find(resize.id) else { return };
        let moved = |size: i32, sign: i32, to: i32, from: i32| {
            size.saturating_add(sign.saturating_mul(to.saturating_sub(from))).max(1)
        };
        let size = Size::new(
            moved(resize.size.w, resize.sign.x, to.x, resize.from.x),
            moved(resize.size.h, resize.sign.y, to.y, resize.from.y),
        );
        resize.from = to;
        if size == resize.size && resize.applied {
            return;
        }
        resize.size = size;
        resize.applied = true;
        let slot = &self.store.slots[index];
        let (node, rect) = (slot.node, slot.rect);
        let dw = if resize.how.width() { size.w - rect.w } else { 0 };
        let dh = if resize.how.height() { size.h - rect.h } else { 0 };
        let style = self.layout.style_mut(node);
        if dw != 0 {
            style.width = Some(size.w);
        }
        if dh != 0 {
            style.height = Some(size.h);
        }
        self.absorb(node, dw, dh);
        self.needs_layout = true;
    }

    /// Moves as little else as possible: the fixed neighbour gives up what a widget takes
    /// along its parent's direction, and a fixed parent grows across it.
    fn absorb(&mut self, node: NodeId, dw: i32, dh: i32) {
        let Some(parent) = self.layout.parent(node) else { return };
        let row = self.layout.style(parent).direction == Direction::Row;
        let (main, cross) = if row { (dw, dh) } else { (dh, dw) };
        let children = self.layout.children(parent);
        let open = |&&child: &&NodeId| !self.layout.style(child).collapsed;
        let grows = children
            .iter()
            .filter(open)
            .any(|&child| child != node && self.layout.style(child).grow > 0.0);
        // a growing neighbour flexes by itself
        if main != 0
            && !grows
            && let Some(at) = children.iter().position(|&child| child == node)
            && let Some(&next) = children[at + 1..]
                .iter()
                .find(open)
                .or_else(|| children[..at].iter().rev().find(open))
        {
            let style = self.layout.style_mut(next);
            if row && let Some(w) = style.width {
                style.width = Some(clamped((w - main).max(1), style.min_width, style.max_width));
            } else if !row && let Some(h) = style.height {
                style.height = Some(clamped((h - main).max(1), style.min_height, style.max_height));
            }
        }
        if cross != 0 {
            let style = self.layout.style_mut(parent);
            let size = if row { &mut style.height } else { &mut style.width };
            if let Some(value) = *size {
                *size = Some(value.saturating_add(cross).max(1));
                let (dw, dh) = if row { (0, cross) } else { (cross, 0) };
                self.absorb(parent, dw, dh);
            }
        }
    }

    pub(super) fn end_resize(&mut self, resize: Resize) {
        let Some(index) = self.store.find(resize.id) else { return };
        let node = self.store.slots[index].node;
        let style = self.layout.style_mut(node);
        if !resize.how.width() {
            style.width = resize.style.0;
        }
        if !resize.how.height() {
            style.height = resize.style.1;
        }
        self.needs_layout = true;
    }
}

fn clamped(size: i32, min: Option<i32>, max: Option<i32>) -> i32 {
    let size = min.map_or(size, |min| size.max(min));
    max.map_or(size, |max| size.min(max))
}
