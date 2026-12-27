//! What a widget is, and what it is given while it works.

use std::any::Any;
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};
use std::time::Duration;

use crate::core::canvas::Canvas;
use crate::core::theme::Theme;
use crate::core::ui::{App, Id, Store, Ui, WidgetId};
use crate::layout::Style;
use crate::{Rect, Size};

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
    fn child_clip(&self, rect: Rect) -> Option<Rect>;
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

    fn child_clip(&self, rect: Rect) -> Option<Rect> {
        Widget::child_clip(self, rect)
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

    /// The `Ui`'s clock.
    pub fn time(&self) -> Duration {
        self.now
    }

    /// While painting: the cells are as this widget left them, so it may paint only what
    /// changed.
    pub fn intact(&self) -> bool {
        self.intact
    }

    /// Another widget, to read. `None` for a stale id, another type, or the widget itself.
    pub fn get<W: Widget<A>>(&self, id: Id<W>) -> Option<&'a W> {
        self.store.get(id)
    }

    fn never_watches(&self) {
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
