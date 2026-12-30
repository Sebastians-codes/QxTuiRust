//! What a widget is, and what it is given while it works.

use std::any::Any;
use std::borrow::Cow;
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};
use std::time::Duration;

use crate::core::canvas::Canvas;
use crate::core::keyboard::KeyboardState;
use crate::core::pictures::Graphics;
use crate::core::theme::Theme;
use crate::core::ui::{App, Id, MenuItem, Overlay, Store, Ui, WidgetId};
use crate::core::{Drag, DropEffect};
use crate::layout::Style;
use crate::terminal::PointerShape;
use crate::terminal::{KeyEvent, MouseEvent};
use crate::{Point, Rect, Size};

/// What a widget is: asked when it matters, so it may change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    /// Takes the keyboard: from Tab, a press on it and [`Ui::focus`].
    pub focusable: bool,
    /// A press and release on it is a [`Widget::click`].
    pub clickable: bool,
    /// While held it gets every mouse event, wherever the pointer is.
    pub captures_mouse: bool,
    /// The right button on it, or on something in it, comes to [`Widget::mouse`] as the other
    /// buttons do and is nothing of the library's.
    pub takes_right_button: bool,
    /// The pointer resting on it is [`Widget::rested`].
    pub rests: bool,
    /// A right drag does not resize it, nor anything around it, though it was made resizable.
    pub keeps_size: bool,
    /// What it paints lies by its children: a new rect for one paints it again.
    pub paints_by_children: bool,
    /// The size of its children follows from its own room, see [`Widget::fit`].
    pub fits_children: bool,
    /// The graphical look draws only the parts it names ([`Canvas::part`]). Otherwise the
    /// frames, buttons, fields, rows and lines it paints are recognised where that is certain.
    pub as_painted: bool,
}

/// A thing on screen. The [`Ui`] owns it; the app holds its [`Id`].
///
/// Only [`Widget::paint`] has to be written.
pub trait Widget<A: App>: Any {
    /// What it says to whoever made it; `()` when one thing is all it can say.
    type Event: 'static;

    /// Runs right before the widget is painted, with layout done: for what painting needs but
    /// cannot do itself. What it says arrives after the frame.
    fn prepare(&mut self, _cx: &mut Cx<'_, A, Self::Event>) {}

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>);

    /// The size it would take in `room`, asked when its style leaves that open.
    fn measure(&mut self, _cx: &View<'_, A>, _room: Size) -> Size {
        Size::default()
    }

    fn flags(&self) -> Flags {
        Flags::default()
    }

    /// A key, offered to the focused widget. `true` when it used it, which also paints the
    /// widget again.
    fn key(&mut self, _cx: &mut Cx<'_, A, Self::Event>, _key: &KeyEvent) -> bool {
        false
    }

    /// A key came up while it has the focus. `true` keeps it from [`App::on_key_release`].
    fn key_release(&mut self, _cx: &mut Cx<'_, A, Self::Event>, _key: &KeyEvent) -> bool {
        false
    }

    /// Text pasted to it through [`Ui::send_paste`].
    fn paste(&mut self, _cx: &mut Cx<'_, A, Self::Event>, _text: &str) -> bool {
        false
    }

    /// Ctrl+A that [`Widget::key`] did not use. `true` when it selected something.
    fn select_all(&mut self, _cx: &mut Cx<'_, A, Self::Event>) -> bool {
        false
    }

    /// What copying takes from it, which Ctrl+C does when [`Widget::key`] did not use it.
    fn selected_text<'a>(&'a self, _view: &View<'a, A>) -> Option<Cow<'a, str>> {
        None
    }

    /// The keyboard went to a widget under it: what a view that scrolls shows it.
    fn descendant_focused(&mut self, _cx: &mut Cx<'_, A, Self::Event>, _focused: WidgetId) {}

    /// A mouse event on it, in the screen's cells. `true` when it used it, which also paints
    /// the widget again.
    fn mouse(&mut self, _cx: &mut Cx<'_, A, Self::Event>, _event: &MouseEvent) -> bool {
        false
    }

    /// Pressed and released on it, `at` counted from its top left.
    fn click(&mut self, _cx: &mut Cx<'_, A, Self::Event>, _at: Point) {}

    /// A second [`Widget::click`] on the same [`Widget::click_element`] soon after the first.
    fn double_click(&mut self, _cx: &mut Cx<'_, A, Self::Event>, _at: Point) {}

    /// What a click at `at` is on: clicks on two rows of a list are no double click.
    fn click_element(&self, _cx: &View<'_, A>, _at: Point) -> u64 {
        0
    }

    /// Whether the pointer is on the widget at a cell inside its rect.
    fn hit_test(&self, _cx: &View<'_, A>, _x: i32, _y: i32) -> bool {
        true
    }

    /// The mouse pointer's shape at a cell of the screen on it; `None` leaves it to what is
    /// around the widget. Asked again after every turn, and of the widget that holds the
    /// mouse wherever the pointer is.
    fn pointer_shape(&self, _cx: &View<'_, A>, _at: Point) -> Option<PointerShape> {
        None
    }

    /// The pointer moved from it onto `to`.
    fn pointer_left(&mut self, _cx: &mut Cx<'_, A, Self::Event>, _to: WidgetId) {}

    /// What dropping the drag at `at` would do; asked at every step of one over the widget
    /// or something in it that declined.
    fn drag_over(
        &mut self,
        _cx: &mut Cx<'_, A, Self::Event>,
        _drag: &mut Drag,
        _at: Point,
    ) -> DropEffect {
        DropEffect::None
    }

    /// The drag it accepted moved off it, or ended: take the highlight away.
    fn drag_leave(&mut self, _cx: &mut Cx<'_, A, Self::Event>, _drag: &Drag) {}

    /// The drag was let go here, with the effect [`Widget::drag_over`] answered.
    fn dropped(
        &mut self,
        _cx: &mut Cx<'_, A, Self::Event>,
        _drag: &Drag,
        _at: Point,
        _effect: DropEffect,
    ) {
    }

    /// Its own drag moved.
    fn drag_moved(&mut self, _cx: &mut Cx<'_, A, Self::Event>, _drag: &Drag) {}

    /// A drag is held on its top (`dir` -1) or bottom (1) row, or on that of something in it:
    /// scroll a step that way. Asked every [`Ui::set_drag_scroll_interval`] while it is held
    /// there, from the widget under the pointer outwards. `true`: it scrolled.
    fn drag_auto_scroll(&mut self, _cx: &mut Cx<'_, A, Self::Event>, _dir: i32) -> bool {
        false
    }

    /// Its own drag is over: with [`DropEffect::None`] when it was called off or nothing
    /// took it.
    fn drag_ended(&mut self, _cx: &mut Cx<'_, A, Self::Event>, _drag: &Drag, _effect: DropEffect) {}

    /// Something under it said `event`. `true` ends the event here.
    fn child(
        &mut self,
        _cx: &mut Cx<'_, A, Self::Event>,
        _from: WidgetId,
        _event: &dyn Any,
    ) -> bool {
        false
    }

    /// A number for what it shows that can change under it: when it differs from the frame
    /// before, the widget is painted again. Leave this out rather than answering a constant:
    /// only a widget that does is asked again.
    fn watch(&self, cx: &View<'_, A>) -> u64 {
        cx.never_watches();
        0
    }

    /// Another widget, or the app, wants to know something; `question` is whatever the two
    /// agree on. `true` when it was answered.
    fn asked(&mut self, _cx: &mut Cx<'_, A, Self::Event>, _question: &mut dyn Any) -> bool {
        false
    }

    /// A timer it set with `key` is due: the `cycle`th time, from 1. It is painted again.
    fn tick(&mut self, _cx: &mut Cx<'_, A, Self::Event>, _key: u32, _cycle: i64) {}

    /// The value its animation `key` has come to. It is painted again.
    fn animate(&mut self, _cx: &mut Cx<'_, A, Self::Event>, _key: u32, _value: f32) {}

    /// A message for it from another thread, or what a job it started answered. It is painted
    /// again.
    fn received(&mut self, _cx: &mut Cx<'_, A, Self::Event>, _what: Box<dyn Any + Send>) {}

    /// It is now on screen.
    fn mounted(&mut self, _cx: &mut Cx<'_, A, Self::Event>) {}

    /// It is off the screen again: removed or detached, whoever did it.
    fn detached(&mut self, _cx: &mut Cx<'_, A, Self::Event>) {}

    /// Layout gave it another place than the one it had.
    fn resized(&mut self, _cx: &mut Cx<'_, A, Self::Event>, _from: Rect, _to: Rect) {}

    /// Its room is another, or a child was folded away or shown again: the place to size its
    /// children by its room, for the same frame. Only asked with [`Flags::fits_children`].
    fn fit(&mut self, _cx: &mut Cx<'_, A, Self::Event>) {}

    /// What it is while open over the screen, see [`Ui::open`].
    fn overlay(&self) -> Overlay {
        Overlay::default()
    }

    /// The box it takes of `screen` while open over it, when not all of it: what is laid over
    /// what is below, casts the shadow and owns a press.
    fn overlay_box(&self, _cx: &View<'_, A>, _screen: Rect) -> Option<Rect> {
        None
    }

    /// Where its first child goes while open over `screen`, when the widget places it rather
    /// than the layout.
    fn body_rect(&self, _cx: &View<'_, A>, _screen: Rect) -> Option<Rect> {
        None
    }

    /// Whether a press on a cell may bring its overlay to the front.
    fn raises_on_press(&self, _cx: &View<'_, A>, _x: i32, _y: i32) -> bool {
        true
    }

    /// The box a right drag resizes, mirrored about its centre, when it is not the widget's
    /// rect that layout sizes.
    fn resize_box(&self, _cx: &View<'_, A>) -> Option<Rect> {
        None
    }

    /// A right drag gives [`Widget::resize_box`] this size.
    fn set_box_size(&mut self, _cx: &mut Cx<'_, A, Self::Event>, _size: Size) {}

    /// What of it the pointer is over, at a cell; `None` over empty room. A tooltip shows and
    /// goes with it.
    fn hover_item(&self, _cx: &View<'_, A>, _x: i32, _y: i32) -> Option<u64> {
        Some(0)
    }

    /// The hint for a [`Widget::hover_item`], in place of the one set with
    /// [`Ui::set_tooltip`].
    fn tooltip(&self, _cx: &View<'_, A>, _item: u64) -> Option<String> {
        None
    }

    /// The screen's cells a [`Widget::hover_item`] takes. Its hint then lies below them, or
    /// above at the bottom edge, and covers none of them; without, it lies by the pointer.
    fn hover_rect(&self, _cx: &View<'_, A>, _item: u64) -> Option<Rect> {
        None
    }

    /// The pointer has rested on it, at `at` from its top left; asked for with
    /// [`Flags::rests`].
    fn rested(&mut self, _cx: &mut Cx<'_, A, Self::Event>, _at: Point) {}

    /// The pointer moved on from what it rested on, to `next`.
    fn unrested(&mut self, _cx: &mut Cx<'_, A, Self::Event>, _next: WidgetId) {}

    /// The menu a right click at `at` opens where none was set with [`Ui::set_menu`];
    /// empty for none, and the widget above is asked.
    fn menu(&self, _cx: &View<'_, A>, _at: Point) -> Vec<MenuItem<A::Msg>> {
        Vec::new()
    }

    /// Whether the wheel has something to scroll in it: a tooltip goes when it turns.
    fn scrollable(&self, _cx: &View<'_, A>) -> bool {
        false
    }

    /// The part of the screen its children may paint in, when not all of it: what a view that
    /// scrolls them answers.
    fn child_clip(&self, _rect: Rect) -> Option<Rect> {
        None
    }
}

/// A widget without the type of its events: the only place that knows it.
pub(crate) trait Erased<A: App>: Any {
    fn prepare(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId);
    /// Its type's name, without the path and the parameters.
    fn name(&self) -> &'static str;
    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>);
    fn measure(&mut self, cx: &View<'_, A>, room: Size) -> Size;
    fn flags(&self) -> Flags;
    fn key(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, key: &KeyEvent) -> bool;
    fn key_release(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, key: &KeyEvent) -> bool;
    fn paste(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, text: &str) -> bool;
    fn select_all(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId) -> bool;
    fn selected_text<'a>(&'a self, view: &View<'a, A>) -> Option<Cow<'a, str>>;
    fn descendant_focused(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, focused: WidgetId);
    fn mouse(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, event: &MouseEvent) -> bool;
    fn click(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, at: Point);
    fn double_click(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, at: Point);
    fn click_element(&self, view: &View<'_, A>, at: Point) -> u64;
    fn hit_test(&self, view: &View<'_, A>, x: i32, y: i32) -> bool;
    fn pointer_shape(&self, view: &View<'_, A>, at: Point) -> Option<PointerShape>;
    fn pointer_left(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, to: WidgetId);
    fn drag_over(
        &mut self,
        app: &mut A,
        ui: &mut Ui<A>,
        me: WidgetId,
        drag: &mut Drag,
        at: Point,
    ) -> DropEffect;
    fn drag_leave(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, drag: &Drag);
    fn dropped(
        &mut self,
        app: &mut A,
        ui: &mut Ui<A>,
        me: WidgetId,
        drag: &Drag,
        at: Point,
        effect: DropEffect,
    );
    fn drag_moved(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, drag: &Drag);
    fn drag_auto_scroll(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, dir: i32) -> bool;
    fn drag_ended(
        &mut self,
        app: &mut A,
        ui: &mut Ui<A>,
        me: WidgetId,
        drag: &Drag,
        effect: DropEffect,
    );
    fn child(
        &mut self,
        app: &mut A,
        ui: &mut Ui<A>,
        me: WidgetId,
        from: WidgetId,
        event: &dyn Any,
    ) -> bool;
    fn watch(&self, cx: &View<'_, A>) -> u64;
    fn asked(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, question: &mut dyn Any) -> bool;
    fn mounted(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId);
    fn detached(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId);
    fn resized(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, from: Rect, to: Rect);
    fn fit(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId);
    fn child_clip(&self, rect: Rect) -> Option<Rect>;
    fn overlay(&self) -> Overlay;
    fn overlay_box(&self, view: &View<'_, A>, screen: Rect) -> Option<Rect>;
    fn body_rect(&self, view: &View<'_, A>, screen: Rect) -> Option<Rect>;
    fn raises_on_press(&self, view: &View<'_, A>, x: i32, y: i32) -> bool;
    fn resize_box(&self, view: &View<'_, A>) -> Option<Rect>;
    fn set_box_size(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, size: Size);
    fn hover_item(&self, view: &View<'_, A>, x: i32, y: i32) -> Option<u64>;
    fn tooltip(&self, view: &View<'_, A>, item: u64) -> Option<String>;
    fn hover_rect(&self, view: &View<'_, A>, item: u64) -> Option<Rect>;
    fn rested(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, at: Point);
    fn unrested(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, next: WidgetId);
    fn menu(&self, view: &View<'_, A>, at: Point) -> Vec<MenuItem<A::Msg>>;
    fn scrollable(&self, view: &View<'_, A>) -> bool;
    fn tick(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, key: u32, cycle: i64);
    fn animate(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, key: u32, value: f32);
    fn received(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, what: Box<dyn Any + Send>);
}

impl<A: App, W: Widget<A>> Erased<A> for W {
    fn prepare(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId) {
        Widget::prepare(self, &mut Cx::new(app, ui, me));
    }

    fn name(&self) -> &'static str {
        let full = std::any::type_name::<W>();
        let bare = full.split('<').next().unwrap_or(full);
        bare.rsplit("::").next().unwrap_or(bare)
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        Widget::paint(self, cx, canvas);
    }

    fn measure(&mut self, cx: &View<'_, A>, room: Size) -> Size {
        Widget::measure(self, cx, room)
    }

    fn flags(&self) -> Flags {
        Widget::flags(self)
    }

    fn key(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, key: &KeyEvent) -> bool {
        Widget::key(self, &mut Cx::new(app, ui, me), key)
    }

    fn key_release(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, key: &KeyEvent) -> bool {
        Widget::key_release(self, &mut Cx::new(app, ui, me), key)
    }

    fn paste(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, text: &str) -> bool {
        Widget::paste(self, &mut Cx::new(app, ui, me), text)
    }

    fn select_all(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId) -> bool {
        Widget::select_all(self, &mut Cx::new(app, ui, me))
    }

    fn selected_text<'a>(&'a self, view: &View<'a, A>) -> Option<Cow<'a, str>> {
        Widget::selected_text(self, view)
    }

    fn descendant_focused(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, focused: WidgetId) {
        Widget::descendant_focused(self, &mut Cx::new(app, ui, me), focused);
    }

    fn mouse(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, event: &MouseEvent) -> bool {
        Widget::mouse(self, &mut Cx::new(app, ui, me), event)
    }

    fn click(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, at: Point) {
        Widget::click(self, &mut Cx::new(app, ui, me), at);
    }

    fn double_click(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, at: Point) {
        Widget::double_click(self, &mut Cx::new(app, ui, me), at);
    }

    fn click_element(&self, view: &View<'_, A>, at: Point) -> u64 {
        Widget::click_element(self, view, at)
    }

    fn hit_test(&self, view: &View<'_, A>, x: i32, y: i32) -> bool {
        Widget::hit_test(self, view, x, y)
    }

    fn pointer_shape(&self, view: &View<'_, A>, at: Point) -> Option<PointerShape> {
        Widget::pointer_shape(self, view, at)
    }

    fn pointer_left(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, to: WidgetId) {
        Widget::pointer_left(self, &mut Cx::new(app, ui, me), to);
    }

    fn drag_over(
        &mut self,
        app: &mut A,
        ui: &mut Ui<A>,
        me: WidgetId,
        drag: &mut Drag,
        at: Point,
    ) -> DropEffect {
        Widget::drag_over(self, &mut Cx::new(app, ui, me), drag, at)
    }

    fn drag_leave(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, drag: &Drag) {
        Widget::drag_leave(self, &mut Cx::new(app, ui, me), drag);
    }

    fn dropped(
        &mut self,
        app: &mut A,
        ui: &mut Ui<A>,
        me: WidgetId,
        drag: &Drag,
        at: Point,
        effect: DropEffect,
    ) {
        Widget::dropped(self, &mut Cx::new(app, ui, me), drag, at, effect);
    }

    fn drag_moved(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, drag: &Drag) {
        Widget::drag_moved(self, &mut Cx::new(app, ui, me), drag);
    }

    fn drag_auto_scroll(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, dir: i32) -> bool {
        Widget::drag_auto_scroll(self, &mut Cx::new(app, ui, me), dir)
    }

    fn drag_ended(
        &mut self,
        app: &mut A,
        ui: &mut Ui<A>,
        me: WidgetId,
        drag: &Drag,
        effect: DropEffect,
    ) {
        Widget::drag_ended(self, &mut Cx::new(app, ui, me), drag, effect);
    }

    fn child(
        &mut self,
        app: &mut A,
        ui: &mut Ui<A>,
        me: WidgetId,
        from: WidgetId,
        event: &dyn Any,
    ) -> bool {
        Widget::child(self, &mut Cx::new(app, ui, me), from, event)
    }

    fn watch(&self, cx: &View<'_, A>) -> u64 {
        Widget::watch(self, cx)
    }

    fn asked(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, question: &mut dyn Any) -> bool {
        Widget::asked(self, &mut Cx::new(app, ui, me), question)
    }

    fn mounted(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId) {
        Widget::mounted(self, &mut Cx::new(app, ui, me));
    }

    fn detached(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId) {
        Widget::detached(self, &mut Cx::new(app, ui, me));
    }

    fn resized(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, from: Rect, to: Rect) {
        Widget::resized(self, &mut Cx::new(app, ui, me), from, to);
    }

    fn fit(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId) {
        Widget::fit(self, &mut Cx::new(app, ui, me));
    }

    fn child_clip(&self, rect: Rect) -> Option<Rect> {
        Widget::child_clip(self, rect)
    }

    fn overlay(&self) -> Overlay {
        Widget::overlay(self)
    }

    fn overlay_box(&self, view: &View<'_, A>, screen: Rect) -> Option<Rect> {
        Widget::overlay_box(self, view, screen)
    }

    fn body_rect(&self, view: &View<'_, A>, screen: Rect) -> Option<Rect> {
        Widget::body_rect(self, view, screen)
    }

    fn raises_on_press(&self, view: &View<'_, A>, x: i32, y: i32) -> bool {
        Widget::raises_on_press(self, view, x, y)
    }

    fn resize_box(&self, view: &View<'_, A>) -> Option<Rect> {
        Widget::resize_box(self, view)
    }

    fn set_box_size(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, size: Size) {
        Widget::set_box_size(self, &mut Cx::new(app, ui, me), size);
    }

    fn hover_item(&self, view: &View<'_, A>, x: i32, y: i32) -> Option<u64> {
        Widget::hover_item(self, view, x, y)
    }

    fn tooltip(&self, view: &View<'_, A>, item: u64) -> Option<String> {
        Widget::tooltip(self, view, item)
    }

    fn hover_rect(&self, view: &View<'_, A>, item: u64) -> Option<Rect> {
        Widget::hover_rect(self, view, item)
    }

    fn rested(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, at: Point) {
        Widget::rested(self, &mut Cx::new(app, ui, me), at);
    }

    fn unrested(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, next: WidgetId) {
        Widget::unrested(self, &mut Cx::new(app, ui, me), next);
    }

    fn menu(&self, view: &View<'_, A>, at: Point) -> Vec<MenuItem<A::Msg>> {
        Widget::menu(self, view, at)
    }

    fn scrollable(&self, view: &View<'_, A>) -> bool {
        Widget::scrollable(self, view)
    }

    fn tick(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, key: u32, cycle: i64) {
        Widget::tick(self, &mut Cx::new(app, ui, me), key, cycle);
    }

    fn animate(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, key: u32, value: f32) {
        Widget::animate(self, &mut Cx::new(app, ui, me), key, value);
    }

    fn received(&mut self, app: &mut A, ui: &mut Ui<A>, me: WidgetId, what: Box<dyn Any + Send>) {
        Widget::received(self, &mut Cx::new(app, ui, me), what);
    }
}

/// What a widget reads while it is measured, painted or watched: nothing can change.
pub struct View<'a, A: App> {
    pub app: &'a A,
    pub(crate) store: &'a Store<A>,
    pub(crate) slot: u32,
    pub(crate) now: Duration,
    pub(crate) intact: bool,
    pub(crate) watches: std::cell::Cell<bool>,
}

impl<'a, A: App> View<'a, A> {
    pub fn theme(&self) -> &'a Theme {
        &self.store.theme
    }

    /// The widget's place on screen, as layout left it.
    pub fn rect(&self) -> Rect {
        self.store.rect(self.slot)
    }

    /// The width and height of a cell in the display's pixels, where the terminal paints
    /// [`Mask`](crate::render::Mask)s: what they are to be made for. When it changes, every
    /// widget paints again.
    pub fn mask_cell(&self) -> Option<Size> {
        self.store.masks.map(|(width, height)| Size::new(width.into(), height.into()))
    }

    /// The `Ui`'s clock.
    pub fn time(&self) -> Duration {
        self.now
    }

    /// While painting: the cells are as this widget left them, so it may paint only what
    /// changed.
    pub fn intact(&self) -> bool {
        self.intact
    }

    /// The widget being looked at from.
    pub fn me(&self) -> WidgetId {
        self.store.id(self.slot)
    }

    /// Where the pointer last was, in cells.
    pub fn pointer(&self) -> Option<Point> {
        self.store.pointer
    }

    /// The drag in progress. `None` inside the handlers that are handed it.
    pub fn drag(&self) -> Option<&'a Drag> {
        self.store.drag.as_ref()
    }

    /// The keys held now.
    pub fn keys(&self) -> &'a KeyboardState {
        &self.store.keys
    }

    /// Whether the pointer is over the widget.
    pub fn hovered(&self) -> bool {
        self.store.hovered == Some(self.store.id(self.slot))
    }

    /// Whether it shows the pushed-down look: a button is held down on it, or it has just
    /// been clicked ([`Ui::flash_pressed`]).
    pub fn pressed(&self) -> bool {
        let me = self.store.id(self.slot);
        self.store.pressed == Some(me) || self.store.flashing.contains(&me)
    }

    /// Whether the widget has the keyboard.
    pub fn focused(&self) -> bool {
        self.store.focus == Some(self.store.id(self.slot))
    }

    /// Whether overlays keep their boxes to the top of the screen, see
    /// [`OverlaySettings::at_top`](crate::core::OverlaySettings).
    pub fn overlays_at_top(&self) -> bool {
        self.store.overlays_at_top
    }

    /// Where another widget is.
    pub(crate) fn rect_of(&self, id: WidgetId) -> Rect {
        self.store.find(id).map_or(Rect::default(), |index| self.store.rect(index as u32))
    }

    /// Whether another widget has the keyboard.
    pub(crate) fn has_focus(&self, id: WidgetId) -> bool {
        self.store.focus == Some(id)
    }

    pub(crate) fn original_look(&self) -> bool {
        self.store.original_look
    }

    /// Whether the widget or one under it has the keyboard: frames light up around the
    /// focused part.
    pub fn has_focus_within(&self) -> bool {
        self.store.focus.is_some_and(|id| self.store.within(id, self.slot))
    }

    /// How pictures look in this terminal, and the size of a cell. A widget that depends on it
    /// answers it from [`Widget::watch`]: the terminal says it a moment after the start.
    pub fn graphics(&self) -> Graphics {
        self.store.looks.asked.set(true);
        self.store.looks.graphics
    }

    /// Another widget, to read. `None` for a stale id, another type, or the widget itself.
    pub fn get<W: Widget<A>>(&self, id: Id<W>) -> Option<&'a W> {
        self.store.get(id)
    }

    pub(crate) fn never_watches(&self) {
        self.watches.set(false);
    }
}

/// What a handler is given: the app's state to change, and the screen.
pub struct Cx<'a, A: App, E> {
    pub app: &'a mut A,
    pub ui: Tree<'a, A, E>,
}

impl<'a, A: App, E> Cx<'a, A, E> {
    pub(crate) fn new(app: &'a mut A, ui: &'a mut Ui<A>, me: WidgetId) -> Self {
        Cx { app, ui: Tree { ui, me, events: PhantomData } }
    }
}

/// The [`Ui`] as one of its widgets sees it: all of it, and what is the widget's own.
pub struct Tree<'a, A: App, E> {
    ui: &'a mut Ui<A>,
    me: WidgetId,
    events: PhantomData<fn(E)>,
}

impl<A: App, E: 'static> Tree<'_, A, E> {
    /// The widget this is the screen of.
    pub fn me(&self) -> WidgetId {
        self.me
    }

    /// Says `event` to the widgets above, and the app if none of them takes it.
    pub fn emit(&mut self, event: E) {
        self.ui.say(self.me, Box::new(event));
    }

    /// The widget looks different now: paint it again.
    pub fn repaint(&mut self) {
        self.ui.invalidate(self.me);
    }

    pub fn rect(&self) -> Rect {
        self.ui.rect_of(self.me)
    }

    /// Where the pointer is in the units of a drawing, from the widget's top left: to the pixel
    /// where the terminal says it, else the middle of its cell.
    pub fn units_at(&self, event: &MouseEvent) -> [f32; 2] {
        let (rect, units, cell) = (self.rect(), self.ui.units(), self.ui.cell_pixels());
        if event.px < 0 || event.py < 0 || cell.w <= 0 || cell.h <= 0 {
            return units.middle(Point::new(event.x - rect.x, event.y - rect.y));
        }
        let from = units.of(rect.x, rect.y);
        let along = |at: i32, side: i32, of: f32| at as f32 / side as f32 * of;
        [along(event.px, cell.w, 2.0) - from[0], along(event.py, cell.h, units.row) - from[1]]
    }

    /// [`Ui::open`], for an overlay that belongs to this widget: what it says is offered
    /// here first, and it closes when the widget leaves.
    pub fn open<M, P: Place<A, M>>(&mut self, widget: P) -> Id<P::Widget> {
        self.ui.open_for(Some(self.me), widget)
    }
}

impl<A: App, E> Deref for Tree<'_, A, E> {
    type Target = Ui<A>;

    fn deref(&self) -> &Ui<A> {
        self.ui
    }
}

impl<A: App, E> DerefMut for Tree<'_, A, E> {
    fn deref_mut(&mut self) -> &mut Ui<A> {
        self.ui
    }
}

/// A widget with the layout style it is added with.
#[derive(Debug, Default)]
pub struct Node<W> {
    pub widget: W,
    pub style: Style,
}

/// The layout setters on a widget itself, so it needs no [`Node`] written out; a widget gets
/// them with `impl Styled for Its {}`.
pub trait Styled: Sized {
    fn styled(self, set: impl FnOnce(&mut Style)) -> Node<Self> {
        let mut node = Node { widget: self, style: Style::default() };
        set(&mut node.style);
        node
    }

    /// Columns it takes, whatever its content.
    fn width(self, columns: i32) -> Node<Self> {
        self.styled(|s| s.width = Some(columns))
    }

    /// Rows it takes, whatever its content.
    fn height(self, rows: i32) -> Node<Self> {
        self.styled(|s| s.height = Some(rows))
    }

    /// Its share of what is left over in its row or column.
    fn grow(self, share: f32) -> Node<Self> {
        self.styled(|s| s.grow = share)
    }

    /// Cells between its children.
    fn gap(self, cells: i32) -> Node<Self> {
        self.styled(|s| s.gap = cells)
    }
}

impl<W> Node<W> {
    pub fn styled(mut self, set: impl FnOnce(&mut Style)) -> Self {
        set(&mut self.style);
        self
    }

    /// [`Styled::width`].
    pub fn width(self, columns: i32) -> Self {
        self.styled(|s| s.width = Some(columns))
    }

    /// [`Styled::height`].
    pub fn height(self, rows: i32) -> Self {
        self.styled(|s| s.height = Some(rows))
    }

    /// [`Styled::grow`].
    pub fn grow(self, share: f32) -> Self {
        self.styled(|s| s.grow = share)
    }

    /// [`Styled::gap`].
    pub fn gap(self, cells: i32) -> Self {
        self.styled(|s| s.gap = cells)
    }
}

/// A widget, or a widget with its style: what [`Ui::add`] takes. `M` only tells the two apart,
/// since an app may make its own widget of a `Node`.
pub trait Place<A: App, M> {
    type Widget: Widget<A>;

    fn node(self) -> Node<Self::Widget>;
}

pub struct Bare;
pub struct Styles;

impl<A: App, W: Widget<A>> Place<A, Bare> for W {
    type Widget = W;

    fn node(self) -> Node<W> {
        Node { widget: self, style: Style::default() }
    }
}

impl<A: App, W: Widget<A>> Place<A, Styles> for Node<W> {
    type Widget = W;

    fn node(self) -> Node<W> {
        self
    }
}
