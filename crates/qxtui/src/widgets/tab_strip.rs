//! A row of tabs, as a desktop app has them.

use std::any::Any;
use std::time::Duration;

use crate::anim::AnimId;
use crate::core::canvas::{Canvas, Part, PartState, Sign, ink_on};
use crate::core::theme::ThemeRole;
use crate::core::{
    App, Cx, Drag, DragData, DropEffect, Flags, Lift, Styled, View, Widget, WidgetId,
};
use crate::render::{Style, TextStyle, width};
use crate::terminal::PointerShape;
use crate::terminal::{Key, KeyEvent, MouseEvent, MouseKind};
use crate::{Point, Rect, Size};

/// What a strip says: what the user did, for the app to answer with [`TabStrip::set_titles`]
/// and [`TabStrip::set_selected`] where the tabs change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabsEvent {
    /// The user picked another tab.
    Selected(usize),
    /// A close mark, Delete or the middle button asked for this tab to go.
    Closed(usize),
    /// The "+" was clicked.
    Added,
    /// A tab was dragged along the strip: it should be at `to` now.
    Moved { from: usize, to: usize },
}

/// A tab being dragged: its strip and its index there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabDrag {
    pub strip: WidgetId,
    pub index: usize,
}

/// How long a drag rests on a tab before it is shown.
const REST: Duration = Duration::from_millis(600);

type Over = Box<dyn Fn(&dyn Any, &Drag, usize) -> DropEffect>;
type Take = Box<dyn Fn(&mut dyn Any, &Drag, usize, DropEffect)>;

/// What is at a column.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Spot {
    Tab { index: usize, close: bool },
    Add,
    Back,
    Forth,
    Empty,
}

/// The columns the tabs have, from the strip's left edge.
#[derive(Clone, Copy)]
struct Area {
    x: i32,
    w: i32,
    overflow: bool,
}

/// One row of tabs. The selected one stands out; when they do not all fit, the strip scrolls
/// (the wheel, or the arrows at its ends) and keeps the selected tab in sight. Focused,
/// Left, Right, Home and End walk the tabs and Delete closes one.
///
/// It only tracks which tab is selected: the app shows that tab's content on
/// [`TabsEvent::Selected`].
pub struct TabStrip {
    titles: Vec<String>,
    selected: usize,
    /// The first tab shown when they overflow.
    first: usize,
    /// The strip's width as last laid out.
    width: i32,
    /// Tabs carry a close mark.
    pub closable: bool,
    /// A "+" follows the last tab.
    pub addable: bool,
    /// Tabs can be dragged to another place along the strip.
    pub movable: bool,
    /// Tabs can be dragged out of the strip, carrying a [`TabDrag`]; so can `movable` ones.
    pub drag_out: bool,
    /// Takes the keyboard.
    pub focusable: bool,
    /// A hint for each tab, by its index; an empty one, or none, shows nothing.
    pub tooltips: Vec<String>,
    accepts: Option<Over>,
    take: Option<Take>,
    /// A tab a drag rests on this long is shown, so that a drop can reach into its page.
    /// Zero leaves the tabs be. Only for a strip that takes drops onto its tabs.
    pub drag_select_delay: Duration,
    /// What may be let go on a tab, and who takes it.
    onto: Option<(Over, Take)>,
    /// The tab a drag would be let go on.
    drop_on: Option<usize>,
    /// The tab a drag rests on, and when it is shown.
    resting: Option<(usize, AnimId)>,
    /// The tab under the pointer, and whether the pointer is on its close mark.
    hover: Option<(usize, bool)>,
    /// The arrow or the "+" under the pointer, which only the graphical look shows.
    hover_sign: Option<Spot>,
    /// The tab pressed and where, until the pointer moves (a drag) or lets go.
    armed: Option<(usize, i32)>,
    /// Where a dragged tab would land.
    drop_slot: Option<usize>,
}

impl TabStrip {
    pub fn new<S: Into<String>>(titles: impl IntoIterator<Item = S>) -> Self {
        Self {
            titles: titles.into_iter().map(Into::into).collect(),
            selected: 0,
            first: 0,
            width: 0,
            closable: false,
            addable: false,
            movable: false,
            drag_out: false,
            focusable: false,
            tooltips: Vec::new(),
            accepts: None,
            take: None,
            drag_select_delay: REST,
            onto: None,
            drop_on: None,
            resting: None,
            hover: None,
            hover_sign: None,
            armed: None,
            drop_slot: None,
        }
    }

    /// What else may be dropped on the strip (a file, a tab of another strip): the effect a
    /// drop at a slot would have, slot 0 being before the first tab.
    pub fn accepts<A: 'static>(
        mut self,
        over: impl Fn(&A, &Drag, usize) -> DropEffect + 'static,
    ) -> Self {
        self.accepts = Some(Box::new(move |app: &dyn Any, drag: &Drag, slot| {
            app.downcast_ref::<A>().map_or(DropEffect::None, |app| over(app, drag, slot))
        }));
        self
    }

    /// Takes a drop [`TabStrip::accepts`] said yes to.
    pub fn on_drop<A: 'static>(
        mut self,
        take: impl Fn(&mut A, &Drag, usize, DropEffect) + 'static,
    ) -> Self {
        self.take = Some(Box::new(move |app: &mut dyn Any, drag: &Drag, slot, effect| {
            if let Some(app) = app.downcast_mut::<A>() {
                take(app, drag, slot, effect);
            }
        }));
        self
    }

    /// What may be let go on a tab itself, not between two: the effect a drop on tab `index`
    /// would have, and who takes it. A drag resting on a tab shows that tab, whatever the
    /// effect. Between the tabs, and for tabs of this strip, everything stays as
    /// [`TabStrip::accepts`] has it.
    pub fn takes_on_tabs<A: 'static>(
        mut self,
        over: impl Fn(&A, &Drag, usize) -> DropEffect + 'static,
        take: impl Fn(&mut A, &Drag, usize, DropEffect) + 'static,
    ) -> Self {
        let over: Over = Box::new(move |app: &dyn Any, drag: &Drag, index| {
            app.downcast_ref::<A>().map_or(DropEffect::None, |app| over(app, drag, index))
        });
        let take: Take = Box::new(move |app: &mut dyn Any, drag: &Drag, index, effect| {
            if let Some(app) = app.downcast_mut::<A>() {
                take(app, drag, index, effect);
            }
        });
        self.onto = Some((over, take));
        self
    }

    fn rest_on<A: App>(&mut self, cx: &mut Cx<'_, A, TabsEvent>, index: Option<usize>) {
        if index == self.resting.map(|resting| resting.0) {
            return;
        }
        if let Some((_, timer)) = self.resting.take() {
            cx.ui.cancel(timer);
        }
        let delay = self.drag_select_delay;
        self.resting = index
            .filter(|&index| index != self.selected && !delay.is_zero())
            .map(|index| (index, cx.ui.after(0, delay)));
    }

    pub fn titles(&self) -> &[String] {
        &self.titles
    }

    pub fn set_titles<S: Into<String>>(&mut self, titles: impl IntoIterator<Item = S>) {
        self.titles.clear();
        self.titles.extend(titles.into_iter().map(Into::into));
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn set_selected(&mut self, index: usize) {
        if self.selected != index {
            self.selected = index;
            self.keep_in_sight();
        }
    }

    /// The tab at a column counted from the strip's left edge, for a menu of that tab.
    pub fn tab_at(&self, x: i32) -> Option<usize> {
        match self.at(x) {
            Spot::Tab { index, .. } => Some(index),
            _ => None,
        }
    }

    /// Columns a tab takes: a blank either side of the title, and the close mark's two.
    fn tab_width(&self, title: &str) -> i32 {
        width::of_text(title).saturating_add(if self.closable { 4 } else { 2 })
    }

    fn all_width(&self) -> i32 {
        self.titles.iter().fold(0, |sum, title| sum.saturating_add(self.tab_width(title)))
    }

    fn area(&self) -> Area {
        let room = self.width.saturating_sub(if self.addable { 3 } else { 0 });
        if self.all_width() > room {
            Area { x: 2, w: room.saturating_sub(4).max(0), overflow: true }
        } else {
            Area { x: 0, w: room, overflow: false }
        }
    }

    /// The tabs shown, each with its index, left column and width: only those that fit whole.
    fn shown(&self) -> impl Iterator<Item = (usize, i32, i32)> + '_ {
        let area = self.area();
        let first = if area.overflow { self.first } else { 0 };
        let end = area.x.saturating_add(area.w);
        self.titles.iter().enumerate().skip(first).scan(area.x, move |x, (index, title)| {
            let (left, w) = (*x, self.tab_width(title));
            *x = left.saturating_add(w);
            (*x <= end).then_some((index, left, w))
        })
    }

    fn keep_in_sight(&mut self) {
        let selected = self.selected;
        if selected >= self.titles.len() || self.width <= 0 {
            return;
        }
        let area = self.area();
        if !area.overflow {
            self.first = 0;
            return;
        }
        self.first = self.first.min(selected);
        // on until the selected tab's end fits
        let mut end = self.titles[self.first..=selected]
            .iter()
            .fold(0i32, |sum, title| sum.saturating_add(self.tab_width(title)));
        while self.first < selected && end > area.w {
            end = end.saturating_sub(self.tab_width(&self.titles[self.first]));
            self.first += 1;
        }
    }

    fn at(&self, x: i32) -> Spot {
        let area = self.area();
        let end = area.x.saturating_add(area.w);
        if area.overflow && x < 2 {
            return Spot::Back;
        }
        if area.overflow && x >= end && x < end.saturating_add(2) {
            return Spot::Forth;
        }
        for (index, left, w) in self.shown() {
            if x >= left && x < left + w {
                return Spot::Tab { index, close: self.closable && x >= left + w - 2 };
            }
        }
        if self.addable && x >= self.width.saturating_sub(3) { Spot::Add } else { Spot::Empty }
    }

    /// The furthest the strip scrolls: the first tab from which all the rest fit.
    fn last_first(&self) -> usize {
        let area = self.area();
        if !area.overflow {
            return 0;
        }
        let (mut first, mut used) = (self.titles.len(), 0i32);
        while first > 0 {
            used = used.saturating_add(self.tab_width(&self.titles[first - 1]));
            if used > area.w {
                break;
            }
            first -= 1;
        }
        first.min(self.titles.len().saturating_sub(1))
    }

    fn scroll(&mut self, back: bool) {
        let next = if back { self.first.saturating_sub(1) } else { self.first + 1 };
        self.first = next.min(self.last_first());
    }

    /// The slot a drop at a column lands in: before the tab whose middle is right of it, or
    /// after the last one shown.
    fn slot_at(&self, x: i32) -> usize {
        let mut slot = if self.area().overflow { self.first } else { 0 };
        for (index, left, w) in self.shown() {
            if x < left + w / 2 {
                return index;
            }
            slot = index + 1;
        }
        slot
    }

    /// The column of a slot's left edge, when it is in sight.
    fn slot_x(&self, slot: usize) -> Option<i32> {
        let area = self.area();
        let first = if area.overflow { self.first } else { 0 };
        let end = area.x.saturating_add(area.w);
        let mut x = area.x;
        for (index, title) in self.titles.iter().enumerate().skip(first) {
            if index == slot {
                return Some(x);
            }
            x = x.saturating_add(self.tab_width(title));
            if x > end {
                return None;
            }
        }
        (slot == self.titles.len()).then_some(x)
    }

    fn select<A: App>(&mut self, cx: &mut Cx<'_, A, TabsEvent>, index: usize) {
        if index != self.selected {
            self.set_selected(index);
            cx.ui.emit(TabsEvent::Selected(index));
            cx.ui.repaint();
        }
    }

    /// One tab to the left or right of the selected one. Right of no tabs there is none.
    fn step<A: App>(&mut self, cx: &mut Cx<'_, A, TabsEvent>, back: bool) {
        if back {
            self.select(cx, self.selected.saturating_sub(1));
        } else if let Some(last) = self.titles.len().checked_sub(1) {
            self.select(cx, self.selected.saturating_add(1).min(last));
        }
    }
}

impl Styled for TabStrip {}

impl<A: App> Widget<A> for TabStrip {
    type Event = TabsEvent;

    fn flags(&self) -> Flags {
        Flags {
            focusable: self.focusable,
            clickable: true,
            // a fast pull out of the strip still starts the drag
            captures_mouse: true,
            as_painted: true,
            ..Flags::default()
        }
    }

    fn measure(&mut self, _cx: &View<'_, A>, room: Size) -> Size {
        let all = self.all_width().saturating_add(if self.addable { 3 } else { 0 });
        Size::new(all.min(room.w), 1)
    }

    fn resized(&mut self, _cx: &mut Cx<'_, A, TabsEvent>, _from: Rect, to: Rect) {
        self.width = to.w;
    }

    fn prepare(&mut self, cx: &mut Cx<'_, A, TabsEvent>) {
        self.width = cx.ui.rect().w;
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let theme = canvas.theme();
        let strip = theme.get(ThemeRole::Bar);
        canvas.part(Part::Bar(strip), canvas.bounds(), PartState::default());
        canvas.fill(strip);
        let (columns, rows) = (canvas.width(), canvas.height());
        if columns <= 0 || rows <= 0 {
            return;
        }
        if !cx.hovered() {
            (self.hover, self.hover_sign) = (None, None);
        }
        // a sign in the middle of its cells, on a round spot while the pointer is there
        let sign = |canvas: &mut Canvas<'_>, sign, at, ink, ground, hover| {
            let state = PartState { hover, ..PartState::default() };
            canvas.part(Part::Disc { ink, ground }, at, state);
            canvas.part(Part::Mark { sign, ink, ground }, at, state);
        };
        let style = |fg, bg, bold| TextStyle { fg, bg, bold };
        let dim = theme.get(ThemeRole::Dim);
        let title_fg = theme.get(ThemeRole::Title);
        // on a strip in the faint colour the close signs of idle tabs stay unseen; one close to
        // it would show them as smudges
        let faint = theme.get(ThemeRole::Faint);
        let quiet = canvas.raised_ink(if strip == faint { faint } else { theme.faint_ink() });
        let area = self.area();
        if area.overflow {
            // here and not at a change: the titles may have become fewer since
            self.first = self.first.min(self.last_first());
            let fg = if self.first > 0 { title_fg } else { dim };
            let hot = self.hover_sign == Some(Spot::Back);
            sign(canvas, Sign::ChevronLeft, Rect::new(0, 0, 2, 1), fg, strip, hot);
            canvas.text(0, 0, "‹ ", style(fg, strip, false));
        }
        let mut next = if area.overflow { self.first } else { 0 };
        for (index, x, w) in self.shown() {
            next = index + 1;
            let on = index == self.selected;
            // a tab a drag would be let go on is lit like one under the pointer
            let lit = self.drop_on == Some(index);
            let hot = self.hover.filter(|hover| hover.0 == index).or(lit.then_some((index, false)));
            // the selected tab stands out of the strip: the page's own background
            let accent = theme.get(ThemeRole::Accent);
            let bg = match (lit, on) {
                (true, _) => accent,
                (false, true) => theme.get(ThemeRole::PanelBg),
                (false, false) => strip,
            };
            let fg = match (on, cx.focused()) {
                _ if lit => ink_on(accent, canvas.has_shapes()),
                (true, true) => accent,
                (true, false) => title_fg,
                _ if hot.is_some() => title_fg,
                _ => dim,
            };
            let state = PartState {
                hover: hot.is_some(),
                current: on,
                focus: cx.focused(),
                ..PartState::default()
            };
            canvas.part(Part::Tab(bg), Rect::new(x, 0, w, 1), state);
            let text = style(fg, bg, on);
            let mut at = x + canvas.text(x, 0, " ", text);
            at += canvas.text(at, 0, &self.titles[index], text);
            canvas.text(at, 0, " ", text);
            if self.closable {
                let close_hot = hot.is_some_and(|hover| hover.1);
                let fg = if close_hot {
                    theme.get(ThemeRole::Danger)
                } else if on || hot.is_some() {
                    dim
                } else {
                    quiet
                };
                sign(canvas, Sign::Close, Rect::new(x + w - 2, 0, 2, 1), fg, bg, close_hot);
                canvas.text(x + w - 2, 0, "× ", style(fg, bg, close_hot));
            }
            // the graphical look has a bar of its own under it
            if on && !canvas.has_shapes() {
                canvas.style(x, 0, w, Style::UNDERLINE);
            }
        }
        // where a dragged tab would land
        if let Some(slot) = self.drop_slot
            && let Some(x) = self.slot_x(slot)
        {
            let bar = if x == area.x { x } else { x - 1 };
            let bar = bar.clamp(0, columns - 1);
            let ink = theme.get(ThemeRole::Accent);
            if let Some(ground) = canvas.cell(bar, 0).map(|cell| cell.bg) {
                let part = Part::Strip { ink, ground };
                canvas.part(part, Rect::new(bar, 0, 1, 1), PartState::default());
            }
            if let Some(cell) = canvas.cell(bar, 0) {
                cell.set_ch('▎');
                cell.fg = theme.get(ThemeRole::Accent);
            }
        }
        if area.overflow {
            let fg = if next < self.titles.len() { title_fg } else { dim };
            let at = area.x.saturating_add(area.w);
            let hot = self.hover_sign == Some(Spot::Forth);
            sign(canvas, Sign::ChevronRight, Rect::new(at, 0, 2, 1), fg, strip, hot);
            canvas.text(at, 0, " ›", style(fg, strip, false));
        }
        if self.addable {
            let hot = self.hover_sign == Some(Spot::Add);
            sign(canvas, Sign::Plus, Rect::new(columns - 3, 0, 3, 1), dim, strip, hot);
            canvas.text(columns - 3, 0, " + ", style(dim, strip, false));
        }
    }

    fn mouse(&mut self, cx: &mut Cx<'_, A, TabsEvent>, event: &MouseEvent) -> bool {
        let rect = cx.ui.rect();
        let x = event.x.saturating_sub(rect.x);
        match event.kind {
            MouseKind::Press if event.button == 0 => {
                self.armed = match self.at(x) {
                    Spot::Tab { index, close: false } if self.movable || self.drag_out => {
                        Some((index, x))
                    }
                    _ => None,
                };
                // still a click, until it moves
                false
            }
            MouseKind::Release => {
                self.armed = None;
                false
            }
            MouseKind::Motion
                if event.button == 0 && self.armed.is_some_and(|armed| armed.1 != x) =>
            {
                let Some((index, pressed)) = self.armed.take() else { return true };
                if index >= self.titles.len() {
                    return true;
                }
                // the tab carried is the one shown, as in browsers
                self.select(cx, index);
                let area = match self.slot_x(index) {
                    Some(left) => {
                        let w = self.tab_width(&self.titles[index]);
                        Rect::new(rect.x.saturating_add(left), rect.y, w, 1)
                    }
                    None => Rect::new(rect.x, rect.y, 1, 1),
                };
                let me = cx.ui.me();
                let data = DragData {
                    payload: Box::new(TabDrag { strip: me, index }),
                    label: self.titles[index].clone(),
                    lift: Some(Lift {
                        area,
                        grab: Point::new(rect.x.saturating_add(pressed), rect.y),
                    }),
                    ..DragData::default()
                };
                cx.ui.begin_drag(me, data, Point::new(event.x, event.y));
                true
            }
            MouseKind::Motion => {
                let (hover, sign) = match self.at(x) {
                    Spot::Tab { index, close } => (Some((index, close)), None),
                    Spot::Empty => (None, None),
                    sign => (None, Some(sign)),
                };
                if (hover, sign) != (self.hover, self.hover_sign) {
                    (self.hover, self.hover_sign) = (hover, sign);
                    cx.ui.repaint();
                }
                false
            }
            MouseKind::Press if event.button == 1 && self.closable => {
                // the middle button closes the tab under it, as in browsers and editors
                if let Spot::Tab { index, .. } = self.at(x) {
                    cx.ui.emit(TabsEvent::Closed(index));
                }
                true
            }
            MouseKind::WheelUp | MouseKind::WheelLeft => {
                if self.area().overflow {
                    self.scroll(true);
                } else {
                    self.step(cx, true);
                }
                true
            }
            MouseKind::WheelDown | MouseKind::WheelRight => {
                if self.area().overflow {
                    self.scroll(false);
                } else {
                    self.step(cx, false);
                }
                true
            }
            _ => false,
        }
    }

    fn pointer_shape(&self, cx: &View<'_, A>, at: Point) -> Option<PointerShape> {
        let spot = self.at(at.x.saturating_sub(cx.rect().x));
        (!matches!(spot, Spot::Empty)).then_some(PointerShape::Hand)
    }

    fn click(&mut self, cx: &mut Cx<'_, A, TabsEvent>, at: Point) {
        match self.at(at.x) {
            Spot::Back => self.scroll(true),
            Spot::Forth => self.scroll(false),
            Spot::Add => cx.ui.emit(TabsEvent::Added),
            Spot::Tab { index, close: true } => cx.ui.emit(TabsEvent::Closed(index)),
            Spot::Tab { index, close: false } => self.select(cx, index),
            Spot::Empty => {}
        }
        cx.ui.repaint();
    }

    fn key(&mut self, cx: &mut Cx<'_, A, TabsEvent>, key: &KeyEvent) -> bool {
        if cx.ui.focused() != Some(cx.ui.me()) || self.titles.is_empty() {
            return false;
        }
        match key.key {
            Key::Left => self.step(cx, true),
            Key::Right => self.step(cx, false),
            Key::Home => self.select(cx, 0),
            Key::End => self.select(cx, self.titles.len() - 1),
            Key::Delete if self.closable => {
                if self.selected < self.titles.len() {
                    cx.ui.emit(TabsEvent::Closed(self.selected));
                }
            }
            _ => return false,
        }
        true
    }

    fn hover_item(&self, cx: &View<'_, A>, x: i32, _y: i32) -> Option<u64> {
        self.tab_at(x.saturating_sub(cx.rect().x)).map(|index| index as u64)
    }

    fn tooltip(&self, _cx: &View<'_, A>, item: u64) -> Option<String> {
        let tip = usize::try_from(item).ok().and_then(|index| self.tooltips.get(index));
        tip.filter(|tip| !tip.is_empty()).cloned()
    }

    fn drag_over(
        &mut self,
        cx: &mut Cx<'_, A, TabsEvent>,
        drag: &mut Drag,
        at: Point,
    ) -> DropEffect {
        let slot = self.slot_at(at.x);
        let own = drag.payload().downcast_ref::<TabDrag>().is_some_and(|t| t.strip == cx.ui.me());
        let tab = self.tab_at(at.x).filter(|_| !own && self.onto.is_some());
        self.rest_on(cx, tab);
        if let (Some(index), Some((over, _))) = (tab, &self.onto) {
            let effect = over(&*cx.app, drag, index);
            if effect != DropEffect::None {
                if self.drop_on != Some(index) || self.drop_slot.is_some() {
                    (self.drop_on, self.drop_slot) = (Some(index), None);
                    cx.ui.repaint();
                }
                return effect;
            }
        }
        // what no tab takes may still be let go beside them
        if self.drop_on.take().is_some() {
            cx.ui.repaint();
        }
        let effect = if own {
            if self.movable { DropEffect::Move } else { DropEffect::None }
        } else {
            self.accepts.as_ref().map_or(DropEffect::None, |over| over(&*cx.app, drag, slot))
        };
        let shown = (effect != DropEffect::None).then_some(slot);
        if shown != self.drop_slot {
            self.drop_slot = shown;
            cx.ui.repaint();
        }
        effect
    }

    fn drag_leave(&mut self, cx: &mut Cx<'_, A, TabsEvent>, _drag: &Drag) {
        self.rest_on(cx, None);
        let lit = self.drop_on.take().is_some();
        if self.drop_slot.take().is_some() || lit {
            cx.ui.repaint();
        }
    }

    fn dropped(
        &mut self,
        cx: &mut Cx<'_, A, TabsEvent>,
        drag: &Drag,
        at: Point,
        effect: DropEffect,
    ) {
        let slot = self.slot_at(at.x);
        (self.drop_slot, self.drop_on) = (None, None);
        self.rest_on(cx, None);
        cx.ui.repaint();
        let own = drag.payload().downcast_ref::<TabDrag>().is_some_and(|t| t.strip == cx.ui.me());
        if let (Some(index), Some((over, take))) = (self.tab_at(at.x), &self.onto)
            && !own
            && over(&*cx.app, drag, index) != DropEffect::None
        {
            return take(&mut *cx.app, drag, index, effect);
        }
        match drag.payload().downcast_ref::<TabDrag>() {
            Some(&TabDrag { strip, index }) if strip == cx.ui.me() => {
                let to = if slot > index { slot - 1 } else { slot };
                if to != index && index < self.titles.len() {
                    cx.ui.emit(TabsEvent::Moved { from: index, to });
                }
            }
            _ => {
                if let Some(take) = &self.take {
                    take(&mut *cx.app, drag, slot, effect);
                }
            }
        }
    }

    fn tick(&mut self, cx: &mut Cx<'_, A, TabsEvent>, _key: u32, _cycle: i64) {
        let Some((index, _)) = self.resting.take() else { return };
        // a drag that moved on to what declines it was never said to leave
        let rect = cx.ui.rect();
        let there = cx.ui.drag().is_some_and(|drag| {
            let at = drag.at();
            at.y == rect.y && self.tab_at(at.x.wrapping_sub(rect.x)) == Some(index)
        });
        if there {
            self.select(cx, index);
        }
    }
}

#[cfg(test)]
mod tests;
