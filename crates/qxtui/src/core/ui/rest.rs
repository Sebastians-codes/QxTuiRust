//! What the pointer resting on a widget brings up, and what a right click does: tooltips,
//! [`Widget::rested`] and context menus.

use std::collections::HashMap;

use super::menu::ContextMenu;
use super::tip::TipBox;
use super::*;
use crate::Point;

const DELAY: Duration = Duration::from_millis(700);

type Menu<A> = Box<dyn Fn(&A, Point) -> Vec<MenuItem<<A as App>::Msg>>>;

/// What the app set for one widget.
struct Extras<A: App> {
    tooltip: Option<String>,
    delay: Option<Duration>,
    menu: Option<Menu<A>>,
}

impl<A: App> Default for Extras<A> {
    fn default() -> Self {
        Self { tooltip: None, delay: None, menu: None }
    }
}

pub(super) struct Rest<A: App> {
    extras: HashMap<WidgetId, Extras<A>>,
    delay: Duration,
    /// What of the hovered widget the pointer is over.
    item: Option<u64>,
    /// Where the pointer is.
    anchor: Point,
    /// When the pointer will have rested, on what, on which item of it, and the hint it
    /// gets then.
    due: Option<(Duration, WidgetId, u64, Option<String>)>,
    /// The item's hint has shown: not again until the pointer moves on.
    shown: bool,
    tip: Option<WidgetId>,
    /// The widget last told it was rested on.
    rested: Option<WidgetId>,
}

impl<A: App> Default for Rest<A> {
    fn default() -> Self {
        Self {
            extras: HashMap::new(),
            delay: DELAY,
            item: None,
            anchor: Point::default(),
            due: None,
            shown: false,
            tip: None,
            rested: None,
        }
    }
}

impl<A: App> Rest<A> {
    pub(super) fn forget(&mut self, id: WidgetId) {
        if !self.extras.is_empty() {
            self.extras.remove(&id);
        }
    }

    /// Nothing is under the pointer any more, as far as anyone knows.
    pub(super) fn unhover(&mut self) {
        self.item = None;
        self.shown = false;
    }
}

impl<A: App> Ui<A> {
    /// The hint that shows while the pointer rests on `id`; empty takes it away. Lines are
    /// apart by `\n`. A widget with children shows none: the hint belongs to what is in it.
    pub fn set_tooltip(&mut self, id: impl Into<WidgetId>, text: impl Into<String>) {
        let text = text.into();
        if let Some(extras) = self.extras(id.into()) {
            extras.tooltip = (!text.is_empty()).then_some(text);
        }
    }

    /// How long the pointer rests before `id` shows its hint; `None`: as long as everywhere.
    pub fn set_tooltip_delay(&mut self, id: impl Into<WidgetId>, delay: Option<Duration>) {
        if let Some(extras) = self.extras(id.into()) {
            extras.delay = delay;
        }
    }

    /// How long the pointer rests before a hint shows; 700 ms from the start.
    pub fn set_default_tooltip_delay(&mut self, delay: Duration) {
        self.rest.delay = delay;
    }

    /// The menu a right click on `id` opens, or on something in it that has none; `menu` is
    /// given where the click was from the widget's top left. No rows: no menu.
    pub fn set_menu(
        &mut self,
        id: impl Into<WidgetId>,
        menu: impl Fn(&A, Point) -> Vec<MenuItem<A::Msg>> + 'static,
    ) {
        if let Some(extras) = self.extras(id.into()) {
            extras.menu = Some(Box::new(menu));
        }
    }

    fn extras(&mut self, id: WidgetId) -> Option<&mut Extras<A>> {
        self.store.find(id)?;
        Some(self.rest.extras.entry(id).or_default())
    }

    /// When the pointer will have rested long enough: a frame is due then.
    pub fn rest_deadline(&self) -> Option<Duration> {
        self.rest.due.as_ref().map(|&(at, ..)| at)
    }

    /// The pointer is over `target` at `at`, having moved there.
    pub(super) fn rest_motion(&mut self, app: &mut A, target: WidgetId, at: Point) {
        self.rest.anchor = at;
        let same = self.store.hovered == Some(target);
        let Some(index) = self.store.find(target) else { return };
        let now = self.timers.clock.now();
        let widget = self.store.slots[index].widget.as_deref();
        let view = self.view_of(app, index as u32, now);
        let item = widget.and_then(|w| w.hover_item(&view, at.x, at.y));
        if same && item == self.rest.item {
            // a hint is for a pointer at rest: while it moves, the delay starts over. A
            // shown one follows it, and one that went away stays away.
            if !self.rest.shown {
                self.cancel_tooltip();
                self.settle(app);
                self.arm_tooltip(app, target);
            } else if let Some(tip) = self.rest.tip {
                self.move_tip(tip, at);
            }
            return;
        }
        self.rest.shown = false;
        self.cancel_tooltip();
        self.settle(app);
        if let Some(rested) = self.rest.rested.take() {
            self.call(rested, |w, ui| w.unrested(app, ui, rested, target));
        }
        if !same {
            let left = self.store.hovered;
            self.reset_hover();
            if let Some(left) = left {
                self.call(left, |w, ui| w.pointer_left(app, ui, left, target));
            }
            self.store.hovered = Some(target);
            self.invalidate(target);
        }
        self.rest.item = item;
        self.arm_tooltip(app, target);
    }

    pub(crate) fn reset_hover(&mut self) {
        if let Some(hovered) = self.store.hovered.take() {
            self.invalidate(hovered);
        }
        self.rest.unhover();
    }

    fn move_tip(&mut self, tip: WidgetId, to: Point) {
        let Some(index) = self.store.find(tip) else { return };
        let widget = self.store.slots[index].widget.as_deref_mut();
        let tip = widget.and_then(|w| (w as &mut dyn Any).downcast_mut::<TipBox>());
        if let Some(tip) = tip
            && tip.anchor != to
        {
            tip.anchor = to;
            self.mark(index);
        }
    }

    /// The hint for what the pointer is over.
    fn tooltip_of(&self, app: &A, target: WidgetId, item: u64) -> Option<String> {
        let index = self.store.find(target)?;
        // a container has no hint of its own: over it means over its frame, and the hint
        // belongs to what is in it
        if !self.store.slots[index].children.is_empty() {
            return None;
        }
        let now = self.timers.clock.now();
        let widget = self.store.slots[index].widget.as_deref()?;
        let own = widget.tooltip(&self.view_of(app, index as u32, now), item);
        let text = own.or_else(|| self.rest.extras.get(&target)?.tooltip.clone())?;
        (!text.is_empty()).then_some(text)
    }

    fn arm_tooltip(&mut self, app: &mut A, target: WidgetId) {
        let Some(item) = self.rest.item else { return };
        // read now: what happens under the pointer while it rests doesn't change the hint
        let text = self.tooltip_of(app, target, item);
        if text.is_none() && !self.flags(target).rests {
            return;
        }
        let delay = self.rest.extras.get(&target).and_then(|e| e.delay);
        let delay = delay.unwrap_or(self.rest.delay).max(Duration::from_millis(1));
        let due = self.timers.clock.now().saturating_add(delay);
        self.rest.due = Some((due, target, item, text));
    }

    /// Takes the hint away, shown or not yet.
    pub(super) fn cancel_tooltip(&mut self) {
        self.rest.due = None;
        if let Some(tip) = self.rest.tip {
            self.remove(tip);
            self.rest.tip = None;
        }
    }

    /// Shows the hint once the pointer has rested long enough.
    pub(super) fn rest_due(&mut self, app: &mut A) {
        let now = self.timers.clock.now();
        let Some((_, target, item, text)) = self.rest.due.take_if(|(at, ..)| now >= *at) else {
            return;
        };
        if self.store.hovered != Some(target) || self.rest.item != Some(item) {
            return;
        }
        self.rest.shown = true;
        if self.flags(target).rests {
            self.rest.rested = Some(target);
            let rect = self.rect(target);
            let anchor = self.rest.anchor;
            let local = Point::new(anchor.x - rect.x, anchor.y - rect.y);
            self.call(target, |w, ui| w.rested(app, ui, target, local));
            self.settle(app);
        }
        if let Some(text) = text
            && self.rest.tip.is_none()
        {
            let over = self.store.find(target).and_then(|index| {
                let widget = self.store.slots[index].widget.as_deref()?;
                widget.hover_rect(&self.view_of(app, index as u32, now), item)
            });
            let shadow = self.overlays.settings.original_look;
            let index = self.insert(Node {
                style: Default::default(),
                widget: TipBox::new(text, self.rest.anchor, over, shadow),
            });
            self.rest.tip = Some(self.store.id(index));
            self.push_layer(index, None);
        }
    }

    /// The menu of the nearest widget at or around `from` that has rows for this click.
    pub(super) fn open_context_menu(&mut self, app: &mut A, from: WidgetId, at: Point) {
        let mut next = Some(from);
        while let Some(id) = next {
            let Some(index) = self.store.find(id) else { return };
            let rect = self.store.slots[index].rect;
            let local = Point::new(at.x - rect.x, at.y - rect.y);
            let items = match self.rest.extras.get(&id).and_then(|e| e.menu.as_ref()) {
                Some(menu) => menu(app, local),
                None => {
                    let now = self.timers.clock.now();
                    let widget = self.store.slots[index].widget.as_deref();
                    let view = self.view_of(app, index as u32, now);
                    widget.map_or_else(Vec::new, |w| w.menu(&view, local))
                }
            };
            if !items.is_empty() {
                self.open_for(Some(id), ContextMenu::new(items, at).of_widget(id));
                return;
            }
            next = self.parent(id);
        }
    }

    /// The widget's own [`View`], for one that needs it while handling an event.
    pub(crate) fn view<R>(&self, app: &A, id: WidgetId, f: impl FnOnce(&View<'_, A>) -> R) -> R {
        let index = self.store.find(id).map(|i| i as u32);
        let index = index.expect("the widget that runs");
        f(&self.view_of(app, index, self.timers.clock.now()))
    }
}
