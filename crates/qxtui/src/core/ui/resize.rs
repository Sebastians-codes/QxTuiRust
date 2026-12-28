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

/// A resize under way: of a widget layout sizes, or of an overlay's own box.
pub(super) struct Resize {
    pub(super) id: WidgetId,
    /// The pointer's cell and the size when it took hold. Every step is counted from these:
    /// several motions may come before a layout, and the rects are then the old ones.
    from: Point,
    size: Size,
    /// The size last asked for.
    asked: Option<Size>,
    /// The sizes of every node a step may change, as they were at the start.
    was: Vec<(NodeId, Option<i32>, Option<i32>)>,
    /// Whether the pointer's way along x and y grows the widget: the edge nearest the grab
    /// follows it.
    sign: Point,
    /// What the style said before: given back to the axes that may not be resized.
    style: (Option<i32>, Option<i32>),
    /// It is the widget's [`Widget::resize_box`], kept about its centre.
    boxed: bool,
    centre: Point,
}

impl<A: App> Ui<A> {
    /// Lets a right drag resize the widget, or stops it.
    pub fn set_resizable(&mut self, id: impl Into<WidgetId>, how: Resizable) {
        if let Some(index) = self.store.find(id.into()) {
            self.store.slots[index].resizable = how;
        }
    }

    /// The box a widget resizes itself, rather than the rect layout gave it.
    fn own_box(&self, app: &A, index: usize) -> Option<Rect> {
        let widget = self.store.slots[index].widget.as_deref()?;
        widget.resize_box(&self.view_of(app, index as u32, self.timers.clock.now()))
    }

    /// The nearest widget at or around `from` that may be resized.
    pub(super) fn resize_owner(&self, app: &A, from: WidgetId, at: Point) -> Option<WidgetId> {
        let mut next = Some(from);
        while let Some(id) = next {
            let index = self.store.find(id)?;
            let slot = &self.store.slots[index];
            if slot.resizable != Resizable::No {
                if self.flags(id).keeps_size {
                    return None;
                }
                // an overlay's rect is the whole screen: only its own box can be taken hold of
                let rect = match self.overlays.layer_of(index as u32) {
                    Some(_) => self.own_box(app, index)?,
                    None => slot.rect,
                };
                return rect.contains(at.x, at.y).then_some(id);
            }
            next = self.parent(id);
        }
        None
    }

    /// Takes hold of the widget where the right button went down.
    pub(super) fn begin_resize(&mut self, app: &A, id: WidgetId, at: Point) -> Option<Resize> {
        let index = self.store.find(id)?;
        let own = self.own_box(app, index);
        let slot = &self.store.slots[index];
        let (node, how) = (slot.node, slot.resizable);
        let rect = own.unwrap_or(slot.rect);
        let centre = Point::new(rect.x + rect.w / 2, rect.y + rect.h / 2);
        let sign = |grab: i32, centre: i32| if grab >= centre { 1 } else { -1 };
        let mut resize = Resize {
            id,
            from: at,
            size: Size::new(rect.w, rect.h),
            sign: Point::new(sign(at.x, centre.x), sign(at.y, centre.y)),
            style: (None, None),
            asked: None,
            was: Vec::new(),
            boxed: own.is_some(),
            centre,
        };
        if resize.boxed {
            return Some(resize);
        }
        let parent_row = self
            .layout
            .parent(node)
            .is_some_and(|p| self.layout.style(p).direction == Direction::Row);
        let style = self.layout.style_mut(node);
        resize.style = (style.width, style.height);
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
        let mut at = node;
        while let Some(parent) = self.layout.parent(at) {
            for &child in self.layout.children(parent) {
                let style = self.layout.style(child);
                resize.was.push((child, style.width, style.height));
            }
            at = parent;
        }
        self.needs_layout = true;
        Some(resize)
    }

    pub(super) fn apply_resize(&mut self, app: &mut A, resize: &mut Resize, to: Point) {
        let Some(index) = self.store.find(resize.id) else { return };
        let moved = |size: i32, sign: i32, to: i32, from: i32| {
            size.saturating_add(sign.saturating_mul(to.saturating_sub(from))).max(1)
        };
        if resize.boxed {
            return self.resize_box_to(app, resize, to);
        }
        let size = Size::new(
            moved(resize.size.w, resize.sign.x, to.x, resize.from.x),
            moved(resize.size.h, resize.sign.y, to.y, resize.from.y),
        );
        let original = self.overlays.settings.original_look;
        if original {
            (resize.from, resize.size) = (to, size);
        }
        if resize.asked == Some(size) {
            return;
        }
        resize.asked = Some(size);
        // the original look comes with the original's counting, which the scripts compare
        for &(node, width, height) in resize.was.iter().filter(|_| !original) {
            if self.layout.has(node) {
                let style = self.layout.style_mut(node);
                (style.width, style.height) = (width, height);
            }
        }
        let slot = &self.store.slots[index];
        // the axes as they are now: a handler may have changed them since the grab
        let (node, how) = (slot.node, slot.resizable);
        let start = if original { Size::new(slot.rect.w, slot.rect.h) } else { resize.size };
        let dw = if how.width() { size.w - start.w } else { 0 };
        let dh = if how.height() { size.h - start.h } else { 0 };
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

    /// A box kept about its centre: the edge on the pointer's side stays with the pointer
    /// and the other mirrors it, so it grows by twice the way the pointer got further from
    /// the centre of the box it took hold of.
    fn resize_box_to(&mut self, app: &mut A, resize: &mut Resize, to: Point) {
        let grown = |size: i32, centre: i32, to: i32, from: i32| {
            let further = to.saturating_sub(centre).saturating_abs()
                - from.saturating_sub(centre).saturating_abs();
            size.saturating_add(further.saturating_mul(2)).max(1)
        };
        // `size`, `from` and `centre` stay those of the grab
        let size = Size::new(
            grown(resize.size.w, resize.centre.x, to.x, resize.from.x),
            grown(resize.size.h, resize.centre.y, to.y, resize.from.y),
        );
        let id = resize.id;
        self.call(id, |w, ui| w.set_box_size(app, ui, id, size));
        self.invalidate(id);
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
        if resize.boxed {
            return;
        }
        let Some(index) = self.store.find(resize.id) else { return };
        let slot = &self.store.slots[index];
        let (node, how) = (slot.node, slot.resizable);
        let style = self.layout.style_mut(node);
        if !how.width() {
            style.width = resize.style.0;
        }
        if !how.height() {
            style.height = resize.style.1;
        }
        // no layout of its own: only an axis taken away under the drag has anything to give back,
        // and in the original that shows with the next layout
    }
}

fn clamped(size: i32, min: Option<i32>, max: Option<i32>) -> i32 {
    let size = min.map_or(size, |min| size.max(min));
    max.map_or(size, |max| size.min(max))
}
