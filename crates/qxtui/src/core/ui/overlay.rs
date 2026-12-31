//! Overlays: widgets open over the screen, each painted into cells of its own and laid over
//! what is below. Closing one needs no repaint of it.

use super::drag::{OnCells, Shows};
use super::shapes::{Carried, Gathered, Surface};
use super::*;
use crate::anim::Easing;
use crate::core::canvas::Part;
use crate::core::theme::ShadowStyle;
use crate::render::Shape;
use crate::render::split::Split;
use crate::{Color, Point};
use std::sync::{Mutex, PoisonError};

/// What a pop-up is, which fixes how the pointer and the keys treat it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverlayKind {
    /// A floating window: a press beside it reaches what is under it, one in it brings it to
    /// the front.
    #[default]
    Window,
    /// Nothing below it takes the pointer while it is open.
    Modal,
    /// A menu or a picker: a press beside it closes it and does nothing else.
    List,
    /// What an input offers while it is typed in, part of its opener: opened or closed, it
    /// leaves what the pointer is over as it is.
    Suggestions,
    /// Only shows: it stays above the other overlays, takes no keys and changes nothing
    /// else.
    Hint,
}

/// What a widget is while it is open over the screen; it says so through [`Widget::overlay`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overlay {
    pub kind: OverlayKind,
    /// Nothing below is painted while it is open: it hides or dims the whole screen.
    pub blocks_base: bool,
    /// What lies below it, beside its box, is faded and stays in sight.
    pub dims: bool,
    /// A press beside its box closes it and does nothing else, as it does for a
    /// [`OverlayKind::List`] without being asked.
    pub outside_closes: bool,
    /// It casts a shadow, where the app has shadows on.
    pub shadow: bool,
    /// It grows open and folds shut, where the app has animations on.
    pub animates: bool,
    /// Pastes for [`Ui::paste_into_focused`] go to it, though the keyboard is elsewhere.
    pub takes_paste: bool,
}

impl Default for Overlay {
    fn default() -> Self {
        Self {
            kind: OverlayKind::Window,
            blocks_base: false,
            dims: false,
            outside_closes: false,
            shadow: true,
            animates: true,
            takes_paste: false,
        }
    }
}

impl Overlay {
    pub(super) fn closes_outside(self) -> bool {
        self.outside_closes || self.kind == OverlayKind::List
    }
}

/// How overlays look and move, the same for all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OverlaySettings {
    /// Off from the start. Set to off, the graphical look's changes of colour do not fade
    /// either; an app that has set nothing has those.
    pub animate: bool,
    pub entrance: Duration,
    pub exit: Duration,
    /// Off from the start.
    pub shadows: bool,
    /// Boxes keep to the top of the screen, for an app that draws in a band of the terminal.
    pub at_top: bool,
    /// A drag entering a window brings it to the front, so that the drop goes where it can be
    /// seen. On from the start.
    pub drag_raises: bool,
    /// Overlays without the solid ground, the fading backdrop and the roomier modal, and a
    /// right drag counted step by step, for the
    /// scripts that compare the screen with a program that has none of them.
    #[doc(hidden)]
    pub original_look: bool,
}

impl Default for OverlaySettings {
    fn default() -> Self {
        Self {
            animate: false,
            entrance: Duration::from_millis(180),
            exit: Duration::from_millis(140),
            shadows: false,
            at_top: false,
            drag_raises: true,
            original_look: false,
        }
    }
}

struct Layer {
    /// What the widget last said of itself.
    what: Overlay,
    root: u32,
    /// Who opened it: what it says is offered there, and it closes when that one leaves.
    owner: Option<WidgetId>,
    focus_before: Option<WidgetId>,
    buf: CellBuffer,
    /// While it grows open: since when.
    opened: Option<Duration>,
    /// How far open it is, 1 when fully.
    reveal: f32,
    /// A frame has found its box. Until then its rect is nothing, or the one it had when
    /// it was last on screen.
    arranged: bool,
    /// The box of the last frame, and where its body was put.
    boxed: Option<Rect>,
    body: Option<Rect>,
    /// Its widgets in the paint order.
    start: usize,
    end: usize,
    /// In front of the ghost of the drag with this serial.
    over_drag: Option<u32>,
    /// Tells it from another that had its root and its place.
    serial: u64,
    /// Rows its buffer had written before the marks were last taken: what has to be blanked
    /// when the buffer is used again.
    written: Vec<bool>,
    strip: Strip,
}

/// What the right strip of a soft shadow looks like follows from all its cells as they are
/// without a shadow, and a frame composes only some rows: so what each row had is kept.
#[derive(Default)]
struct Strip {
    /// By row of the screen: see [`light_text`].
    light: Vec<bool>,
    /// How the strip is drawn.
    flat: bool,
}

impl Layer {
    /// Its buffer, with every row it ever wrote marked.
    fn into_buf(mut self) -> CellBuffer {
        for (y, _) in self.written.iter().enumerate().filter(|(_, written)| **written) {
            self.buf.mark_row(y as i32);
        }
        self.buf
    }
}

/// How a layer is laid: with the rows that were written, all its cells on the screen follow
/// from.
#[derive(PartialEq)]
struct Placed {
    serial: u64,
    /// What of its buffer is shown, `None` while it has painted nothing.
    rect: Option<Rect>,
    within: Rect,
    shadow: bool,
    fades: bool,
}

/// What travels with the pointer during a drag: an overlay as the others are, but one that
/// holds no widget.
struct DragLayer {
    serial: u32,
    buf: CellBuffer,
    /// Where the ghost's words are put together, frame after frame.
    line: String,
    /// What pictures the app's own look of it showed on the last frame.
    pictures: Vec<u32>,
    on_cells: OnCells,
    opened: Option<Duration>,
    reveal: f32,
    /// Nothing of it was on the last frame: the window system draws what is dragged.
    hidden: bool,
}

/// A closed overlay's last frame, folding shut.
struct Ghost {
    buf: CellBuffer,
    rects: Vec<Rect>,
    /// What of the screen stands on the overlays' ground.
    boxed: Rect,
    shadow: bool,
    /// Whether it casts a shadow where shapes are drawn.
    lifted: bool,
    /// For what was dragged.
    carried: Option<Carried>,
    /// What the widgets had laid, and what tells its surface from another.
    shapes: Vec<Shape>,
    key: u16,
    closed: Duration,
    from: f32,
    reveal: f32,
}

#[derive(Default)]
pub(super) struct Overlays {
    /// Bottom to top.
    layers: Vec<Layer>,
    ghosts: Vec<Ghost>,
    drag: Option<DragLayer>,
    pub(super) settings: OverlaySettings,
    /// The screen with the overlays laid over it, while there are any.
    back: Option<CellBuffer>,
    /// `back` holds the last frame.
    live: bool,
    /// Rows the overlays covered in the last frame.
    rows: Vec<bool>,
    /// The layers as the last frame laid them.
    laid: Vec<Placed>,
    /// The last frame also showed a ghost or what a drag carries, which `laid` says
    /// nothing of.
    passing: bool,
    layers_opened: u64,
    /// The layers or what they cover changed, whether or not a widget painted.
    pub(super) changed: bool,
    /// A box or a body moved: the overlays are to be laid out, whatever the base needs.
    relayout: bool,
    /// Overlays taken off the screen and kept, to show again, and who had opened them.
    pub(super) hidden: Vec<(WidgetId, Option<WidgetId>)>,
    // kept for their capacity
    rects: Vec<Rect>,
    placing: Vec<Placed>,
    changed_rows: Vec<bool>,
    /// Buffers of layers that left, for the ones to come: a screen of cells is too much to
    /// allocate each time something opens.
    spare: Vec<CellBuffer>,
    dim: Dim,
}

/// The dimming of what lies under an overlay, split over cores; a unit is a cell.
struct Dim(Split);

impl Default for Dim {
    fn default() -> Self {
        // about what a cell took on a desktop processor of 2023; it learns what it takes here
        Self(Split::new(2000))
    }
}

impl Overlays {
    /// Takes each strip's look from what its rows had. Where one turns, its rows were drawn
    /// the old way: they become the ones to compose, and `true`.
    fn turn_strips(&mut self, changed: &mut [bool]) -> bool {
        let mut turned = false;
        for (layer, placed) in self.layers.iter_mut().zip(&self.laid) {
            let Some(rect) = placed.rect.filter(|_| placed.shadow) else { continue };
            let height = layer.strip.light.len() as i32;
            let from = (rect.y + 1).clamp(0, height) as usize;
            let rows = from..(rect.bottom().clamp(0, height) as usize).max(from);
            let flat = layer.strip.light[rows.clone()].contains(&true);
            if std::mem::replace(&mut layer.strip.flat, flat) != flat {
                if !std::mem::replace(&mut turned, true) {
                    changed.fill(false);
                }
                changed[rows].fill(true);
            }
        }
        turned
    }

    /// A blank buffer of `size` with no row marked.
    fn blank(&mut self, size: Size) -> CellBuffer {
        let Some(mut buf) = self.spare.pop() else {
            let mut buf = CellBuffer::new(size.w, size.h);
            buf.clear_dirty();
            return buf;
        };
        if (buf.width(), buf.height()) == (size.w, size.h) {
            buf.blank_written();
        } else {
            buf.resize(size.w, size.h, false);
            buf.clear_dirty();
        }
        buf
    }

    /// Keeps a buffer for later: two cover one closing while the next opens.
    fn keep(&mut self, buf: CellBuffer) {
        if self.spare.len() < 2 {
            self.spare.push(buf);
        }
    }

    /// For what the look of a layer follows from beside its cells and how it lies: the
    /// next frame is composed whole.
    pub(super) fn lay_again(&mut self) {
        self.laid.clear();
    }

    /// Where the overlays start in the paint order, when they were laid out on their own.
    pub(super) fn take_relayout(&mut self) -> Option<usize> {
        let relayout = std::mem::take(&mut self.relayout);
        self.layers.first().filter(|_| relayout).map(|layer| layer.start)
    }

    /// Whether the widget at this place of the paint order is in an overlay.
    pub(super) fn holds(&self, at: usize) -> bool {
        self.layers.iter().any(|layer| (layer.start..layer.end).contains(&at))
    }

    pub(super) fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }

    /// Where a layer of this kind goes to be in front: below the hints, unless it is one.
    fn front_of(&self, kind: OverlayKind) -> usize {
        let hint = |layer: &Layer| layer.what.kind == OverlayKind::Hint;
        match kind {
            OverlayKind::Hint => self.layers.len(),
            _ => self.layers.iter().position(hint).unwrap_or(self.layers.len()),
        }
    }

    /// Whether a frame has shown the layer.
    pub(super) fn seen(&self, layer: usize) -> bool {
        self.layers[layer].arranged
    }

    pub(super) fn len(&self) -> usize {
        self.layers.len()
    }

    pub(super) fn root(&self, layer: usize) -> u32 {
        self.layers[layer].root
    }

    /// The box a layer had in the last frame.
    pub(super) fn boxed(&self, layer: usize) -> Option<Rect> {
        self.layers[layer].boxed
    }

    /// The layer whose root is in `slot`.
    pub(super) fn layer_of(&self, slot: u32) -> Option<usize> {
        self.layers.iter().position(|l| l.root == slot)
    }

    pub(super) fn owner_of(&self, slot: u32) -> Option<WidgetId> {
        self.layers.get(self.layer_of(slot)?)?.owner
    }

    /// Where a layer's widgets are in the paint order.
    pub(super) fn range(&self, layer: usize) -> std::ops::Range<usize> {
        self.layers[layer].start..self.layers[layer].end
    }

    pub(super) fn set_range(&mut self, layer: usize, start: usize, end: usize) {
        (self.layers[layer].start, self.layers[layer].end) = (start, end);
    }

    pub(super) fn buf_mut(&mut self, layer: usize) -> &mut CellBuffer {
        &mut self.layers[layer].buf
    }

    /// The cells the last frame showed, when they are not the base's.
    pub(super) fn shown(&self) -> Option<&CellBuffer> {
        self.back.as_ref().filter(|_| self.live)
    }

    /// The cells of the screen while a layer dims what is below it.
    pub(super) fn dimmed(&self) -> Option<&CellBuffer> {
        self.shown().filter(|_| self.laid.iter().any(|placed| placed.fades))
    }

    /// The buffer to send, when it is not the base.
    pub(super) fn composed(&mut self) -> Option<&mut CellBuffer> {
        self.back.as_mut().filter(|_| self.live)
    }

    /// The screen has another size.
    pub(super) fn resize(&mut self, size: Size) {
        for layer in &mut self.layers {
            layer.buf.resize(size.w, size.h, false);
            layer.written.clear();
        }
        self.ghosts.clear();
        if let Some(drag) = &mut self.drag {
            drag.buf.resize(size.w, size.h, false);
        }
        self.live = false;
        self.changed = true;
    }

    /// Whether an entrance or an exit is under way.
    pub(super) fn animating(&self) -> bool {
        !self.ghosts.is_empty()
            || self.layers.iter().any(|l| l.opened.is_some())
            || self.drag.as_ref().is_some_and(|d| d.opened.is_some())
    }

    /// When the first of them is over.
    pub(super) fn next_end(&self) -> Option<Duration> {
        let (entrance, exit) = (self.settings.entrance, self.settings.exit);
        let layers = self.layers.iter().map(|l| l.opened);
        let opened = layers.chain(self.drag.iter().map(|d| d.opened)).flatten();
        let ghosts = self.ghosts.iter().map(|g| g.closed.saturating_add(exit));
        opened.map(|since| since.saturating_add(entrance)).chain(ghosts).min()
    }

    /// Moves entrances and exits on to `now`.
    pub(super) fn tick(&mut self, now: Duration) {
        let progress = |since: Duration, over: Duration| {
            if over.is_zero() {
                1.0
            } else {
                (now.saturating_sub(since).as_secs_f64() / over.as_secs_f64()).min(1.0) as f32
            }
        };
        let (entrance, exit) = (self.settings.entrance, self.settings.exit);
        let layers = self.layers.iter_mut().map(|l| (&mut l.opened, &mut l.reveal));
        let drag = self.drag.iter_mut().map(|d| (&mut d.opened, &mut d.reveal));
        for (opened, reveal) in layers.chain(drag) {
            let Some(since) = *opened else { continue };
            let t = progress(since, entrance);
            *reveal = Easing::OutCubic.apply(t);
            if t >= 1.0 {
                *reveal = 1.0;
                *opened = None;
            }
            self.changed = true;
        }
        let ghosts = self.ghosts.len();
        let mut at = 0;
        while at < self.ghosts.len() {
            let ghost = &mut self.ghosts[at];
            let t = progress(ghost.closed, exit);
            ghost.reveal = ghost.from + (0.0 - ghost.from) * Easing::InQuad.apply(t);
            if t < 1.0 {
                at += 1;
            } else {
                let gone = self.ghosts.remove(at);
                self.keep(gone.buf);
            }
        }
        self.changed |= ghosts > 0;
    }
}

/// A rect grown `p` of the way out from its centre: the height from one row, the width from
/// 40%, so it reads as a card opening and not as a curtain.
fn reveal(rect: Rect, p: f32) -> Rect {
    if p >= 1.0 {
        return rect;
    }
    let part =
        |full: i32, of: f32| ((full as f32 * of).ceil() as i32).clamp(full.min(1), full.max(0));
    let w = part(rect.w, 0.4 + 0.6 * p);
    let h = part(rect.h, p);
    Rect::new(rect.x + (rect.w - w) / 2, rect.y + (rect.h - h) / 2, w, h)
}

impl<A: App> Ui<A> {
    /// Opens `widget` over the screen, in front of the other overlays. What it says reaches the
    /// app through [`Ui::on`]; close it with [`Ui::close`].
    pub fn open<M, P: Place<A, M>>(&mut self, widget: P) -> Id<P::Widget> {
        self.open_for(None, widget)
    }

    pub(crate) fn open_for<M, P: Place<A, M>>(
        &mut self,
        owner: Option<WidgetId>,
        widget: P,
    ) -> Id<P::Widget> {
        let index = self.insert(widget.node());
        self.push_layer(index, owner);
        self.store.id(index).cast()
    }

    /// Opens again an overlay taken out with [`Ui::hide`], or puts a widget that is in no
    /// tree over the screen. `false` for one that is on screen or gone.
    pub fn show(&mut self, id: impl Into<WidgetId>) -> bool {
        let Some(index) = self.store.find(id.into()) else { return false };
        let slot = &self.store.slots[index];
        if slot.flags & MOUNTED != 0 || slot.parent != NONE {
            return false;
        }
        let id = self.store.id(index as u32);
        let owner = self.overlays.hidden.iter().find(|h| h.0 == id).and_then(|h| h.1);
        // what a widget opened is shown only while that widget is on screen
        if owner.is_some_and(|o| !self.is_mounted(o)) {
            return false;
        }
        self.overlays.hidden.retain(|h| h.0 != id);
        self.push_layer(index as u32, owner);
        true
    }

    /// Closes an overlay and destroys its widgets.
    pub fn close(&mut self, id: impl Into<WidgetId>) {
        let id = id.into();
        let kept = self.overlays.hidden.iter().any(|h| h.0 == id);
        if self.is_open(id) || kept {
            self.remove(id);
        }
    }

    /// Takes an overlay off the screen and keeps its widgets, to [`Ui::show`] again. It
    /// still belongs to the widget that opened it, and is closed when that one is.
    pub fn hide(&mut self, id: impl Into<WidgetId>) {
        let id = id.into();
        if self.is_open(id) {
            self.detach(id);
        }
    }

    pub fn is_open(&self, id: impl Into<WidgetId>) -> bool {
        let found = self.store.find(id.into());
        found.is_some_and(|i| self.overlays.layer_of(i as u32).is_some())
    }

    pub fn overlay_count(&self) -> usize {
        self.overlays.len()
    }

    /// The `i`th overlay from the bottom.
    pub fn overlay_at(&self, i: usize) -> Option<WidgetId> {
        (i < self.overlays.len()).then(|| self.store.id(self.overlays.root(i)))
    }

    pub fn overlay_settings(&self) -> OverlaySettings {
        self.overlays.settings
    }

    pub fn set_overlay_settings(&mut self, settings: OverlaySettings) {
        self.overlays.settings = settings;
        self.store.overlays_at_top = settings.at_top;
        self.store.original_look = settings.original_look;
        self.shapes.still = !settings.animate;
        self.shapes.changed = true;
        self.overlays.lay_again();
        self.overlays.changed = true;
        self.needs_layout = true;
    }

    /// Brings the overlay that `id` is or sits in in front of the others.
    pub fn bring_to_front(&mut self, id: impl Into<WidgetId>) {
        self.raise(id.into(), false);
    }

    /// `pressed`: asked for by the pointer, a press or a drag coming in, which an overlay may
    /// refuse.
    pub(super) fn raise(&mut self, id: WidgetId, pressed: bool) {
        let Some(layer) = self.layer_holding(id) else { return };
        let kind = self.overlay_of(self.overlays.root(layer)).kind;
        let top = (layer + 1..self.overlays.front_of(kind)).all(|at| self.opened_from(at, layer));
        // a drag's ghost counts as one more: what is raised past it stays in front, but a
        // press puts it back on top
        let over_drag = (!pressed && self.dragging).then_some(self.drag_serial);
        if top && (over_drag.is_none() || self.overlays.layers[layer].over_drag == over_drag) {
            return;
        }
        if pressed && !matches!(kind, OverlayKind::Window | OverlayKind::Modal) {
            return;
        }
        if pressed {
            for layer in &mut self.overlays.layers {
                layer.over_drag = None;
            }
        }
        // its lists stay over it: one left behind would be open where nobody sees it
        let lists: Vec<usize> =
            (layer + 1..self.overlays.len()).filter(|&at| self.opened_from(at, layer)).collect();
        let mut moved: Vec<Layer> =
            lists.iter().rev().map(|&at| self.overlays.layers.remove(at)).collect();
        moved.push(self.overlays.layers.remove(layer));
        moved.reverse();
        let over_drag = over_drag.or(moved[0].over_drag.filter(|_| !pressed));
        for layer in &mut moved {
            layer.over_drag = over_drag;
        }
        let at = self.overlays.front_of(moved[0].what.kind);
        self.overlays.layers.splice(at..at, moved);
        self.tree_changed = true;
        self.overlays.changed = true;
    }

    /// Whether the layer `at` is a list opened from `base`, or from such a list.
    fn opened_from(&self, mut at: usize, base: usize) -> bool {
        loop {
            let layer = &self.overlays.layers[at];
            if !matches!(layer.what.kind, OverlayKind::List | OverlayKind::Suggestions) {
                return false;
            }
            match layer.owner.and_then(|owner| self.layer_holding(owner)) {
                Some(from) if from == base => return true,
                // only downwards, so this ends
                Some(from) if from < at => at = from,
                _ => return false,
            }
        }
    }

    /// The layer the widget is in; `None` in the base.
    pub(super) fn layer_holding(&self, id: WidgetId) -> Option<usize> {
        if self.overlays.is_empty() {
            return None;
        }
        let mut at = self.store.find(id)? as u32;
        while self.store.slots[at as usize].parent != NONE {
            at = self.store.slots[at as usize].parent;
        }
        self.overlays.layer_of(at)
    }

    pub(super) fn overlay_of(&self, slot: u32) -> Overlay {
        match self.store.slots[slot as usize].widget.as_deref() {
            Some(widget) => widget.overlay(),
            // it is out while its own handler runs, which is when one closes itself
            None => self
                .overlays
                .layer_of(slot)
                .map_or_else(Overlay::default, |at| self.overlays.layers[at].what),
        }
    }

    pub(super) fn push_layer(&mut self, index: u32, owner: Option<WidgetId>) {
        let size = self.size;
        let what = self.overlay_of(index);
        let animates = self.overlays.settings.animate && what.animates;
        let buf = self.overlays.blank(size);
        self.overlays.layers_opened += 1;
        // a suggestion list opens for the field with the keyboard, and lies just over that:
        // what was opened over the field since stays over its list
        let at = match what.kind {
            OverlayKind::Suggestions => {
                let held = self.focused().and_then(|id| self.layer_holding(id));
                held.map_or(0, |layer| layer + 1)
            }
            kind => self.overlays.front_of(kind),
        };
        let layer = Layer {
            serial: self.overlays.layers_opened,
            written: Vec::new(),
            strip: Strip::default(),
            root: index,
            what,
            owner: owner.filter(|&o| self.store.find(o).is_some()),
            focus_before: self.focused(),
            buf,
            opened: animates.then(|| self.timers.clock.now()),
            reveal: if animates { 0.0 } else { 1.0 },
            arranged: false,
            boxed: None,
            body: None,
            start: 0,
            end: 0,
            over_drag: self.dragging.then_some(self.drag_serial),
        };
        self.overlays.layers.insert(at, layer);
        self.mount(index);
        self.overlays.changed = true;
        // a hint is about what is hovered: showing one is no reason to forget it
        if !matches!(what.kind, OverlayKind::Suggestions | OverlayKind::Hint) {
            self.reset_hover();
        }
    }

    /// The drag's ghost goes in front of every overlay there is.
    pub(super) fn open_drag_layer(&mut self) {
        let animate = self.overlays.settings.animate;
        let buf = self.overlays.blank(self.size);
        self.overlays.drag = Some(DragLayer {
            serial: self.drag_serial,
            buf,
            line: String::new(),
            pictures: Vec::new(),
            on_cells: OnCells::default(),
            opened: animate.then(|| self.timers.clock.now()),
            reveal: if animate { 0.0 } else { 1.0 },
            hidden: false,
        });
        self.overlays.changed = true;
        // as for any overlay that comes or goes
        self.needs_layout = true;
    }

    pub(super) fn drag_pictures(&mut self) -> Option<&mut OnCells> {
        self.overlays.drag.as_mut().map(|layer| &mut layer.on_cells)
    }

    /// These pictures look different now: what travels with the pointer may show one.
    pub(in crate::core) fn drag_layer_follows(&mut self, news: &[u32]) {
        let shows = |layer: &DragLayer| layer.pictures.iter().any(|id| news.contains(id));
        self.overlays.changed |= self.overlays.drag.as_ref().is_some_and(shows);
    }

    /// The window system draws the drag now: its ghost here goes at once.
    pub(super) fn hide_drag_layer(&mut self) {
        if let Some(layer) = &mut self.overlays.drag {
            layer.hidden = true;
        }
    }

    /// Takes `drag`'s ghost away: with animations, its last frame folds shut.
    pub(super) fn close_drag_layer(&mut self, drag: &Drag) {
        let Some(mut layer) = self.overlays.drag.take_if(|l| l.serial == drag.serial) else {
            return;
        };
        self.overlays.changed = true;
        self.needs_layout = true;
        let folds = !layer.hidden && !drag.waits() && !layer.on_cells.takes_over();
        if !self.overlays.settings.animate || !folds {
            self.overlays.keep(layer.buf);
            return;
        }
        let mut rects = Vec::new();
        // painted apart, so the last frame's cells stay what folds
        let mut unused = self.overlays.blank(self.size);
        self.paint_drag_ghost(drag, &mut unused, &mut rects, (&mut layer.line, &mut Vec::new()));
        self.overlays.keep(unused);
        let shadow = self.shadows_under(&rects);
        let from = if layer.opened.take().is_some() { layer.reveal } else { 1.0 };
        let closed = self.timers.clock.now();
        // the ghost of a drag is all box
        let boxed = Rect::new(0, 0, self.size.w, self.size.h);
        let (shapes, key) = (Vec::new(), layer.serial as u16);
        let buf = layer.buf;
        let lifted = true;
        let (carried, reveal) = (Some(self.carried(drag)), from);
        self.overlays.ghosts.push(Ghost {
            buf,
            rects,
            boxed,
            shadow,
            lifted,
            carried,
            shapes,
            key,
            closed,
            from,
            reveal,
        });
    }

    fn shadows_under(&self, rects: &[Rect]) -> bool {
        self.overlays.settings.shadows
            && !rects.is_empty()
            && rects.iter().all(|r| r.w < self.size.w || r.h < self.size.h)
    }

    /// Takes the layer of the root in `slot` away, before its widgets leave. Answers who had
    /// the keyboard when it opened.
    pub(super) fn drop_layer(&mut self, slot: u32) -> Option<Option<WidgetId>> {
        let at = self.overlays.layer_of(slot)?;
        // a suggestion list comes and goes with what is typed: folding it shut would leave a
        // box that offers nothing
        let animates = self.overlays.settings.animate && {
            let what = self.overlay_of(slot);
            what.animates && what.kind != OverlayKind::Suggestions
        };
        let rects = animates.then(|| self.painted_rects(slot));
        let shadow = rects.as_ref().is_some_and(|rects| self.casts_shadow(slot, rects));
        let layer = self.overlays.layers.remove(at);
        // its widgets are about to leave, and the ghost has their cells
        let widgets = self.order.get(layer.start..layer.end).unwrap_or_default();
        let shapes: Vec<Shape> =
            widgets.iter().flat_map(|&i| self.store.slots[i as usize].shapes.clone()).collect();
        let (key, lifted) = (layer.serial as u16, layer.what.shadow);
        let kind = layer.what.kind;
        let focus_before = layer.focus_before;
        // one that would give the keyboard into this hands it where this would have
        for other in &mut self.overlays.layers {
            if other.focus_before.is_some_and(|id| self.store.within(id, slot)) {
                other.focus_before = focus_before;
            }
        }
        let from = if layer.opened.is_some() { layer.reveal } else { 1.0 };
        let boxed = layer.boxed.unwrap_or(Rect::new(0, 0, self.size.w, self.size.h));
        let buf = layer.into_buf();
        if let Some(rects) = rects {
            // it folds shut from wherever it had got to
            self.overlays.ghosts.push(Ghost {
                buf,
                rects,
                boxed,
                lifted,
                carried: None,
                shapes,
                key,
                shadow,
                closed: self.timers.clock.now(),
                from,
                reveal: from,
            });
        } else {
            self.overlays.keep(buf);
        }
        self.overlays.changed = true;
        if !matches!(kind, OverlayKind::Suggestions | OverlayKind::Hint) {
            self.reset_hover();
        }
        let toast = self.store.toasts.open.take_if(|open| open.index == slot).is_some();
        // The keyboard was never its own. A suggestion list is for its input, which may have
        // lost it; a toast goes seconds after it came, and nobody waits for the keyboard then.
        if toast || kind == OverlayKind::Suggestions { Some(None) } else { Some(focus_before) }
    }

    /// Closes what widgets that are gone had opened, and with `left`, what it and the
    /// widgets under it had, as they go off the screen. Only those: an overlay opened by a
    /// widget that was off the screen already stays until that one is destroyed.
    pub(super) fn close_orphans(&mut self, left: Option<u32>) {
        loop {
            let gone = |owner: WidgetId| self.store.find(owner).is_none();
            let leaves = |owner| left.is_some_and(|top| self.store.within(owner, top));
            let orphan = self
                .overlays
                .layers
                .iter()
                .find(|layer| layer.owner.is_some_and(|owner| gone(owner) || leaves(owner)))
                .map(|layer| self.store.id(layer.root));
            // a hidden one stays while its opener is only off the screen
            let orphan = orphan.or_else(|| {
                let hidden = self.overlays.hidden.iter();
                hidden.filter(|h| h.1.is_some_and(gone)).map(|h| h.0).next()
            });
            let Some(root) = orphan else { return };
            self.remove(root);
        }
    }

    pub(super) fn close_pointer_menus(&mut self) {
        loop {
            let mut open = (0..self.overlays.len()).map(|at| self.store.id(self.overlays.root(at)));
            let menu = open.find(|&id| {
                self.get(id.cast::<ContextMenu<A>>()).is_some_and(ContextMenu::at_pointer)
            });
            let Some(menu) = menu else { return };
            self.close(menu);
        }
    }

    pub(super) fn is_mounted(&self, id: WidgetId) -> bool {
        self.store.find(id).is_some_and(|i| self.store.slots[i].flags & MOUNTED != 0)
    }

    /// The box an overlay takes of the screen; `None`: all of it.
    pub(super) fn box_of(&self, app: &A, slot: u32) -> Option<Rect> {
        let widget = self.store.slots[slot as usize].widget.as_deref()?;
        let view = self.view_of(app, slot, self.timers.clock.now());
        widget.overlay_box(&view, Rect::new(0, 0, self.size.w, self.size.h))
    }

    /// Whether the cell is inside the overlay: a press beside is no press on it.
    pub(super) fn owns(&self, app: &A, layer: usize, at: Point) -> bool {
        let slot = self.overlays.root(layer);
        let layer = &self.overlays.layers[layer];
        match layer.boxed {
            _ if !layer.arranged => false,
            Some(boxed) => boxed.contains(at.x, at.y) && self.hit_test(app, slot, at.x, at.y),
            None => self.store.slots[slot as usize].rect.contains(at.x, at.y),
        }
    }

    /// Whether an overlay hides the screen below it.
    pub(super) fn base_blocked(&self) -> bool {
        let mut layers = 0..self.overlays.len();
        layers.any(|i| self.hides_below(self.overlays.root(i)))
    }

    fn hides_below(&self, slot: u32) -> bool {
        let what = self.overlay_of(slot);
        what.blocks_base || what.dims && self.overlays.settings.original_look
    }

    /// The cells an overlay's layer shows, from the box of its last frame.
    fn painted_rects(&self, slot: u32) -> Vec<Rect> {
        let mut rects = Vec::new();
        self.add_painted_rects(slot, &mut rects);
        rects
    }

    fn add_painted_rects(&self, slot: u32, rects: &mut Vec<Rect>) {
        let Some(at) = self.overlays.layer_of(slot) else { return };
        let layer = &self.overlays.layers[at];
        let screen = self.store.slots[slot as usize].rect;
        // it has painted nothing
        if !layer.arranged {
            return;
        }
        if self.hides_below(slot) {
            rects.push(screen);
            return;
        }
        rects.push(layer.boxed.unwrap_or(screen));
    }

    /// A shadow only makes sense under something floating: an overlay over the whole screen
    /// has nowhere to cast one.
    fn casts_shadow(&self, slot: u32, rects: &[Rect]) -> bool {
        self.overlay_of(slot).shadow && self.shadows_under(rects)
    }

    /// Where a widget places its first child while it covers the screen; `None`: layout does.
    fn body_of(&self, app: &A, slot: u32) -> Option<Rect> {
        let widget = self.store.slots[slot as usize].widget.as_deref()?;
        let view = self.view_of(app, slot, self.timers.clock.now());
        widget.body_rect(&view, Rect::new(0, 0, self.size.w, self.size.h))
    }

    /// Asks every overlay for its box and puts its widgets there. Run before painting.
    pub(super) fn arrange_overlays(&mut self, app: &A) {
        // a toast last: its place can depend on the boxes of all the others
        let toast = self.store.toasts.open.and_then(|open| self.overlays.layer_of(open.index));
        self.store.toasts.below = 0;
        let others = (0..self.overlays.len()).filter(|&at| Some(at) != toast);
        for at in others.chain(toast) {
            let slot = self.overlays.root(at);
            self.overlays.layers[at].what = self.overlay_of(slot);
            let (boxed, body) = (self.box_of(app, slot), self.body_of(app, slot));
            // a menu may hang down to the last row, which would leave a toast no place
            let menu = self.overlays.layers[at].what.kind == OverlayKind::Suggestions
                || self.get(self.store.id(slot).cast::<ContextMenu<A>>()).is_some();
            if let Some(boxed) = boxed.filter(|_| Some(at) != toast && !menu) {
                self.store.toasts.below = self.store.toasts.below.max(boxed.bottom());
            }
            let layer = &mut self.overlays.layers[at];
            layer.arranged = true;
            if (layer.boxed, layer.body) != (boxed, body) {
                (layer.boxed, layer.body) = (boxed, body);
                self.overlays.changed = true;
                self.mark(slot as usize);
                self.overlays.relayout = true;
            }
        }
        if !self.needs_layout && !self.overlays.relayout {
            return;
        }
        let screen = Rect::new(0, 0, self.size.w, self.size.h);
        let now = self.timers.clock.now();
        for at in 0..self.overlays.len() {
            let layer = &self.overlays.layers[at];
            let (node, body) = (self.store.slots[layer.root as usize].node, layer.body);
            let mut content =
                Measure { store: &mut self.store, node_slots: &self.node_slots, app, now };
            match body {
                // placed by the widget's own rule, not by the flex pass
                Some(body) => {
                    self.layout.pin(node, screen);
                    if let Some(&child) = self.layout.children(node).first() {
                        self.layout.fill(child, body, &mut content);
                    }
                }
                None => self.layout.fill(node, screen, &mut content),
            }
        }
    }

    /// Puts together the cells to send: nothing to do while the base's own are those, else
    /// the base with the overlays laid over it. Only the rows that can differ are redone:
    /// those the base or a layer wrote, while the layers lie as they did.
    pub(super) fn compose_layers(&mut self) {
        let Ui { overlays, base, size, .. } = self;
        if overlays.layers.is_empty() && overlays.ghosts.is_empty() && overlays.drag.is_none() {
            if std::mem::take(&mut overlays.live) {
                for (y, covered) in overlays.rows.iter().enumerate() {
                    if *covered {
                        base.mark_row(y as i32);
                    }
                }
                overlays.rows.clear();
                // rows the writer has not had yet are marked on the composed cells, not here
                if let Some(back) = &mut overlays.back {
                    for (y, _) in back.row_dirty().iter().enumerate().filter(|(_, unsent)| **unsent)
                    {
                        base.mark_row(y as i32);
                    }
                    back.clear_dirty();
                }
            }
            return;
        }
        let back = overlays.back.get_or_insert_with(|| CellBuffer::new(size.w, size.h));
        if back.width() != size.w || back.height() != size.h {
            back.resize(size.w, size.h, false);
            overlays.live = false;
        }
        let height = size.h as usize;
        overlays.rows.resize(height, false);

        let mut placing = std::mem::take(&mut self.overlays.placing);
        self.place_layers(&mut placing);
        let Ui { overlays, base, store, .. } = self;
        let passing = !overlays.ghosts.is_empty() || overlays.drag.is_some();
        let same = overlays.live && !passing && !overlays.passing && overlays.laid == placing;
        overlays.placing = std::mem::replace(&mut overlays.laid, placing);
        overlays.passing = passing;

        // taken back to the base: the rows written and, unless the layers lie as they did,
        // those they covered
        let mut changed = std::mem::take(&mut overlays.changed_rows);
        changed.clear();
        changed.extend_from_slice(base.row_dirty());
        for layer in &mut overlays.layers {
            layer.written.resize(height, false);
            layer.strip.light.resize(height, false);
            let rows = changed.iter_mut().zip(&mut layer.written);
            for ((changed, written), &dirty) in rows.zip(layer.buf.row_dirty()) {
                *changed |= dirty;
                *written |= dirty;
            }
            layer.buf.clear_dirty();
        }
        let soft = store.theme.shadow_style == ShadowStyle::Soft;
        let strips = soft && !overlays.settings.original_look;
        // shapes lie under all of the screen: with them it is composed whole, every time
        let shaped = store.shaped;
        let mut same = same && !shaped;
        loop {
            let Ui { overlays, base, .. } = self;
            let back = overlays.back.as_mut().expect("made above");
            for (y, &written) in changed.iter().enumerate() {
                let redone = if same {
                    written
                } else {
                    shaped || !overlays.live || base.row_dirty()[y] || overlays.rows[y]
                };
                if redone {
                    back.copy_row(base, y);
                    if overlays.live || base.row_dirty()[y] {
                        back.mark_row(y as i32);
                    }
                }
            }
            overlays.live = true;
            base.clear_dirty();
            if same {
                let mut at = 0;
                while at < height {
                    let run = changed[at..].iter().take_while(|&&changed| changed).count();
                    if run > 0 {
                        self.lay_over(Rect::new(0, at as i32, self.size.w, run as i32));
                    }
                    at += run + 1;
                }
            } else {
                self.overlays.rows.fill(false);
                if shaped {
                    self.begin_over_shapes();
                }
                self.lay_over(Rect::new(0, 0, self.size.w, self.size.h));
            }
            if !strips || !self.overlays.turn_strips(&mut changed) {
                break;
            }
            // something passing over the screen is laid from all its cells, every time
            same = !self.overlays.passing && !shaped;
        }
        self.overlays.changed_rows = changed;
    }

    fn place_layers(&mut self, placing: &mut Vec<Placed>) {
        placing.clear();
        let original = self.overlays.settings.original_look;
        let mut rects = std::mem::take(&mut self.overlays.rects);
        for at in 0..self.overlays.len() {
            let slot = self.overlays.root(at);
            rects.clear();
            self.add_painted_rects(slot, &mut rects);
            let shadow = self.casts_shadow(slot, &rects);
            let fades = !original && !rects.is_empty() && self.overlay_of(slot).dims;
            let layer = &self.overlays.layers[at];
            placing.push(Placed {
                serial: layer.serial,
                rect: rects.first().map(|&rect| reveal(rect, layer.reveal)),
                within: layer.boxed.unwrap_or(Rect::new(0, 0, self.size.w, self.size.h)),
                shadow,
                fades,
            });
        }
        self.overlays.rects = rects;
    }

    /// Ghosts first, then the overlays from the bottom, each narrowed to how far it is open,
    /// fading what is below and casting its shadow first. Writes within `band` only.
    fn lay_over(&mut self, band: Rect) {
        let Some(mut back) = self.overlays.back.take() else { return };
        let mut rows = std::mem::take(&mut self.overlays.rows);
        let mut rects = std::mem::take(&mut self.overlays.rects);
        let original = self.overlays.settings.original_look;
        back.set_clip(band);
        let theme = &self.store.theme;
        let ground = if original { Color::DEFAULT } else { theme.overlay_ground() };
        let (shaped, part) = (self.store.shaped && !original, Part::Popup(ground));
        // a drawn shadow takes the cells' one's place, which would show under it in steps
        let cast = !(shaped && theme.shapes.shadow_strength > 0);
        for ghost in &self.overlays.ghosts {
            for (at, &rect) in ghost.rects.iter().enumerate() {
                if shaped {
                    let area = reveal(rect, ghost.reveal);
                    let (shadow, key) = (ghost.lifted, ghost.key);
                    if let Some(carried) = ghost.carried {
                        let cells = (&back, &ghost.buf);
                        self.shapes.carried(cells, (at, rect, area), carried, theme, key);
                    } else {
                        let from = None;
                        let surface = Surface { area, shadow, from, part, theme, key };
                        self.shapes.surface(&back, surface);
                    }
                    self.shapes.layer(std::iter::once(&ghost.shapes[..]), area, ground, None);
                }
                let shade =
                    (cast && ghost.shadow).then_some(Shade { theme, original, strip: None });
                let on = Ground { color: ground, within: ghost.boxed };
                lay(&mut back, &ghost.buf, reveal(rect, ghost.reveal), band, shade, on, &mut rows);
            }
        }
        let mut drag = self.overlays.drag.take();
        let serial = drag.as_ref().map(|d| d.serial);
        let layers = &self.overlays.layers;
        let under = layers.iter().position(|l| serial.is_some() && l.over_drag == serial);
        for at in 0..=self.overlays.len() {
            if at == under.unwrap_or(self.overlays.len())
                && let Some(layer) = &mut drag
            {
                let mut gathered = std::mem::take(&mut self.shapes);
                let shapes = shaped.then_some(&mut gathered);
                self.lay_drag(layer, &mut back, band, &mut rects, &mut rows, shapes);
                self.shapes = gathered;
            }
            let Some(placed) = self.overlays.laid.get(at) else { break };
            let theme = &self.store.theme;
            if placed.fades {
                let most = self.renderer.threads;
                fade(&mut back, band, theme, &mut self.overlays.dim.0, most);
                rows.fill(true);
                if shaped {
                    self.shapes.fade(theme.fade_into(), theme.dim);
                }
            }
            if let Some(rect) = placed.rect {
                let hung = Some(&self.overlays.layers[at])
                    .filter(|layer| layer.what.kind == OverlayKind::Suggestions)
                    .and_then(|layer| layer.focus_before);
                let from = hung.map(|field| self.rect(field));
                let Layer { buf, strip, start, end, what, .. } = &mut self.overlays.layers[at];
                let lifted = what.shadow;
                if shaped {
                    let key = placed.serial as u16;
                    let (area, shadow) = (rect, lifted);
                    let theme = &self.store.theme;
                    // before the layer's cells are on the screen: what they cover is read
                    let surface = Surface { area, shadow, from, part, theme, key };
                    self.shapes.surface(&back, surface);
                    let own = self.order.get(*start..*end).unwrap_or_default();
                    let own = own.iter().map(|&i| &self.store.slots[i as usize].shapes[..]);
                    self.shapes.layer(own, area, ground, from);
                    if self.shapes.glides {
                        let order = self.order.get(*start..*end).unwrap_or_default();
                        let list = &mut self.shapes.over_windows;
                        windows::gather(&self.store.slots, order, area, list);
                    }
                }
                let shade = (cast && placed.shadow).then_some(Shade {
                    theme,
                    original,
                    strip: Some(strip),
                });
                let on = Ground { color: ground, within: placed.within };
                lay(&mut back, buf, rect, band, shade, on, &mut rows);
            }
        }
        back.reset_clip();
        self.overlays.drag = drag;
        self.overlays.back = Some(back);
        self.overlays.rows = rows;
        self.overlays.rects = rects;
    }

    fn lay_drag(
        &self,
        layer: &mut DragLayer,
        back: &mut CellBuffer,
        band: Rect,
        rects: &mut Vec<Rect>,
        rows: &mut [bool],
        mut shapes: Option<&mut Gathered>,
    ) {
        let Some(drag) = &self.store.drag else { return };
        rects.clear();
        layer.hidden = drag.waits() || self.was_asked_for(drag);
        if layer.hidden {
            return;
        }
        layer.pictures.clear();
        if layer.on_cells.takes_over() {
            self.lay_drag_picture(layer, drag, back, band, rows, shapes);
            return;
        }
        let kept = (&mut layer.line, &mut layer.pictures);
        self.paint_drag_ghost(drag, &mut layer.buf, rects, kept);
        let shadow = self.shadows_under(rects);
        let original = self.overlays.settings.original_look;
        let theme = &self.store.theme;
        let color = if original { Color::DEFAULT } else { theme.overlay_ground() };
        for (at, &rect) in rects.iter().enumerate() {
            let drawn = shapes.is_some() && theme.shapes.shadow_strength > 0;
            let shade = (shadow && !drawn).then_some(Shade { theme, original, strip: None });
            let on = Ground { color, within: rect };
            let area = reveal(rect, layer.reveal);
            if let Some(gathered) = &mut shapes {
                let key = layer.serial as u16;
                let (cells, carried) = ((&*back, &layer.buf), self.carried(drag));
                gathered.carried(cells, (at, rect, area), carried, theme, key);
            }
            lay(back, &layer.buf, area, band, shade, on, rows);
        }
    }

    /// Lays the app's picture around the pointer: over the cells where the terminal does that,
    /// else into them. There, what shows through it is what the screen has; cells it leaves clear
    /// keep all they say, and those with a text or a picture do where there is little of it.
    fn lay_drag_picture(
        &self,
        layer: &mut DragLayer,
        drag: &Drag,
        back: &mut CellBuffer,
        band: Rect,
        rows: &mut [bool],
        shapes: Option<&mut Gathered>,
    ) {
        let DragLayer { buf, pictures, on_cells, .. } = layer;
        let Some((id, area, shows)) = on_cells.at(drag.at()) else { return };
        let Some(brush) = self.gallery.lent(pictures) else { return };
        brush.painted.push(id);
        if let Some(gathered) = shapes {
            let over = gathered.over_cell.and_then(|cell| on_cells.over(drag, cell));
            if let Some((cells, over)) = over {
                gathered.lay_picture(cells, over, Rect::new(0, 0, back.width(), back.height()));
                return;
            }
            gathered.cover(area);
        }
        let shown = area.intersect(band);
        for y in shown.y..shown.bottom() {
            let mut x = shown.x;
            while x < shown.right() {
                let ground = |x| {
                    let gives_way = |cell: &Cell| match shows(x, y) {
                        Shows::Nothing => false,
                        Shows::Little => cell.is_blank(),
                        Shows::Enough => true,
                    };
                    back.get(x, y).filter(gives_way).map(|cell| cell.bg)
                };
                let Some(color) = ground(x) else {
                    x += 1;
                    continue;
                };
                let mut rest = x + 1..shown.right();
                let end = rest.find(|&x| ground(x) != Some(color)).unwrap_or(shown.right());
                let run = Rect::new(x, y, end - x, 1);
                brush.pictures.paint(buf, area, id, run, color);
                lay(back, buf, run, band, None, Ground { color, within: run }, rows);
                x = end;
            }
        }
    }
}

/// Where a default background means `color`; no colour, nowhere.
#[derive(Clone, Copy)]
struct Ground {
    color: Color,
    within: Rect,
}

struct Shade<'a> {
    theme: &'a Theme,
    original: bool,
    /// What is kept of the strip; `None` where the whole screen is composed, so that all its
    /// cells are at hand.
    strip: Option<&'a mut Strip>,
}

/// Lays `rect` of `src` over `dst`, on its ground and with a shadow below it, and notes the
/// rows written. `band` is `dst`'s clip, which a blit does not keep to by itself.
fn lay(
    dst: &mut CellBuffer,
    src: &CellBuffer,
    rect: Rect,
    band: Rect,
    shadow: Option<Shade<'_>>,
    on: Ground,
    rows: &mut [bool],
) {
    if rect.w <= 0 || rect.h <= 0 {
        return;
    }
    let mut touched = |from: i32, to: i32| {
        let (from, to) = (from.clamp(0, rows.len() as i32), to.clamp(0, rows.len() as i32));
        for y in from..to {
            rows[y as usize] = true;
        }
    };
    if let Some(shadow) = shadow {
        shade(dst, band, rect, shadow);
        touched(rect.y + 1, rect.bottom() + 1);
    }
    dst.blit_from(src, rect.intersect(band));
    ground(dst, rect.intersect(on.within), on.color);
    touched(rect.y, rect.bottom());
}

fn ground(dst: &mut CellBuffer, area: Rect, color: Color) {
    if color.is_default() {
        return;
    }
    for y in area.y.max(0)..area.bottom().min(dst.height()) {
        for x in area.x.max(0)..area.right().min(dst.width()) {
            if let Some(cell) = dst.get_mut(x, y)
                && cell.bg.is_default()
            {
                cell.bg = color;
            }
        }
    }
}

/// Makes the rows of `band` faint: text and coloured grounds fade, a default ground stays the
/// terminal's own, as nothing darkens what shows through it.
fn fade(dst: &mut CellBuffer, band: Rect, theme: &Theme, split: &mut Split, most: usize) {
    let into = theme.fade_into();
    let ink = theme.dim;
    // the few rows with underline colours of their own
    for y in band.y..band.bottom() {
        for more in dst.row_mut(y).1 {
            more.color = more.color.faded(into, 0.5);
        }
    }
    let width = usize::try_from(dst.width()).unwrap_or(0).max(1);
    let cells = dst.rows_mut(band.y, band.bottom());
    let (units, rows) = (cells.len(), cells.len() / width);
    // a cell fades whatever its neighbours hold, so any part may take any rows
    let left = Mutex::new(cells);
    split.run(units, most.min(rows), &|_, parts| {
        let mut left = left.lock().unwrap_or_else(PoisonError::into_inner);
        let taken = (rows.div_ceil(parts) * width).min(left.len());
        let (own, rest) = std::mem::take(&mut *left).split_at_mut(taken);
        *left = rest;
        drop(left);
        fade_cells(own, into, ink);
    });
}

fn fade_cells(cells: &mut [Cell], into: Color, ink: Color) {
    // cells come in runs of one look, so a colour is worked out once a run
    let memo = |last: &mut (Color, Color), color: Color| {
        if last.0 != color {
            *last = (color, color.faded(into, 0.5));
        }
        last.1
    };
    let mut fgs = (Color::DEFAULT, Color::DEFAULT);
    let mut bgs = (Color::DEFAULT, Color::DEFAULT);
    for cell in cells {
        cell.bg = memo(&mut bgs, cell.bg);
        // its colour names the picture; whoever shows that makes it faint
        if cell.place().is_some() {
            cell.set_style(CellStyle::FAINT);
            continue;
        }
        let blank = cell.is_blank() && cell.style() == CellStyle::NONE;
        if blank {
            continue;
        }
        if !cell.fg.is_default() {
            cell.fg = memo(&mut fgs, cell.fg);
        } else if !ink.is_default() {
            cell.fg = ink;
        } else {
            cell.set_style(cell.style().with(CellStyle::FAINT));
        }
        cell.set_style(cell.style().without(CellStyle::BOLD));
    }
}

/// Cells are tall: two columns read as one row's depth.
const SHADOW_W: i32 = 2;

/// Darkens what is below a rect's lower right edge: a strip down its right side and one row
/// along its bottom.
fn shade(dst: &mut CellBuffer, band: Rect, r: Rect, Shade { theme, original, strip }: Shade<'_>) {
    let (right, bottom) = (r.right(), r.bottom());
    if theme.shadow_style == ShadowStyle::Soft {
        let shade = theme.shadow.unwrap_or(Color::rgb(0, 0, 0));
        let flat = !original
            && match strip {
                Some(strip) => {
                    for y in (r.y + 1).max(band.y)..bottom.min(band.bottom()) {
                        if let Some(light) = strip.light.get_mut(y as usize) {
                            *light = light_text(dst, std::iter::once((right, y)));
                        }
                    }
                    strip.flat
                }
                None => light_text(dst, (r.y + 1..bottom).map(|y| (right, y))),
            };
        for y in r.y + 1..bottom {
            soft(dst, right, y, '▌', Soft { shade, flat, original });
        }
        let flat = !original && light_text(dst, (r.x + 1..=right).map(|x| (x, bottom)));
        let mut word = is_word(dst, r.x, bottom);
        let mut words_until = r.x;
        for x in r.x + 1..=right {
            let after = std::mem::replace(&mut word, is_word(dst, x, bottom));
            if after && !word && !original {
                words_until = next_word(dst, x, bottom).unwrap_or(x);
            }
            if x >= words_until {
                let edge = if x == right { '▘' } else { '▀' };
                soft(dst, x, bottom, edge, Soft { shade, flat, original });
            }
        }
        return;
    }
    for y in r.y + 1..=bottom {
        for k in 0..SHADOW_W {
            darken(dst, right + k, y, theme.shadow, original);
        }
    }
    for x in r.x + SHADOW_W..right {
        darken(dst, x, bottom, theme.shadow, original);
    }
}

fn darken(dst: &mut CellBuffer, x: i32, y: i32, tint: Option<Color>, original: bool) {
    let Some(cell) = dst.get_mut(x, y) else { return };
    // a picture's cells name it by their colour: darkening would name another
    if cell.place().is_some() {
        return;
    }
    if let Some(shadow) = tint {
        // a shadow the theme names shows on the terminal's own background too
        cell.bg = if cell.bg.is_default() { shadow } else { toward(cell.bg, shadow) };
        if !cell.fg.is_default() {
            cell.fg = toward(cell.fg, shadow);
        }
    } else {
        // on the terminal's own background no shadow shows, so darkening what stands there
        // would only spoil stray characters
        if cell.bg.is_default() && !original {
            return;
        }
        // the terminal's own background stays: it may be see-through, and black would punch
        // a block through it
        for color in [&mut cell.bg, &mut cell.fg] {
            if !color.is_default() {
                // a palette colour gone to black would take the text on it along
                *color =
                    if original { halved(*color) } else { color.faded(Color::rgb(0, 0, 0), 0.5) };
            }
        }
    }
    dst.mark_row(y);
}

/// Whether any of these cells holds text on a light ground. Such a cell can only be tinted
/// whole, which beside half blocks reads as patches, so its strip is tinted whole all along.
fn light_text(dst: &CellBuffer, mut strip: impl Iterator<Item = (i32, i32)>) -> bool {
    strip.any(|(x, y)| {
        dst.get(x, y).is_some_and(|c| {
            !c.is_blank() && c.place().is_none() && c.bg.is_rgb() && c.bg.luma() > 127
        })
    })
}

/// Whether a cell holds text on the terminal's own ground, where no shadow falls on it.
fn is_word(dst: &CellBuffer, x: i32, y: i32) -> bool {
    dst.get(x, y).is_some_and(|c| !c.is_blank() && c.bg.is_default())
}

/// Where the next word begins, if the blanks from `x` on are only the gap between two: shaded
/// alone among words that are not, such a gap looks like a dash.
fn next_word(dst: &CellBuffer, x: i32, y: i32) -> Option<i32> {
    const WIDEST: i32 = 3;
    (x + 1..=x + WIDEST).find(|&x| is_word(dst, x, y))
}

#[derive(Clone, Copy)]
struct Soft {
    shade: Color,
    /// No half blocks: see [`light_text`].
    flat: bool,
    original: bool,
}

/// A soft shadow's cell: a blank one takes the half block in the shadow's colour, one with
/// text keeps it, a little dimmer.
fn soft(dst: &mut CellBuffer, x: i32, y: i32, edge: char, Soft { shade, flat, original }: Soft) {
    let Some(cell) = dst.get_mut(x, y) else { return };
    if cell.place().is_some() {
        return;
    }
    let mixes = |c: Color| c.is_rgb() && shade.is_rgb();
    if cell.is_blank() && !(flat && mixes(cell.bg)) {
        let fg = if mixes(cell.bg) { Color::mix(cell.bg, shade, 0.6) } else { shade };
        cell.set_ch(edge);
        cell.fg = fg;
        cell.set_style(CellStyle::default());
    } else {
        if cell.bg.is_default() && !original {
            return;
        }
        if mixes(cell.fg) {
            cell.fg = Color::mix(cell.fg, shade, 0.35);
        }
        if mixes(cell.bg) {
            cell.bg = Color::mix(cell.bg, shade, 0.3);
        }
    }
    dst.mark_row(y);
}

/// Halfway to black; palette colours go to black.
fn halved(c: Color) -> Color {
    if c.is_rgb() { Color::rgb(c.r() / 2, c.g() / 2, c.b() / 2) } else { Color::rgb(0, 0, 0) }
}

/// Halfway to the theme's shadow; palette colours go all the way.
fn toward(c: Color, shadow: Color) -> Color {
    if c.is_rgb() && shadow.is_rgb() { Color::mix(c, shadow, 0.5) } else { shadow }
}

#[cfg(test)]
mod tests;
