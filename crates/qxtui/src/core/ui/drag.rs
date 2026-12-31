//! Drag and drop between widgets: one gesture at a time, asked of what lies under the
//! pointer at every step.

use super::drops::Offer;
use super::shapes::Carried;
use super::*;
use crate::core::canvas::{Canvas, ink_on};
use crate::render::text::ellipsize;
use crate::render::{TextStyle, width};
use crate::terminal::MouseEvent;
use crate::{Color, Point, Size};
use std::fmt::Write as _;

mod pictures;
pub(super) use pictures::{OnCells, Shows};

/// What a drop would do, as the target decides it, usually from the modifiers held.
/// [`DropEffect::None`]: not here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DropEffect {
    #[default]
    None,
    Copy,
    Move,
    Link,
}

/// What a source hands to [`Ui::begin_drag`].
pub struct DragData {
    pub payload: Box<dyn Any>,
    /// Short text for what is dragged ("3 items", "notes.txt").
    pub label: String,
    /// How many things are dragged.
    pub count: usize,
    /// The item itself, to travel with the pointer; without it a label does.
    pub lift: Option<Lift>,
    /// The app's own look for it, in place of both.
    pub look: DragLook,
}

impl Default for DragData {
    fn default() -> Self {
        let (label, look) = (String::new(), DragLook::default());
        Self { payload: Box::new(()), label, count: 1, lift: None, look }
    }
}

/// How an app draws what it drags: with a picture wherever one can be shown, by the window system
/// or by the terminal in its cells, and painted in cells where not. Either may be left out: then
/// it is the terminal's sheet of paper there, and the item or its label here.
#[derive(Default)]
pub struct DragLook {
    pub cells: Option<PaintDrag>,
    /// The first one is shown from the start; a terminal may take no more than eight.
    pub pictures: Vec<DragPicture>,
    /// It is still being made, and [`Ui::set_drag_look`] brings it: until then nothing shows at
    /// the pointer, and the window system isn't asked to take the drag over.
    pub coming: bool,
}

/// Paints what is dragged around the pointer, which is at [`Drag::at`]: the canvas is the whole
/// screen. Answers the areas it painted: around them the page stays to be seen.
pub type PaintDrag = Box<dyn Fn(&Drag, &mut Canvas<'_>) -> Vec<Rect>>;

/// What the window system shows at the pointer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DragPicture {
    /// The answer it is for: see [`Drag::answer`]. Those for [`DropEffect::Copy`] and
    /// [`DropEffect::Move`] carry a sign that says so: over another window of a QxTui app the
    /// window system shows them, and that app then says nothing of its own.
    pub answer: Option<DropEffect>,
    /// Whether it is for over targets that say [`Drag::makes_way`].
    pub makes_way: bool,
    /// In pixels of the screen.
    pub size: Size,
    /// The pixel of it that the pointer holds. A terminal that can't be told has the pointer at
    /// the upper left corner, so it should look right from there too.
    pub hold: Point,
    /// Row by row, four bytes a pixel, not multiplied with their alpha.
    pub rgba: Vec<u8>,
}

impl DragPicture {
    /// The pixels as window systems take them: premultiplied ARGB, 32 bits of the machine's
    /// order each.
    pub fn argb(&self) -> Vec<u8> {
        let pixels = self.rgba.as_chunks::<4>().0.iter();
        let argb = pixels.flat_map(|&[r, g, b, a]| {
            let [r, g, b] = [r, g, b].map(|c| (u16::from(c) * u16::from(a) + 127) / 255);
            u32::from_be_bytes([a, r as u8, g as u8, b as u8]).to_ne_bytes()
        });
        argb.collect()
    }
}

/// Which of `pictures` fits best: the one for that answer, also when there is none that makes
/// way, or else the first.
pub(super) fn fitting(
    pictures: &[DragPicture],
    answer: Option<DropEffect>,
    makes_way: bool,
) -> usize {
    let find = |way| pictures.iter().position(|p| p.answer == answer && p.makes_way == way);
    find(makes_way).or_else(|| find(false)).unwrap_or(0)
}

/// What is picked up off the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lift {
    /// The item's cells on screen.
    pub area: Rect,
    /// Where it was pressed: it stays held there.
    pub grab: Point,
}

struct Lifted {
    /// Each with its underline's colour, which a cell doesn't hold.
    cells: Vec<(Cell, Color)>,
    w: i32,
    h: i32,
    /// Where in them the pointer holds them.
    grab: Point,
}

/// A drag in progress.
pub struct Drag {
    source: WidgetId,
    data: DragData,
    /// The files of this app's own drag, which may leave the window.
    pub(super) out: Vec<std::path::PathBuf>,
    /// See [`Ui::drag_mark`].
    pub(super) mark: String,
    pub(super) at: Point,
    pixel: Option<Point>,
    shift: bool,
    ctrl: bool,
    alt: bool,
    pub(super) target: Option<WidgetId>,
    pub(super) effect: DropEffect,
    lifted: Option<Lifted>,
    /// Which drag of the [`Ui`] this is: one that was cancelled may still be in a handler's
    /// hands while the next runs.
    pub(super) serial: u32,
    /// Who had the keyboard when it began.
    focus_before: Option<WidgetId>,
    /// Words a target adds while it accepts ("into Downloads"); empty again before every
    /// [`Widget::drag_over`] round.
    pub hint: Option<String>,
    /// Set by a widget that would take such a drag, but not this one here, a folder in itself
    /// say; `false` again before every [`Widget::drag_over`] round. Where nobody takes it
    /// either, the drag says so at the pointer.
    pub refused: bool,
    /// Set by a target that has more to say than what is dragged, which is then drawn smaller;
    /// `false` again before every round.
    pub makes_way: bool,
}

impl Drag {
    pub fn source(&self) -> WidgetId {
        self.source
    }

    pub fn payload(&self) -> &dyn Any {
        &*self.data.payload
    }

    /// What another program drags, when it is one of those; also [`Drag::payload`].
    pub fn offer(&self) -> Option<&Offer> {
        self.data.payload.downcast_ref()
    }

    pub(super) fn offer_mut(&mut self) -> Option<&mut Offer> {
        self.data.payload.downcast_mut()
    }

    /// Has a drop from another program bring `kind`, one of [`Offer::kinds`], in place of
    /// the one it would. Said in [`Widget::drag_over`].
    pub fn want(&mut self, kind: &str) {
        if let Some(offer) = self.offer_mut() {
            offer.want(kind);
        }
    }

    pub fn label(&self) -> &str {
        &self.data.label
    }

    pub fn count(&self) -> usize {
        self.data.count.max(1)
    }

    /// The pointer's cell. It may lie off the screen: terminals go on reporting a held
    /// button beyond their window.
    pub fn at(&self) -> Point {
        self.at
    }

    /// The pointer in the window's pixels, for a target that tells the halves of a cell
    /// apart. `None` where the terminal reports cells only.
    pub fn pixel(&self) -> Option<Point> {
        self.pixel
    }

    /// The modifiers of the latest mouse event.
    pub fn shift(&self) -> bool {
        self.shift
    }

    pub fn ctrl(&self) -> bool {
        self.ctrl
    }

    pub fn alt(&self) -> bool {
        self.alt
    }

    /// The widget that accepts the pointer's place, if any.
    pub fn target(&self) -> Option<WidgetId> {
        self.target
    }

    /// What dropping here would do.
    pub fn effect(&self) -> DropEffect {
        self.effect
    }

    /// What is known of dropping here: what it would do, [`DropEffect::None`] where that was
    /// [`refused`](Drag::refused), and `None` where nobody had an answer.
    pub fn answer(&self) -> Option<DropEffect> {
        (self.refused || self.effect != DropEffect::None).then_some(self.effect)
    }

    /// The app's own [`DragLook::pictures`].
    pub fn pictures(&self) -> &[DragPicture] {
        &self.data.look.pictures
    }

    /// Whether its look is still to come.
    pub(super) fn waits(&self) -> bool {
        self.data.look.coming
    }

    /// Moves to a cell named without a pixel: the one left from the last report would be of
    /// another place.
    pub(super) fn at_cell(&mut self, at: Point) {
        (self.at, self.pixel) = (at, None);
    }

    fn follow(&mut self, event: &MouseEvent) {
        self.at = Point::new(event.x, event.y);
        self.pixel = (event.px >= 0 && event.py >= 0).then(|| Point::new(event.px, event.py));
        (self.shift, self.ctrl, self.alt) = (event.shift, event.ctrl, event.alt);
    }

    pub(super) fn forget(&mut self, leaving: WidgetId) {
        if self.target == Some(leaving) {
            (self.target, self.effect) = (None, DropEffect::None);
        }
    }
}

/// The scrolling under a drag held at an edge.
#[derive(Clone, Copy)]
pub(super) struct AutoScroll {
    every: Duration,
    /// For the next drag: the beats of this one are counted in `every`.
    next: Duration,
    /// When the drag began, and the last beat dealt with.
    from: Duration,
    heard: i64,
    /// The widget under the pointer.
    hit: Option<WidgetId>,
}

impl AutoScroll {
    /// A widget that left the screen is not scrolled.
    pub(super) fn forget(&mut self, leaving: WidgetId) {
        self.hit.take_if(|held| *held == leaving);
    }
}

impl Default for AutoScroll {
    fn default() -> Self {
        let every = Duration::from_millis(70);
        Self { every, next: every, from: Duration::ZERO, heard: 0, hit: None }
    }
}

impl<A: App> Ui<A> {
    /// Starts dragging `data` from `source`, at the pointer's cell; the press is a drag from
    /// here on and no click. What lies under the pointer is asked once the handler that
    /// called this has returned. `false`: a drag is running already.
    pub fn begin_drag(&mut self, source: impl Into<WidgetId>, data: DragData, at: Point) -> bool {
        let source = source.into();
        if self.dragging || self.store.find(source).is_none() {
            return false;
        }
        self.start_drag(source, data, at);
        self.tasks.push_back(Task::DragStarted);
        true
    }

    /// [`Ui::begin_drag`] without its questions: `source` may be nobody.
    pub(super) fn start_drag(&mut self, source: WidgetId, data: DragData, at: Point) {
        self.cancel_tooltip();
        self.release_pressed();
        self.forget_right_press();
        self.dragging = true;
        self.drag_serial = self.drag_serial.wrapping_add(1);
        let now = self.timers.clock.now();
        let next = self.drag_scroll.next;
        self.drag_scroll = AutoScroll { every: next, next, from: now, heard: 0, hit: None };
        let lifted = data.lift.and_then(|lift| self.lift_cells(lift));
        if !data.look.pictures.is_empty() {
            // the terminal may not have been asked what it shows
            self.pictures();
        }
        let out = data.payload.downcast_ref::<super::FileDrag>();
        let out = out.map_or_else(Vec::new, |files| files.0.clone());
        self.overlays.changed = true;
        self.store.drag = Some(Drag {
            source,
            data,
            out,
            mark: String::new(),
            at,
            pixel: None,
            shift: false,
            ctrl: false,
            alt: false,
            target: None,
            effect: DropEffect::None,
            lifted,
            serial: self.drag_serial,
            hint: None,
            refused: false,
            makes_way: false,
            focus_before: self.focused(),
        });
        self.open_drag_layer();
        self.invalidate(source);
        // the pointer is the drag's now: what it was over is no longer under it
        self.reset_hover();
    }

    /// Gives the running drag its look, in place of the one it has: a picture at the pointer
    /// stays until the terminal has the new one. `false` where there is no drag to give it to:
    /// it has ended, the window system has it, or this is called by one of the handlers that are
    /// handed it.
    pub fn set_drag_look(&mut self, look: DragLook) -> bool {
        let gone = self.store.drag.as_ref().is_none_or(|drag| self.was_asked_for(drag));
        if gone || self.outside_drag() {
            return false;
        }
        let Some(drag) = &mut self.store.drag else { return false };
        let has_pictures = !look.pictures.is_empty();
        drag.data.look = look;
        if has_pictures {
            // the terminal may not have been asked what it shows
            self.pictures();
        }
        if let Some(pictures) = self.drag_pictures() {
            pictures.renew();
        }
        self.overlays.changed = true;
        self.ask_for_drag();
        true
    }

    /// The drag in progress. `None` inside the handlers that are handed it.
    pub fn drag(&self) -> Option<&Drag> {
        self.store.drag.as_ref()
    }

    /// Ends the drag without a drop, once the handler that called this has returned.
    pub fn cancel_drag(&mut self) {
        if !self.dragging {
            return;
        }
        self.call_off_at_home();
        // another may begin at once; this one is told it ended when the app is at hand
        self.dragging = false;
        self.overlays.changed = true;
        if let Some(drag) = self.store.drag.take() {
            self.close_drag_layer(&drag);
            self.tasks.push_back(Task::DragCancel(Box::new(drag)));
        }
    }

    pub(super) fn end_cancelled(&mut self, app: &mut A) {
        if let Some(drag) = self.store.drag.take() {
            self.end_drag(app, drag, DropEffect::None);
        }
    }

    fn current(&self, drag: &Drag) -> bool {
        self.dragging && drag.serial == self.drag_serial
    }

    /// Takes the drag back from the handler that had it; one cancelled meanwhile ends here.
    fn give_back(&mut self, app: &mut A, drag: Drag) {
        if self.current(&drag) {
            self.store.drag = Some(drag);
        } else {
            self.end_drag(app, drag, DropEffect::None);
        }
    }

    /// Asks the widget under the pointer, then those around it, what a drop would do; the
    /// first that accepts is the target.
    pub(super) fn resolve_drag(&mut self, app: &mut A) {
        let Some(mut drag) = self.store.drag.take() else { return };
        let mut at = self.target_at(app, drag.at.x, drag.at.y);
        self.drag_scroll.hit = at;
        if self.overlays.settings.drag_raises
            && let Some(id) = at
        {
            self.raise(id, true);
        }
        let (mut target, mut effect, mut hint) = (None, DropEffect::None, None);
        (drag.refused, drag.makes_way) = (false, false);
        let mut refused = false;
        while let Some(id) = at {
            (drag.hint, drag.makes_way) = (None, false);
            let local = self.local(id, drag.at);
            let answer = self.call(id, |w, ui| w.drag_over(app, ui, id, &mut drag, local));
            // another program may not let its drag be moved, only copied
            let answer = answer.map(|answer| match drag.offer() {
                Some(offer) if offer.allows(answer) => answer,
                Some(offer) if answer == DropEffect::Move && offer.allows(DropEffect::Copy) => {
                    DropEffect::Copy
                }
                Some(_) => DropEffect::None,
                None => answer,
            });
            if let Some(answer) = answer
                && answer != DropEffect::None
            {
                (target, effect, hint) = (Some(id), answer, drag.hint.take());
                break;
            }
            refused |= drag.refused;
            at = self.parent(id);
        }
        drag.refused = refused && target.is_none();
        drag.makes_way &= target.is_some();
        if let Some(old) = drag.target
            && target != Some(old)
        {
            self.call(old, |w, ui| w.drag_leave(app, ui, old, &drag));
        }
        (drag.target, drag.effect, drag.hint) = (target, effect, hint);
        self.give_back(app, drag);
    }

    /// How often a drag held at an edge scrolls; zero: it doesn't. A running drag keeps the
    /// beat it began with.
    pub fn set_drag_scroll_interval(&mut self, every: Duration) {
        self.drag_scroll.next = every;
    }

    /// Beats of the scrolling passed since the drag began.
    fn scroll_beats(&self) -> i64 {
        let AutoScroll { every, from, .. } = self.drag_scroll;
        let since = self.timers.clock.now().saturating_sub(from);
        since.as_nanos().checked_div(every.as_nanos()).unwrap_or(0) as i64
    }

    /// The nearest widget from `from` outwards with the drag on its top or bottom row, and
    /// which of the two.
    fn scroll_edge(&self, from: Option<WidgetId>) -> Option<(WidgetId, i32)> {
        let at = self.store.drag.as_ref()?.at;
        let mut next = from;
        // what was collapsed since the last frame still has its rect; layout does not collapse
        // what has nothing around it
        let mut above = from;
        while let Some(id) = above {
            above = self.parent(id);
            if above.is_some() && self.style(id).is_some_and(|style| style.collapsed) {
                next = above;
            }
        }
        while let Some(id) = next {
            let rect = self.rect(id);
            if at.x >= rect.x && at.x < rect.right() {
                if at.y == rect.y {
                    return Some((id, -1));
                }
                if at.y == rect.bottom() - 1 {
                    return Some((id, 1));
                }
            }
            next = self.parent(id);
        }
        None
    }

    /// When the drag next asks for a scroll: only while it is held at an edge.
    pub(super) fn drag_scroll_deadline(&self) -> Option<Duration> {
        let AutoScroll { every, from, heard, hit, .. } = self.drag_scroll;
        if !self.dragging || every.is_zero() {
            return None;
        }
        self.scroll_edge(hit)?;
        let beats = u32::try_from(heard + 1).ok()?;
        Some(from.saturating_add(every.saturating_mul(beats)))
    }

    /// For the loop as it wakes: it sleeps through the beats while the pointer is off every
    /// edge, and those are over with, whatever woke it.
    pub(super) fn pass_drag_beats(&mut self) {
        if self.dragging && self.scroll_edge(self.drag_scroll.hit).is_none() {
            self.drag_scroll.heard = self.scroll_beats();
        }
    }

    /// Scrolls under a held drag once a beat has passed. The beats are counted from the start
    /// of the drag, wherever the pointer has been since.
    pub(super) fn drag_scroll_due(&mut self, app: &mut A) {
        if !self.dragging {
            return;
        }
        let beats = self.scroll_beats();
        if beats <= self.drag_scroll.heard {
            return;
        }
        self.drag_scroll.heard = beats;
        let mut from = self.drag_scroll.hit;
        while let Some((id, dir)) = self.scroll_edge(from) {
            if self.call(id, |w, ui| w.drag_auto_scroll(app, ui, id, dir)) == Some(true) {
                self.invalidate(id);
                // other rows are under the pointer now
                self.resolve_drag(app);
                break;
            }
            from = self.parent(id);
        }
        self.settle(app);
    }

    pub(super) fn drag_motion(&mut self, app: &mut A, event: &MouseEvent) {
        let Some(drag) = &mut self.store.drag else { return };
        drag.follow(event);
        self.overlays.changed = true;
        self.resolve_drag(app);
        self.tell_source_moved(app);
    }

    pub(super) fn tell_source_moved(&mut self, app: &mut A) {
        if let Some(drag) = self.store.drag.take() {
            let source = drag.source;
            self.call(source, |w, ui| w.drag_moved(app, ui, source, &drag));
            self.give_back(app, drag);
        }
    }

    pub(super) fn drag_release(&mut self, app: &mut A, event: &MouseEvent) {
        let Some(drag) = &mut self.store.drag else { return };
        drag.follow(event);
        let serial = drag.serial;
        // the modifiers at the release decide: Ctrl pressed just before letting go copies
        self.resolve_drag(app);
        let Some(mut drag) = self.store.drag.take_if(|drag| drag.serial == serial) else { return };
        let effect = drag.effect;
        let Some(target) = drag.target.take() else {
            return self.end_drag(app, drag, DropEffect::None);
        };
        let local = self.local(target, drag.at);
        // the highlight goes before the drop changes what is shown
        self.call(target, |w, ui| w.drag_leave(app, ui, target, &drag));
        self.call(target, |w, ui| w.dropped(app, ui, target, &drag, local, effect));
        self.end_drag(app, drag, effect);
    }

    pub(super) fn end_drag(&mut self, app: &mut A, mut drag: Drag, result: DropEffect) {
        let source = drag.source;
        self.invalidate(source);
        if let Some(target) = drag.target.take() {
            self.call(target, |w, ui| w.drag_leave(app, ui, target, &drag));
        }
        if drag.serial == self.drag_serial {
            self.dragging = false;
        }
        self.overlays.changed = true;
        self.close_drag_layer(&drag);
        self.reset_hover();
        // the focus is heard of before the drag's end, and what already waits comes after both
        let waiting = std::mem::take(&mut self.tasks);
        self.give_focus_back(drag.focus_before);
        self.settle(app);
        self.tasks.extend(waiting);
        self.call(source, |w, ui| w.drag_ended(app, ui, source, &drag, result));
    }

    /// Copies the item off the last frame, no wider than what is written in it.
    fn lift_cells(&self, lift: Lift) -> Option<Lifted> {
        let screen = self.screen();
        let area = lift.area.intersect(Rect::new(0, 0, screen.width(), screen.height()));
        if area.w <= 0 || area.h <= 0 {
            return None;
        }
        let cell = |x: i32, y: i32| screen.get(x, y).unwrap_or(Cell::EMPTY);
        let written = |x: i32| (area.y..area.bottom()).any(|y| !cell(x, y).is_blank());
        let last = (area.x..area.right()).rev().find(|&x| written(x)).unwrap_or(area.x);
        // one cell of breathing room
        let w = area.w.min(last - area.x + 2);
        let cells = (area.y..area.bottom())
            .flat_map(|y| (area.x..area.x + w).map(move |x| (cell(x, y), screen.underline(x, y))))
            .collect();
        let grab = Point::new(
            lift.grab.x.wrapping_sub(area.x).clamp(0, w - 1),
            lift.grab.y.wrapping_sub(area.y).clamp(0, area.h - 1),
        );
        Some(Lifted { cells, w, h: area.h, grab })
    }

    /// How [`Ui::paint_drag_ghost`]'s pieces are drawn by a graphical look.
    pub(super) fn carried(&self, drag: &Drag) -> Carried {
        let item = drag.lifted.as_ref().and_then(|item| item.cells.first());
        let raised = self.store.theme.panel_bg;
        let own = |cell: Cell| if cell.bg.is_default() { raised } else { cell.bg };
        let (item, texts) = (item.map(|&(cell, _)| own(cell)), self.store.texts);
        Carried { item, texts, own: drag.data.look.cells.is_some() }
    }

    /// What travels with the pointer: the item or its label, how many more come with it,
    /// and what dropping would do. `rects` gets the cells it covers.
    pub(super) fn paint_drag_ghost(
        &self,
        drag: &Drag,
        back: &mut CellBuffer,
        rects: &mut Vec<Rect>,
        (line, painted): (&mut String, &mut Vec<u32>),
    ) {
        let theme = &self.store.theme;
        let screen = Rect::new(0, 0, back.width(), back.height());
        if let Some(paint) = &drag.data.look.cells {
            // what it leaves out of its areas must not be the last frame's
            back.fill_rect(screen, Cell::EMPTY);
            let lent = self.gallery.lent(painted);
            let mut canvas = Canvas::new(back, screen, screen, theme).with_pictures(lent);
            rects.extend(paint(drag, &mut canvas));
            return;
        }
        let (accent, raised) = (theme.accent, theme.panel_bg);
        let ink = ink_on(accent, self.store.shaped);
        let more = drag.count() - 1;
        // a space, the plus, the digits and a space
        let badge_w = more.checked_ilog10().map_or(0, |log| log as i32 + 4);
        let at = drag.at;
        // the program that drags draws what it carries, and the desktop what a drop does
        let outside = drag.offer().is_some();
        let (body, badge_at) = match &drag.lifted {
            None if outside => (Rect::new(at.x, at.y, 0, 1), None),
            Some(item) => {
                let (x, y) = (at.x.saturating_sub(item.grab.x), at.y.saturating_sub(item.grab.y));
                let body = Rect::new(x, y, item.w, item.h);
                for (i, &(cell, line)) in item.cells.iter().enumerate() {
                    let (dx, dy) = (i as i32 % item.w, i as i32 / item.w);
                    let (x, y) = (x.saturating_add(dx), y.saturating_add(dy));
                    if let Some(to) = back.get_mut(x, y) {
                        *to = cell;
                        if to.bg.is_default() {
                            to.bg = raised;
                        }
                        if !line.is_default() {
                            back.set_underline(Rect::new(x, y, 1, 1), line);
                        }
                    }
                }
                for dy in 0..item.h {
                    let y = y.saturating_add(dy);
                    if let Some(to) = back.get_mut(x.saturating_sub(1), y) {
                        *to = Cell::new('▐', accent, Color::DEFAULT);
                    }
                }
                // with the accent edge one cell left of the item
                rects.push(Rect::new(x.saturating_sub(1), y, item.w.saturating_add(1), item.h));
                (body, Some(Point::new(body.right(), body.y)))
            }
            None => {
                line.clear();
                _ = write!(line, " ⧉ {}", drag.label());
                let w = (width::of_text(line) + badge_w).min(screen.w.max(1));
                let mut x = at.x.saturating_add(2);
                if x.saturating_add(w) > screen.w {
                    x = at.x.saturating_sub(w).saturating_sub(1).max(0);
                }
                let body = Rect::new(x, at.y.saturating_add(1), w, 1);
                back.fill_rect(body, Cell::new(' ', theme.text, raised));
                let look = TextStyle { fg: theme.text, bg: raised, bold: false };
                back.write_text_clipped(screen, x, body.y, &ellipsize(line, w), look);
                rects.push(body);
                (body, None)
            }
        };
        if let Some(to) = badge_at
            && badge_w > 0
        {
            line.clear();
            _ = write!(line, " +{more} ");
            let look = TextStyle { fg: ink, bg: accent, bold: true };
            back.write_text_clipped(screen, to.x, to.y, line, look);
            rects.push(Rect::new(to.x, to.y, badge_w, 1));
        }
        let hint = drag.hint.as_deref().filter(|h| !h.is_empty());
        // one app's other window says it itself: not every terminal has the dragger's picture
        let kin = drag.offer().is_some_and(|offer| offer.mark().is_some());
        // a picture that says it is over this window: once is enough
        let signed = drag.offer().is_some_and(Offer::has_signs);
        let chip = match drag.effect {
            _ if outside && !kin && hint.is_none() => None,
            DropEffect::Copy => Some("+ copy"),
            DropEffect::Move => Some("→ move"),
            DropEffect::Link => Some("↗ link"),
            DropEffect::None => None,
        };
        // the target's own words are in no picture
        let said = match (chip, hint) {
            (Some(_), Some(hint)) if signed => Some((hint, None)),
            (Some(_), None) if signed => None,
            (Some(chip), hint) => Some((chip, hint)),
            (None, _) => None,
        };
        if let Some((first, rest)) = said {
            line.clear();
            _ = match rest {
                Some(rest) => write!(line, " {first} {rest} "),
                None => write!(line, " {first} "),
            };
            // under the item, or above it at the bottom edge
            let y = if body.bottom() < screen.h { body.bottom() } else { body.y - 1 };
            let room = (screen.w - width::of_text(line)).max(0);
            let x = at.x.saturating_add(1).clamp(0, room);
            let look = TextStyle { fg: ink, bg: accent, bold: false };
            back.write_text_clipped(screen, x, y, line, look);
            rects.push(Rect::new(x, y, width::of_text(line), 1));
        }
    }

    pub(super) fn local(&self, id: WidgetId, at: Point) -> Point {
        let rect = self.rect(id);
        Point::new(at.x.wrapping_sub(rect.x), at.y.wrapping_sub(rect.y))
    }
}

#[cfg(test)]
mod tests;
