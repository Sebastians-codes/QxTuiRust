//! The shapes of the screen (docs/GRAPHICS.md): each widget keeps those it laid at its last
//! paint, and a frame gathers them in paint order under its cells.

use super::{App, MOUNTED, Ui};
use crate::Color;
use crate::render::{CellBuffer, Kind, Shape};

#[derive(Default)]
pub(super) struct Gathered {
    /// What the widget being painted laid before, and what it lays now.
    old: Vec<Shape>,
    new: Vec<Shape>,
    /// Those of all widgets.
    list: Vec<Shape>,
    /// Some widget's differ from what `list` was made of.
    pub changed: bool,
    /// [`Ui::allow_shapes`] said no.
    pub refused: bool,
    /// The last key handed out.
    key: u16,
}

impl Gathered {
    /// Takes a widget's shapes for the time it paints, and answers them with an empty list for
    /// the new ones.
    pub fn lend(&mut self, kept: &mut Vec<Shape>) -> (&[Shape], &mut Vec<Shape>) {
        std::mem::swap(&mut self.old, kept);
        self.new.clear();
        (&self.old, &mut self.new)
    }

    /// Gives the widget what it has laid. `ground` is what its cells of the terminal's own
    /// ground were given.
    pub fn keep(&mut self, kept: &mut Vec<Shape>, ground: Option<Color>) {
        // a shape is known again by its place among those of its kind of record
        for grounds in [false, true] {
            let of = |s: &&Shape| (s.kind == Kind::Ground) == grounds;
            let mut before = self.old.iter().filter(of).map(|s| s.key);
            for shape in self.new.iter_mut().filter(|s| (s.kind == Kind::Ground) == grounds) {
                shape.key = before.next().unwrap_or_else(|| {
                    self.key = self.key.wrapping_add(1);
                    self.key
                });
            }
        }
        if let Some(ground) = ground {
            let stood = self.new.iter_mut().filter(|s| s.stands == Some(Color::DEFAULT));
            stood.for_each(|shape| shape.stands = Some(ground));
        }
        self.changed |= self.old != self.new;
        std::mem::swap(&mut self.new, kept);
        self.old.clear();
    }
}

impl<A: App> Ui<A> {
    /// The graphical look of a terminal that has one is used unless this says no.
    pub fn allow_shapes(&mut self, allowed: bool) {
        self.shapes.refused = !allowed;
        self.follow_shapes();
    }

    pub(super) fn follow_shapes(&mut self) {
        let drawn = self.host.as_ref().is_some_and(|host| host.draws_shapes());
        self.set_shapes(drawn && !self.shapes.refused);
    }

    /// Whether the widgets lay shapes from here on, as the terminal says.
    pub(super) fn set_shapes(&mut self, on: bool) {
        if self.store.shaped == on {
            return;
        }
        self.store.shaped = on;
        if !on {
            self.store.slots.iter_mut().for_each(|slot| slot.shapes.clear());
        }
        self.shapes.changed = true;
        // cells have to be marked, or lose their marks
        self.base.mark_all_dirty();
        self.overlays.lay_again();
        self.invalidate_all();
    }

    /// Puts the list of the screen's shapes under its cells and works out which cells they
    /// stand for. `true` when the list is another one.
    pub(super) fn gather_shapes(&mut self) -> bool {
        if std::mem::take(&mut self.shapes.changed) {
            self.shapes.list.clear();
            for &index in &self.order {
                let slot = &self.store.slots[index as usize];
                if slot.flags & MOUNTED != 0 && !slot.rect.is_empty() {
                    self.shapes.list.extend_from_slice(&slot.shapes);
                }
            }
        }
        let list = &self.shapes.list;
        let screen = self.overlays.composed().unwrap_or(&mut self.base);
        let changed = screen.shapes() != &list[..];
        if changed {
            mark_changed(screen, list);
        }
        if !list.is_empty() || changed {
            screen.mark_shapes();
        }
        changed
    }
}

/// Puts `list` under `screen`, and marks the rows of the shapes that are not where and as they
/// were.
fn mark_changed(screen: &mut CellBuffer, list: &[Shape]) {
    for at in 0..screen.shapes().len().max(list.len()) {
        let (was, is) = (screen.shapes().get(at).copied(), list.get(at).copied());
        if was != is {
            for shape in [was, is].into_iter().flatten() {
                (shape.area.y..shape.area.bottom()).for_each(|y| screen.mark_row(y));
            }
        }
    }
    screen.shapes_mut().clear();
    screen.shapes_mut().extend_from_slice(list);
}
