//! The shapes of the screen (docs/GRAPHICS.md): each widget keeps those it laid at its last
//! paint, and a frame gathers them in paint order under its cells.

use super::{App, MOUNTED, Ui, windows};
use crate::core::canvas::guess::Scratch;
use crate::core::canvas::{Part, PartState, Said, Under, lay_grounds, parts};
use crate::core::theme::{Theme, ThemeRole};
use crate::render::drawing::{BRAILLE_ROW, Units};
use crate::render::shapes::Named;
use crate::render::{CellBuffer, Kind, Over, Scrolled, Shape, Style, among, free_text, mask};
use crate::{Color, Rect, Size};

#[derive(Default)]
pub(super) struct Gathered {
    /// What the widget being painted laid before, and what it lays now.
    old: Vec<Shape>,
    new: Vec<Shape>,
    /// Those of all widgets.
    list: Vec<Shape>,
    /// The drawings of the widgets before the one being painted.
    pub earlier: Vec<Shape>,
    /// Those of the screen with its overlays, made while they are laid.
    over: Vec<Shape>,
    /// What the widget being painted says scrolls, and of the whole screen what may glide, as
    /// `list` and `over`.
    pub said: Vec<Said>,
    windows: Vec<Scrolled>,
    pub over_windows: Vec<Scrolled>,
    /// Some widget's differ from what `list` was made of.
    pub changed: bool,
    /// The last frame was of the screen with overlays.
    was_over: bool,
    /// [`Ui::allow_shapes`] said no.
    pub refused: bool,
    /// The app has animations off: whatever changes is there at once.
    pub still: bool,
    /// The lists of the drawings among all of these, and the free texts.
    pub named: Named,
    /// What the terminal's own ground looks like, once it has said.
    pub terminal: Color,
    /// A test's word that shapes are drawn, where there is no terminal to say it.
    #[cfg(test)]
    pub assumed: bool,
    /// The same of drawings, with how many units a row is high.
    #[cfg(test)]
    pub assumed_sharp: Option<f32>,
    /// And of free texts.
    #[cfg(test)]
    pub assumed_texts: bool,
    #[cfg(test)]
    pub assumed_masks: Option<(u16, u16)>,
    /// The same of a terminal that lets what changes its place glide.
    #[cfg(test)]
    pub assumed_glides: bool,
    /// The size of a cell in the display's pixels where the terminal lays pictures over the
    /// cells.
    pub over_cell: Option<(u16, u16)>,
    /// The terminal paints pictures among the shapes.
    pub among: bool,
    #[cfg(test)]
    pub assumed_among: bool,
    /// That is how it is: the terminal does, and nothing is `still`.
    pub glides: bool,
    /// For putting a free text together.
    line: String,
    /// The last key handed out, and the last one for what scrolls.
    key: u16,
    pub window_key: u16,
    scratch: Scratch,
}

impl Gathered {
    /// Takes a widget's shapes for the time it paints, and answers them with an empty list for
    /// the new ones, what shapes name and the lists for guessing at them.
    pub fn lend(
        &mut self,
        kept: &mut Vec<Shape>,
    ) -> (&[Shape], &mut Vec<Shape>, &mut Named, &mut Scratch) {
        std::mem::swap(&mut self.old, kept);
        self.new.clear();
        (&self.old, &mut self.new, &mut self.named, &mut self.scratch)
    }

    /// The disabled look of what was just laid, as `dim` gives it to the cells: coloured
    /// fills and what stands for them go flat, signs and rims take the dim ink.
    pub fn dim(&mut self, theme: &Theme) {
        let (ink, faint) = (theme.get(ThemeRole::Dim), theme.get(ThemeRole::Faint));
        let (text, fills) = (theme.get(ThemeRole::Text), super::coloured(theme));
        let edge = parts::edge(theme, self.terminal);
        for shape in &mut self.new {
            if let Some(off) = shape.off {
                (shape.fill, shape.fill_to) = (off, None);
                continue;
            }
            if shape.stands.is_some_and(|ground| fills.contains(&ground)) {
                shape.stands = Some(faint);
                if !matches!(shape.kind, Kind::Stroke | Kind::Drawing | Kind::Text | Kind::Mask) {
                    (shape.fill, shape.fill_to) = (faint, None);
                }
            }
            if shape.kind == Kind::Drawing {
                // as every dot it would be made of
                shape.tint(ink, 1.0);
                continue;
            }
            if matches!(shape.kind, Kind::Text | Kind::Mask) {
                (shape.fill, shape.text.bold) = (ink, false);
                continue;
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
            // every character has the dim ink, the half blocks too
            shape.blocks = shape.blocks.map(|_| ink);
        }
    }

    /// Gives the widget what it has laid.
    pub fn keep(&mut self, kept: &mut Vec<Shape>) {
        if !self.glides {
            self.new.iter_mut().for_each(|shape| shape.glides = None);
        }
        // the window knows a shape again by its key where kind and place are the same, and only
        // then can it fade; one that glides it knows by key and kind wherever it was
        let place = |shape: &Shape| {
            (shape.kind, shape.glides, shape.glides.map_or(shape.area, |_| Rect::default()))
        };
        let alike = |(new, old): (&Shape, &Shape)| Shape { key: old.key, ..*new } == *old;
        let same = self.old.len() == self.new.len() && self.new.iter().zip(&self.old).all(alike);
        self.changed |= !same;
        let mut next = 0;
        // free texts, masks and pictures never fade, and need no key
        let fades = |shape: &Shape| {
            !matches!(shape.kind, Kind::Text | Kind::Mask | Kind::Over | Kind::Among)
        };
        for shape in self.new.iter_mut().filter(|shape| fades(shape)) {
            // mostly the list is the last one
            let (before, after) = self.old.split_at_mut(next);
            let found = after.iter_mut().chain(before);
            let mut found = found.enumerate().filter(|(_, old)| old.key != 0);
            shape.key = 0;
            if let Some((at, old)) = found.find(|(_, old)| place(old) == place(shape)) {
                shape.key = std::mem::take(&mut old.key);
                next = (next + at + 1) % self.old.len();
            }
        }
        // with the key of one that glided, another would come from where that was
        let free = self.old.iter().filter(|old| old.key != 0 && old.glides.is_none());
        let mut free = free.map(|old| old.key);
        let keyless = |shape: &&mut Shape| shape.key == 0 && fades(shape);
        for shape in self.new.iter_mut().filter(keyless) {
            shape.key = free.next().unwrap_or_else(|| {
                self.key = self.key.wrapping_add(1).max(1);
                self.key
            });
        }
        std::mem::swap(&mut self.new, kept);
        self.old.clear();
    }

    /// What is below a backdrop fades, as its cells do: text without a colour takes `ink`.
    pub fn fade(&mut self, into: Color, ink: Color) {
        let faded = |color: Color| color.faded(into, 0.5);
        for shape in &mut self.over {
            match shape.kind {
                Kind::Drawing => shape.tint(into, 0.5),
                // its colours are its own: it goes faint by letting the faded page through
                Kind::Over => shape.fill_alpha /= 2,
                // as the cells it is in place of
                Kind::Among => shape.among.faint = true,
                Kind::Text | Kind::Mask => {
                    shape.fill = if shape.fill.is_default() { ink } else { faded(shape.fill) };
                    shape.text.bold = false;
                }
                _ => shape.fill = faded(shape.fill),
            }
            shape.line = faded(shape.line);
            shape.fill_to = shape.fill_to.map(faded);
            shape.stands = shape.stands.map(faded);
            shape.blocks = shape.blocks.map(faded);
        }
    }

    /// Piece `at` of what is dragged, at `rect` with `area` of it to be seen: first the item or
    /// its label, then the chips that say more of it. It lies over `cells`, and `said` has its
    /// own.
    pub fn carried(
        &mut self,
        (cells, said): (&CellBuffer, &CellBuffer),
        (at, rect, area): (usize, Rect, Rect),
        carried: Carried,
        theme: &Theme,
        key: u16,
    ) {
        let ground = theme.overlay_ground();
        let popup = at == 0 || carried.own;
        let part = if popup { Part::Popup(ground) } else { Part::Chip(theme.accent) };
        // what a drag carries is always off the page
        self.surface(cells, Surface { area, shadow: true, from: None, part, theme, key });
        if at > 0 || carried.own || area.is_empty() {
            return;
        }
        let screen = Rect::new(0, 0, cells.width(), cells.height());
        let texts = carried.texts;
        let Some(own) = carried.item else {
            if texts {
                self.centre(said, rect, 0, area.intersect(screen), ground);
            }
            return;
        };
        let mut push = |shape: Shape| {
            let shape = Shape { key: key | 0x8000, fade: 0, ..shape };
            self.over.extend(shape.clipped(screen));
        };
        // the item's cells have the ground of where it was lifted from: the surface shows there
        if !own.is_default() && own != ground {
            push(Shape { area, stands: Some(own), fill_alpha: 0, ..Shape::default() });
        }
        let edge = Rect::new(area.x, area.y, 1, area.h);
        let strip = Part::Strip { ink: theme.accent, ground };
        parts::shapes(strip, edge, PartState::default(), theme, self.terminal, &mut push);
        // a list's own line at the row, a guide or a bar, would be a second one beside the strip
        let beside = said.get(rect.x + 1, rect.y).filter(|cell| {
            let after = said.get(rect.x + 2, rect.y);
            let line = rect.h == 1 && matches!(cell.ch(), '▌' | '▍' | '▎' | '▏');
            line && after.is_some_and(|cell| cell.is_blank())
        });
        if let Some(cell) = beside {
            let stands = Some(if cell.bg.is_default() { ground } else { cell.bg });
            let area = Rect::new(rect.x + 1, rect.y, 1, 1).intersect(area);
            push(Shape { area, stands, every: true, fill_alpha: 0, ..Shape::default() });
        }
        if texts {
            let edge = if beside.is_some() { 2 } else { 1 };
            self.centre(said, rect, edge, area.intersect(screen), ground);
        }
    }

    /// Draws what the one row `rect` of `cells` says in the middle of it: a lifted row's own
    /// first cells, for a mark or an arrow, come along with it. `edge` cells at its left are not
    /// part of what it says and are kept clear.
    fn centre(&mut self, cells: &CellBuffer, rect: Rect, edge: i32, shown: Rect, ground: Color) {
        let from = rect.x + edge;
        let at = |x: i32| cells.get(x, rect.y);
        let written = |x: &i32| at(*x).is_some_and(|cell| !cell.is_blank());
        let mut across = from..rect.right();
        let Some(first) = across.clone().find(written).filter(|_| rect.h == 1) else { return };
        let last = across.rfind(written).unwrap_or(first);
        // twice the columns it goes to the right
        let by = (rect.right() - 1 - last) - (first - rect.x);
        let clear = 2 * first + by >= 2 * from;
        let Some(on) = at(first).map(|cell| cell.bg) else { return };
        // a row that shows more than text goes as it is
        let text = |x: i32| {
            at(x).is_some_and(|cell| {
                let weight = cell.style().without(Style::BOLD);
                let line = cells.underline(x, rect.y);
                (cell.bg == on && cell.place().is_none() && line.is_default())
                    && (cell.is_blank() || weight == Style::NONE)
            })
        };
        if by == 0 || !clear || !(first..=last).all(text) {
            return;
        }
        let stands = Some(if on.is_default() { ground } else { on });
        let mut line = std::mem::take(&mut self.line);
        let mut x = first;
        while x <= last {
            let Some(look) = at(x).map(|cell| (cell.fg, cell.style())) else { break };
            let alike = |x: &i32| at(*x).is_some_and(|c| c.is_blank() || (c.fg, c.style()) == look);
            let end = (x..=last).take_while(alike).last().unwrap_or(x);
            let end = (x..=end).rfind(written).unwrap_or(x);
            line.clear();
            (x..=end).filter_map(at).for_each(|cell| cell.write_to(&mut line));
            if free_text::is_drawable(&line) {
                let run = Rect::new(x, rect.y, end + 1 - x, 1);
                let mut shape = free_text::moved(run, by as f32 / 2.0);
                (shape.fill, shape.stands) = (look.0, stands);
                shape.text.id = self.named.texts.keep(&line);
                shape.text.bold = look.1 == Style::BOLD;
                self.over.extend(shape.clipped(shown));
            }
            x = (end + 1..=last).find(written).unwrap_or(last + 1);
        }
        self.line = line;
    }

    /// Lays a picture over all that has been laid so far, and over the cells, which keep what
    /// they say.
    pub fn lay_picture(&mut self, cells: Rect, over: Over, screen: Rect) {
        self.over.extend(Shape::over(cells, over).clipped(screen));
    }

    /// Something is laid at `area`: pictures over the cells below it give way there, for the
    /// terminal paints them after everything else.
    fn cut_pictures(&mut self, area: Rect) {
        let mut at = 0;
        while let Some(&shape) = self.over.get(at) {
            if shape.kind != Kind::Over || shape.area.intersect(area).is_empty() {
                at += 1;
                continue;
            }
            let before = self.over.len();
            self.over.splice(at..=at, shape.around(area));
            at += self.over.len() + 1 - before;
        }
    }

    /// The surface of what is to be laid over `cells` at `area`: the grounds and pictures it and
    /// its shadow cover, the shadow and the box.
    pub fn surface(&mut self, cells: &CellBuffer, surface: Surface<'_>) {
        let Surface { area, shadow, from: hung, part, theme, key } = surface;
        let terminal = self.terminal;
        let screen = Rect::new(0, 0, cells.width(), cells.height());
        let whole = area.w >= screen.w && area.h >= screen.h;
        let shadow = shadow && !whole && theme.shapes.shadow_strength > 0;
        let spread = Shape { area, ..Shape::default() }.spread();
        let reach = if shadow { spread } else { area };
        self.cover(reach);
        self.cut_pictures(area);
        let from = self.over.len();
        let covered = reach.intersect(screen);
        lay_grounds(cells, &mut self.over, None, from, covered, Under::default());
        if self.among && !whole {
            among::lay(cells, &mut self.over, covered);
        }
        parts::shapes(part, area, PartState::default(), theme, terminal, |mut shape| {
            if shape.kind == Kind::Shadow && !shadow {
                return;
            }
            keep_off(&mut shape, area, hung);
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
        hung: Option<Rect>,
    ) {
        for shape in widgets.flatten() {
            if let Some(mut shape) = shape.clipped(area) {
                keep_off(&mut shape, area, hung);
                if shape.stands == Some(Color::DEFAULT) {
                    shape.stands = Some(ground);
                }
                self.over.push(shape);
            }
        }
    }
}

/// Keeps the shadow of a pop-up at `area`, and of what lies at its edge, off the field it hangs
/// from: it is that of a smaller box, whose blur ends before it gets there.
fn keep_off(shape: &mut Shape, area: Rect, field: Option<Rect>) {
    let Some(field) = field.filter(|_| shape.kind == Kind::Shadow) else { return };
    let is = shape.area;
    let (side, there) = match field.y < area.y {
        true => (1, is.y == area.y),
        false => (3, is.bottom() == area.bottom()),
    };
    if there {
        shape.inset[side] = is.h.saturating_mul(10).clamp(0, 20) as u8;
    }
}

/// The shapes that stand for cells of the terminal's own ground stand for those of `ground`,
/// which those cells were given.
pub(super) fn stand_on(list: &mut [Shape], ground: Color) {
    let stood = list.iter_mut().filter(|s| s.stands == Some(Color::DEFAULT));
    stood.for_each(|shape| shape.stands = Some(ground));
}

/// How what is dragged is drawn.
#[derive(Clone, Copy, Default)]
pub(super) struct Carried {
    /// The ground of the lifted item's cells; `None` where a label stands for it.
    pub item: Option<Color>,
    /// The terminal draws free texts.
    pub texts: bool,
    /// The app painted it: only what stands off the page is added.
    pub own: bool,
}

/// What [`Gathered::surface`] lays.
pub(super) struct Surface<'a> {
    pub area: Rect,
    pub shadow: bool,
    /// What it hangs from: a field over or under it, which its shadow leaves alone.
    pub from: Option<Rect>,
    /// [`Part::Popup`], or another that stands off the page.
    pub part: Part,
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
        let drawn = drawn && !self.shapes.refused;
        self.set_shapes(drawn);
        let glides = self.host.as_ref().is_some_and(|host| host.glides());
        #[cfg(test)]
        let glides = glides || self.shapes.assumed_glides;
        let still = self.shapes.still || self.store.theme.shapes.glide == 0;
        self.set_glides(glides && drawn && !still);
        let sharp = self.host.as_ref().is_some_and(|host| host.draws_drawings());
        let sharp = sharp.then(|| match self.cell_pixels() {
            Size { w: 0, .. } => BRAILLE_ROW,
            cell => cell.h as f32 * 2.0 / cell.w as f32,
        });
        #[cfg(test)]
        let sharp = sharp.or(self.shapes.assumed_sharp);
        self.set_sharp(sharp.filter(|_| drawn));
        let room = self.host.as_ref().map_or(usize::MAX, |host| host.drawing_room());
        if std::mem::replace(&mut self.store.room, room) != room {
            self.invalidate_all();
        }
        let texts = self.host.as_ref().is_some_and(|host| host.draws_texts());
        #[cfg(test)]
        let texts = texts || self.shapes.assumed_texts;
        if std::mem::replace(&mut self.store.texts, texts && drawn) != (texts && drawn) {
            self.lay_ground_again();
        }
        let masks = self.host.as_ref().and_then(|host| host.mask_size()).filter(|_| drawn);
        #[cfg(test)]
        let masks = masks.or(self.shapes.assumed_masks);
        if std::mem::replace(&mut self.store.masks, masks) != masks {
            self.lay_ground_again();
        }
        let over = self.host.as_ref().and_then(|host| host.over_size()).filter(|_| drawn);
        // only what is laid over the screen has such pictures
        self.overlays.changed |= std::mem::replace(&mut self.shapes.over_cell, over) != over;
        let among = self.host.as_ref().is_some_and(|host| host.shows_among());
        #[cfg(test)]
        let among = among || self.shapes.assumed_among;
        let among = among && drawn;
        self.overlays.changed |= std::mem::replace(&mut self.shapes.among, among) != among;
    }

    /// Whether what changes its place glides there from here on.
    fn set_glides(&mut self, on: bool) {
        if self.shapes.glides != on {
            self.shapes.glides = on;
            // some parts are laid otherwise for it
            self.lay_ground_again();
        }
    }

    /// How large a cell is in the units of a [`Canvas::drawing`](crate::core::Canvas::drawing).
    pub fn units(&self) -> Units {
        Units { row: self.store.sharp.unwrap_or(BRAILLE_ROW) }
    }

    /// How many units a cell is high where the terminal draws drawings itself; `None` where
    /// they are made of braille.
    fn set_sharp(&mut self, row: Option<f32>) {
        if self.store.sharp == row {
            return;
        }
        let kind = self.store.sharp.is_some() != row.is_some();
        self.store.sharp = row;
        if kind {
            self.lay_ground_again();
        } else {
            self.invalidate_all();
        }
    }

    /// What the terminal's own ground looks like, which shapes take their colours from where
    /// the theme leaves it showing.
    pub(super) fn set_terminal_ground(&mut self, ground: Color) {
        if self.shapes.terminal != ground {
            self.shapes.terminal = ground;
            if self.store.shaped {
                self.lay_ground_again();
            } else {
                // faint marks of a drawing in braille are mixed with it
                self.invalidate_all();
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

    /// The ground the theme gives the page, for the bottom of the list: what lies on it needs
    /// none laid of its own, and the cells round a raised part can let its shadow show.
    fn page(&self) -> Option<Shape> {
        let fill = self.store.theme.get(self.store.ground?);
        let area = Rect::new(0, 0, self.size.w, self.size.h);
        let kind = Kind::Ground;
        (!fill.is_default()).then_some(Shape { kind, area, fill, ..Shape::default() })
    }

    /// Starts the list of a screen with overlays with the shapes of the page.
    pub(super) fn begin_over_shapes(&mut self) {
        let mut over = std::mem::take(&mut self.shapes.over);
        over.clear();
        over.extend(self.page());
        for (at, &index) in self.order.iter().enumerate() {
            let slot = &self.store.slots[index as usize];
            if !self.overlays.holds(at) && slot.flags & MOUNTED != 0 && !slot.rect.is_empty() {
                over.extend_from_slice(&slot.shapes);
            }
        }
        self.shapes.over = over;
        let mut list = std::mem::take(&mut self.shapes.over_windows);
        list.clear();
        // what has the original look says nothing of what it covers
        if self.shapes.glides && !self.overlays.settings.original_look {
            self.page_windows(&mut list);
        }
        self.shapes.over_windows = list;
    }

    fn page_windows(&self, list: &mut Vec<Scrolled>) {
        let end =
            if self.overlays.is_empty() { self.order.len() } else { self.overlays.range(0).start };
        let screen = Rect::new(0, 0, self.size.w, self.size.h);
        windows::gather(&self.store.slots, &self.order[..end], screen, list);
    }

    /// Puts the list of the screen's shapes under its cells and works out which cells they
    /// stand for. `true` when the list is another one.
    pub(super) fn gather_shapes(&mut self) -> bool {
        let changed = std::mem::take(&mut self.shapes.changed);
        let over = self.overlays.composed().is_some();
        let whole = Rect::new(0, 0, self.size.w, self.size.h);
        // the other buffer's marks are those of when it was last on the screen
        let other = std::mem::replace(&mut self.shapes.was_over, over) != over;
        if over {
            // to be made anew once the page stands alone
            self.shapes.changed = true;
            self.shapes.list.clone_from(&self.shapes.over);
            self.shapes.windows.clone_from(&self.shapes.over_windows);
        } else if changed {
            let page = self.page();
            self.shapes.list.clear();
            self.shapes.list.extend(page);
            for &index in &self.order {
                let slot = &self.store.slots[index as usize];
                if slot.flags & MOUNTED != 0 && !slot.rect.is_empty() {
                    self.shapes.list.extend_from_slice(&slot.shapes);
                }
            }
            let mut list = std::mem::take(&mut self.shapes.windows);
            list.clear();
            if self.shapes.glides {
                self.page_windows(&mut list);
            }
            self.shapes.windows = list;
        }
        if over || changed {
            // a page with nothing on it needs none of its ground
            if let [lone] = self.shapes.list[..]
                && lone.kind == Kind::Ground
            {
                self.shapes.list.clear();
            }
            hush(&mut self.shapes.list, whole);
            let Self { shapes, store, .. } = self;
            let Gathered { list, named: Named { drawings, texts }, .. } = shapes;
            // a widget that is not shown may be again before it paints
            let kept = || store.slots.iter().flat_map(|slot| &slot.shapes);
            if !drawings.is_empty() {
                drawings.sweep(list.iter().chain(kept()));
            }
            if !texts.is_empty() {
                texts.sweep(list.iter().chain(kept()));
            }
        }
        if self.shapes.still {
            self.shapes.list.iter_mut().for_each(|shape| shape.fade = 0);
        }
        // grounds are laid as the cells have them
        if let Some((own, shown)) = parts::popup_ground(&self.store.theme, self.shapes.terminal) {
            let grounds = self.shapes.list.iter_mut().filter(|s| s.kind == Kind::Ground);
            let grounds = grounds.filter(|s| s.page(whole).is_none());
            grounds.filter(|s| s.fill == own).for_each(|s| s.fill = shown);
        }
        let Gathered { list, named, .. } = &mut self.shapes;
        let screen = self.overlays.composed().unwrap_or(&mut self.base);
        if !named.texts.is_empty() {
            free_text::settle(list, &named.texts, screen);
        }
        mask::settle(list, screen, self.store.masks);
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
        let scrolled = screen.scrolled() != &self.shapes.windows[..];
        if scrolled {
            screen.scrolled_mut().clone_from(&self.shapes.windows);
        }
        changed || scrolled
    }
}

/// Takes the shadow or glow from a part on a ground that only cells have. They cover it all
/// round, so that it would show in the corners of the part and nowhere else.
fn hush(list: &mut [Shape], whole: Rect) {
    let page = list.first().and_then(|first| first.page(whole));
    for at in 0..list.len() {
        let cast = list[at];
        if cast.kind != Kind::Shadow || cast.fill.is_default() || cast.strength == 0 {
            continue;
        }
        let here = |s: &&Shape| s.area.contains(cast.area.x, cast.area.y) && s.covers();
        let mut under = list[..at].iter().rev().filter(here);
        let Some(ground) = under.next().filter(|s| s.kind == Kind::Ground) else { continue };
        // the box it is in, as a panel's, may stand for the cells round it
        if page != Some(ground.fill) && !under.any(|s| s.stands == Some(ground.fill)) {
            list[at].strength = 0;
        }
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
