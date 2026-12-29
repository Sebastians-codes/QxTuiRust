//! The shapes of the screen (docs/GRAPHICS.md): each widget keeps those it laid at its last
//! paint, and a frame gathers them in paint order under its cells.

use super::{App, MOUNTED, Ui};
use crate::core::canvas::{Part, PartState, lay_grounds, parts};
use crate::core::theme::{Theme, ThemeRole};
use crate::render::{CellBuffer, Kind, Shape};
use crate::{Color, Rect};

#[derive(Default)]
pub(super) struct Gathered {
    /// What the widget being painted laid before, and what it lays now.
    old: Vec<Shape>,
    new: Vec<Shape>,
    /// Those of all widgets.
    list: Vec<Shape>,
    /// Those of the screen with its overlays, made while they are laid.
    over: Vec<Shape>,
    /// Some widget's differ from what `list` was made of.
    pub changed: bool,
    /// The last frame was of the screen with overlays.
    was_over: bool,
    /// [`Ui::allow_shapes`] said no.
    pub refused: bool,
    /// What the terminal's own ground looks like, once it has said.
    pub terminal: Color,
    /// A test's word that shapes are drawn, where there is no terminal to say it.
    #[cfg(test)]
    pub assumed: bool,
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

    /// The disabled look of what was just laid, as `dim` gives it to the cells: coloured
    /// fills and what stands for them go flat, signs and rims take the dim ink.
    pub fn dim(&mut self, theme: &Theme) {
        let (ink, faint) = (theme.get(ThemeRole::Dim), theme.get(ThemeRole::Faint));
        let (text, fills) = (theme.get(ThemeRole::Text), super::coloured(theme));
        let edge = parts::edge(theme, self.terminal);
        for shape in &mut self.new {
            if shape.stands.is_some_and(|ground| fills.contains(&ground)) {
                shape.stands = Some(faint);
                if shape.kind != Kind::Stroke {
                    (shape.fill, shape.fill_to) = (faint, None);
                }
            }
            if fills.contains(&shape.fill) {
                (shape.fill, shape.fill_to) = (faint, None);
            }
            // a sign's knob is filled with the text's colour
            if shape.fill == text {
                (shape.fill, shape.fill_to) = (ink, None);
            }
            // a sign or a rim in any other colour than the edges' would stay bright
            let drawn = shape.kind == Kind::Stroke || shape.line_width > 0;
            // a rule an app drew in an ink of its own goes flat only where that says something
            let rule = shape.kind == Kind::Line && !fills.contains(&shape.line);
            if drawn && !rule && shape.line != edge {
                shape.line = ink;
            }
        }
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

    /// What is below a backdrop fades, as its cells do.
    pub fn fade(&mut self, into: Color) {
        let faded = |color: Color| color.faded(into, 0.5);
        for shape in &mut self.over {
            (shape.fill, shape.line) = (faded(shape.fill), faded(shape.line));
            shape.fill_to = shape.fill_to.map(faded);
            shape.stands = shape.stands.map(faded);
        }
    }

    /// The surface of what is to be laid over `cells` at `area`: the grounds it and its shadow
    /// cover, the shadow and the box.
    pub fn surface(&mut self, cells: &CellBuffer, surface: Surface<'_>) {
        let Surface { area, shadow, ground, theme, key } = surface;
        let terminal = self.terminal;
        let screen = Rect::new(0, 0, cells.width(), cells.height());
        let whole = area.w >= screen.w && area.h >= screen.h;
        let shadow = shadow && !whole && theme.shapes.shadow_strength > 0;
        let spread = Shape { area, ..Shape::default() }.spread();
        let reach = if shadow { spread } else { area };
        let from = self.over.len();
        lay_grounds(cells, &mut self.over, None, from, reach.intersect(screen), Color::DEFAULT);
        let part = Part::Popup(ground);
        parts::shapes(part, area, PartState::default(), theme, terminal, |mut shape| {
            if shape.kind == Kind::Shadow && !shadow {
                return;
            }
            // one over the whole screen has no corners and no edge to show
            if whole {
                (shape.radius, shape.line_width) = (0, 0);
            }
            shape.key = key | 0x8000;
            self.over.extend(shape.clipped(screen));
        });
    }

    /// The shapes of an overlay's widgets, over its surface.
    pub fn layer<'a>(
        &mut self,
        widgets: impl Iterator<Item = &'a [Shape]>,
        area: Rect,
        ground: Color,
    ) {
        for shape in widgets.flatten() {
            if let Some(mut shape) = shape.clipped(area) {
                if shape.stands == Some(Color::DEFAULT) {
                    shape.stands = Some(ground);
                }
                self.over.push(shape);
            }
        }
    }
}

/// What a widget that can be pressed and filled its rect with one ground of its own is drawn as,
/// where it named no part itself. `grounds` is how many of `list` were laid for it to lie on.
pub(super) fn control(
    cells: &CellBuffer,
    list: &mut Vec<Shape>,
    grounds: usize,
    area: Rect,
    state: PartState,
    theme: &Theme,
    terminal: Color,
) {
    let ground_at = |x, y| cells.get(x, y).map_or(Color::DEFAULT, |cell| cell.bg);
    let own = ground_at(area.x, area.y);
    let filled = !own.is_default()
        && (area.y..area.bottom()).all(|y| (area.x..area.right()).all(|x| ground_at(x, y) == own));
    // one that laid more has said itself what it is
    if list.len() == grounds && filled {
        parts::shapes(Part::Control(own), area, state, theme, terminal, |shape| {
            list.extend(shape.clipped(area));
        });
    } else if list.len() == grounds {
        list.clear();
    }
}

/// What [`Gathered::surface`] lays.
pub(super) struct Surface<'a> {
    pub area: Rect,
    pub shadow: bool,
    pub ground: Color,
    pub theme: &'a Theme,
    pub key: u16,
}

impl<A: App> Ui<A> {
    /// The graphical look of a terminal that has one is used unless this says no.
    pub fn allow_shapes(&mut self, allowed: bool) {
        self.shapes.refused = !allowed;
        self.follow_shapes();
    }

    pub(super) fn follow_shapes(&mut self) {
        let drawn = self.host.as_ref().is_some_and(|host| host.draws_shapes());
        #[cfg(test)]
        let drawn = drawn || self.shapes.assumed;
        self.set_shapes(drawn && !self.shapes.refused);
    }

    /// What the terminal's own ground looks like, which shapes take their colours from where
    /// the theme leaves it showing.
    pub(super) fn set_terminal_ground(&mut self, ground: Color) {
        if self.shapes.terminal != ground {
            self.shapes.terminal = ground;
            if self.store.shaped {
                self.lay_ground_again();
            }
        }
    }

    /// Whether the widgets lay shapes from here on, as the terminal says.
    pub(super) fn set_shapes(&mut self, on: bool) {
        if self.store.shaped == on {
            return;
        }
        self.store.shaped = on;
        if !on {
            self.shapes.over.clear();
            self.shapes.list.clear();
            self.store.slots.iter_mut().for_each(|slot| slot.shapes.clear());
        }
        self.shapes.changed = true;
        // cells have to be marked, or lose their marks, and what is on them now would be read
        // as what lies behind the shapes
        self.lay_ground_again();
    }

    /// Starts the list of a screen with overlays with the shapes of the page.
    pub(super) fn begin_over_shapes(&mut self) {
        let mut over = std::mem::take(&mut self.shapes.over);
        over.clear();
        for (at, &index) in self.order.iter().enumerate() {
            let slot = &self.store.slots[index as usize];
            if !self.overlays.holds(at) && slot.flags & MOUNTED != 0 && !slot.rect.is_empty() {
                over.extend_from_slice(&slot.shapes);
            }
        }
        self.shapes.over = over;
    }

    /// Puts the list of the screen's shapes under its cells and works out which cells they
    /// stand for. `true` when the list is another one.
    pub(super) fn gather_shapes(&mut self) -> bool {
        let changed = std::mem::take(&mut self.shapes.changed);
        let over = self.overlays.composed().is_some();
        // the other buffer's marks are those of when it was last on the screen
        let other = std::mem::replace(&mut self.shapes.was_over, over) != over;
        if over {
            // to be made anew once the page stands alone
            self.shapes.changed = true;
            self.shapes.list.clone_from(&self.shapes.over);
        } else if changed {
            self.shapes.list.clear();
            for &index in &self.order {
                let slot = &self.store.slots[index as usize];
                if slot.flags & MOUNTED != 0 && !slot.rect.is_empty() {
                    self.shapes.list.extend_from_slice(&slot.shapes);
                }
            }
        }
        // grounds are laid as the cells have them
        if let Some((own, shown)) = parts::popup_ground(&self.store.theme, self.shapes.terminal) {
            let grounds = self.shapes.list.iter_mut().filter(|s| s.kind == Kind::Ground);
            grounds.filter(|s| s.fill == own).for_each(|s| s.fill = shown);
        }
        let list = &self.shapes.list;
        let screen = self.overlays.composed().unwrap_or(&mut self.base);
        // a buffer with a list has or had marks
        let other = other && (self.store.shaped || !screen.shapes().is_empty());
        if other {
            screen.mark_all_dirty();
        }
        let changed = screen.shapes() != &list[..];
        if changed {
            mark_changed(screen, list);
        }
        if other || changed || !list.is_empty() {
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
                let reach = shape.spread();
                (reach.y..reach.bottom()).for_each(|y| screen.mark_row(y));
            }
        }
    }
    screen.shapes_mut().clear();
    screen.shapes_mut().extend_from_slice(list);
}
