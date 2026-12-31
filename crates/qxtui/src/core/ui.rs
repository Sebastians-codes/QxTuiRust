//! The widgets of one screen: who holds them, what they say, and the frames they are painted in.

use std::any::Any;
use std::collections::{HashMap, VecDeque};
use std::marker::PhantomData;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use crate::anim::{Clock, Scheduler};
use crate::core::canvas::guess::{self, Known, Memory};
use crate::core::canvas::{Canvas, PartState, Sharp, Under};
use crate::core::jobs::message;
use crate::core::keyboard::KeyboardState;
use crate::core::pictures::{Gallery, Looks};
use crate::core::theme::{Theme, ThemeRole};
use crate::core::widget::{Cx, Erased, Flags, Node, Place, View, Widget};
use crate::layout::{Content, Layout, NodeId, Style, take_out};
use crate::render::drawing::{Drawings, area};
use crate::render::shapes::Named;
use crate::render::{
    Cell, CellBuffer, Kind, RenderResult, Renderer, Shape, Style as CellStyle, TextStyle, mask,
};
use crate::terminal::PointerShape;
use crate::terminal::{KeyEvent, MouseEvent, restore};
use crate::{Color, Point, Rect, Size};

mod beat;
mod clipboard;
mod drag;
mod drops;
mod held;
mod hosted;
mod input;
mod menu;
mod mouse;
mod notice;
mod overlay;
mod resize;
mod rest;
mod run;
mod shapes;
mod time;
mod tip;
mod toast;
mod told;
mod windows;
mod work;

pub use drag::{Drag, DragData, DragLook, DragPicture, DropEffect, Lift, PaintDrag};
pub use drops::{FileDrag, Offer};
pub use hosted::{AppHost, Ended, HostSender, TimerId, ViewId};
pub(crate) use menu::BarAsk;
pub use menu::{ContextMenu, MenuItem, MenuPicked};
pub use overlay::{Overlay, OverlayKind, OverlaySettings};
pub use resize::Resizable;
use time::{Due, Timer};
pub use toast::{Toast, ToastKind, ToastPlacement};
pub use work::Sender;

/// The application: its state, and the one place its messages arrive.
pub trait App: Sized + 'static {
    type Msg: 'static;

    fn update(&mut self, ui: &mut Ui<Self>, msg: Self::Msg);

    /// Whether a widget that panics is caught and told to [`App::widget_error`], in place of
    /// ending the app. It needs a build that unwinds.
    const CATCHES_WIDGET_ERRORS: bool = false;

    /// The widget `id` panicked while it painted or handled input, saying `what`. One that
    /// failed to paint shows that in its rect and is reported once until it has painted
    /// again. Called in the middle of a frame: leave the tree alone.
    fn widget_error(&mut self, _ui: &mut Ui<Self>, _id: WidgetId, _what: &str) {}

    /// A job panicked, or no thread could be had for it: `what` it said.
    fn fault(&mut self, _ui: &mut Ui<Self>, _what: String) {}

    /// Sees every key first, ahead of the focused widget; `true` keeps it.
    fn key_preview(&mut self, _ui: &mut Ui<Self>, _key: &KeyEvent) -> bool {
        false
    }

    /// A key nothing before wanted.
    fn on_key(&mut self, _ui: &mut Ui<Self>, _key: &KeyEvent) {}

    /// A key came up and the focused widget did not keep it.
    fn on_key_release(&mut self, _ui: &mut Ui<Self>, _key: &KeyEvent) {}

    /// Text was pasted. `false`: it is typed as keys instead.
    fn on_paste(&mut self, _ui: &mut Ui<Self>, _text: &str) -> bool {
        false
    }

    /// Sees every mouse event first; `true` keeps it.
    fn mouse_preview(&mut self, _ui: &mut Ui<Self>, _event: &MouseEvent) -> bool {
        false
    }

    /// Ctrl and a turn of the wheel: 1 up, -1 down. `false`: it scrolls as any turn does.
    fn on_ctrl_wheel(&mut self, _ui: &mut Ui<Self>, _turn: i32) -> bool {
        false
    }

    /// The keyboard went to another widget, or to none.
    fn focus_changed(&mut self, _ui: &mut Ui<Self>, _to: Option<WidgetId>) {}
}

/// How long the terminal has to hold still after a resize before the screen is sent once more:
/// terminals may apply their own grid change after reporting the new size.
const RESIZE_SETTLE: Duration = Duration::from_millis(120);
/// How many frames a second follow one another where nobody says otherwise.
const FRAME_RATE: f64 = 60.0;

/// No slot, or no place in the paint order.
const NONE: u32 = u32::MAX;

const LIVE: u8 = 1;
const DIRTY: u8 = 1 << 1;
const MOUNTED: u8 = 1 << 2;
const DISABLED: u8 = 1 << 3;
const SURVIVES: u8 = 1 << 4;
const NEVER_WATCHES: u8 = 1 << 5;
/// The cells are still the widget's last paint, unless the epoch says otherwise.
const HELD: u8 = 1 << 6;
/// It has been laid out, so a change of its rect is news to it.
const SEEN: u8 = 1 << 7;

/// Names a widget of one [`Ui`]. One whose widget is gone, or of another `Ui`, reads as
/// nothing everywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WidgetId {
    ui: u32,
    index: u32,
    generation: u32,
}

impl WidgetId {
    /// The same id, taken to name a `W`; reading it gives nothing when it does not.
    pub fn cast<W>(self) -> Id<W> {
        Id { raw: self, kind: PhantomData }
    }
}

/// A [`WidgetId`] that knows its widget's type.
pub struct Id<W> {
    raw: WidgetId,
    kind: PhantomData<fn() -> W>,
}

impl<W> Id<W> {
    pub fn raw(self) -> WidgetId {
        self.raw
    }
}

impl<W> Clone for Id<W> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<W> Copy for Id<W> {}

impl<W> PartialEq for Id<W> {
    fn eq(&self, other: &Self) -> bool {
        self.raw == other.raw
    }
}

impl<W> Eq for Id<W> {}

impl<W> std::hash::Hash for Id<W> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.raw.hash(state);
    }
}

impl<W> std::fmt::Debug for Id<W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.raw.fmt(f)
    }
}

impl<W> From<Id<W>> for WidgetId {
    fn from(id: Id<W>) -> Self {
        id.raw
    }
}

type Connect<M> = Box<dyn FnMut(Box<dyn Any>) -> Option<M>>;

struct Slot<A: App> {
    /// `None` while the widget runs, and in a free slot.
    widget: Option<Box<dyn Erased<A>>>,
    connect: Option<Connect<A::Msg>>,
    children: Vec<u32>,
    parent: u32,
    generation: u32,
    resizable: Resizable,
    flags: u8,
    /// Its place in the paint order.
    pos: u32,
    node: NodeId,
    rect: Rect,
    /// What `watch` last answered.
    watched: Option<u64>,
    /// What the last paint covered, and the epoch it was in.
    painted: (Rect, u64),
    /// `limit` and `off` of the paint pass `pass`: where the ancestors let it paint, and whether
    /// it or one of them is disabled.
    pass: u64,
    limit: Rect,
    off: bool,
    painted_times: u64,
    /// Its last paint panicked.
    failed: bool,
    /// What it laid under its cells at its last paint.
    shapes: Vec<Shape>,
    /// What scrolls in it.
    windows: Vec<windows::Window>,
    /// The one ground there was round its edge before it painted there, and what its last paint
    /// left there.
    behind: Option<Color>,
    left: Option<guess::Rim>,
    /// What was recognised in its cells and has to be known at its next paint.
    memory: Option<Box<Memory>>,
}

pub(crate) struct Store<A: App> {
    tag: u32,
    slots: Vec<Slot<A>>,
    pub(crate) theme: Theme,
    /// [`Ui::set_ground`].
    ground: Option<ThemeRole>,
    /// May be stale: read it through [`Ui::focused`].
    pub(crate) focus: Option<WidgetId>,
    /// The slots that asked for a drawing when they were last painted. May be stale.
    drawers: Vec<u32>,
    /// Under the pointer, and held down by a button. May be stale.
    pub(crate) hovered: Option<WidgetId>,
    pub(crate) pressed: Option<WidgetId>,
    /// Those showing the pushed-down look after a click.
    pub(crate) flashing: Vec<WidgetId>,
    pub(crate) keys: KeyboardState,
    /// Out while a handler is handed it.
    pub(crate) drag: Option<Drag>,
    pub(crate) looks: Looks,
    /// Where the pointer last was, in cells.
    pub(crate) pointer: Option<crate::Point>,
    /// Where the button now held down was pressed.
    held_from: Option<Point>,
    /// [`OverlaySettings::at_top`], for the widgets that place a box.
    pub(crate) overlays_at_top: bool,
    /// [`OverlaySettings::original_look`], likewise.
    pub(crate) original_look: bool,
    /// Whether the widgets lay shapes under their cells.
    pub(crate) shaped: bool,
    /// Counts what the user does other than move the pointer.
    acts: u32,
    /// Units of a drawing a cell is high where the terminal draws them; `None`: they are made
    /// of braille.
    pub(crate) sharp: Option<f32>,
    /// Bytes of lists a drawing may have to be drawn so.
    pub(crate) room: usize,
    /// Whether the terminal draws free texts at their places.
    pub(crate) texts: bool,
    /// The size of cell the terminal paints masks at; `None`: it paints none.
    pub(crate) masks: Option<(u16, u16)>,
    toasts: toast::Toasts<A>,
}

impl<A: App> Store<A> {
    pub(crate) fn find(&self, id: WidgetId) -> Option<usize> {
        let slot = self.slots.get(id.index as usize)?;
        (id.ui == self.tag && slot.generation == id.generation && slot.flags & LIVE != 0)
            .then_some(id.index as usize)
    }

    pub(crate) fn id(&self, index: u32) -> WidgetId {
        let generation = self.slots[index as usize].generation;
        WidgetId { ui: self.tag, index, generation }
    }

    /// Whether `child`, listed by `parent`, is still its child: [`Ui::remove_all`] leaves
    /// those it removed in the list until it is done.
    fn holds(&self, parent: u32, child: u32) -> bool {
        self.slots[child as usize].parent == parent
    }

    /// Whether `id` is the widget in `slot` or lies under it.
    pub(crate) fn within(&self, id: WidgetId, slot: u32) -> bool {
        let Some(at) = self.find(id) else { return false };
        let mut at = at as u32;
        while at != NONE && at != slot {
            at = self.slots[at as usize].parent;
        }
        at == slot
    }

    pub(crate) fn rect(&self, index: u32) -> Rect {
        self.slots.get(index as usize).map_or(Rect::default(), |s| s.rect)
    }

    pub(crate) fn get<W: Widget<A>>(&self, id: Id<W>) -> Option<&W> {
        let widget = self.slots[self.find(id.raw)?].widget.as_deref()?;
        (widget as &dyn Any).downcast_ref()
    }
}

/// A removed widget, kept until what it says on leaving has been delivered.
struct Buried<A: App> {
    widget: Option<Box<dyn Erased<A>>>,
    connect: Option<Connect<A::Msg>>,
    parent: Option<WidgetId>,
}

/// Asked of a widget the keyboard came to or left.
pub(crate) struct FocusHeld;

/// What a widget is owed as soon as the app is at hand.
enum Task<M> {
    Mounted(WidgetId, bool),
    /// With whether it left inside [`Ui::quietly`].
    Detached(WidgetId, bool),
    Resized(WidgetId, Rect, Rect),
    /// With the widget under it that took the keyboard.
    DescendantFocused(WidgetId, WidgetId),
    FocusChanged(Option<WidgetId>),
    /// A widget got the keyboard or lost it: it is asked [`FocusHeld`].
    FocusHeld(WidgetId),
    DragStarted,
    DragCancel(Box<Drag>),
    /// A message for the app, from a widget that has to say it behind what is already waiting.
    Update(M),
    /// A held key let go of by the `Ui` itself.
    KeyRelease(KeyEvent),
}

pub struct Ui<A: App> {
    pub(super) store: Store<A>,
    layout: Layout,
    /// The slot behind each layout node, by the node's index.
    node_slots: Vec<u32>,
    free: Vec<u32>,
    root: u32,

    said: VecDeque<(WidgetId, Box<dyn Any>)>,
    tasks: VecDeque<Task<A::Msg>>,
    buried: HashMap<WidgetId, Buried<A>>,
    quiet: u32,
    /// How many widgets and updates are running: what they say waits for them to return.
    running: u32,

    /// Mounted widgets, parents before children; rebuilt when `tree_changed`.
    order: Vec<u32>,
    /// A bit for each place in `order` whose widget wants painting.
    dirty: Vec<u64>,
    /// The widgets whose `watch` is to be asked.
    watchers: Vec<u32>,
    /// The widgets that see keys before all others, asked the latest first.
    previews: Vec<WidgetId>,
    tree_changed: bool,
    keyboard: held::Protocol,
    /// How many updates have run.
    updates: u32,
    /// An update ran after the watches were asked: they are asked again at once.
    ask_again: bool,
    needs_layout: bool,
    /// Widgets to size their children anew once layout is done.
    fitting: Vec<WidgetId>,

    size: Size,
    tab_cycles: bool,
    mouse: mouse::Mouse,
    overlays: overlay::Overlays,
    rest: rest::Rest<A>,
    /// From a drag's start to its end, whether it is at home or handed to a handler.
    dragging: bool,
    /// The modes asked for beyond what entering a terminal turns on.
    modes: Vec<&'static [u8]>,
    /// Whether a paste nobody else takes goes to the focused widget.
    paste_into_inputs: bool,
    shift_mouse: bool,
    /// The pointer's shape as the terminal was last told it.
    pointer_shape: Option<PointerShape>,
    pointer_shapes: bool,
    drops: drops::Drops,
    /// Who gives the keyboard up once what was said has been heard, if it still has it.
    let_go: Option<WidgetId>,
    drag_serial: u32,
    drag_scroll: drag::AutoScroll,

    /// A resize the next frame has to take on.
    resized: bool,
    /// [`Ui::set_hardware_scroll`] was called: the terminal's name no longer decides it.
    hardware_scroll_set: bool,
    base: CellBuffer,
    shapes: shapes::Gathered,
    renderer: Renderer,
    /// Counts whatever may have overwritten painted cells behind their widgets' backs.
    epoch: u64,
    pass: u64,
    /// Every transition and timer, and the clock the frames are timed by.
    timers: Scheduler<Due>,
    /// Stands in for `timers` while they tick, and is `None` then.
    spare: Option<Scheduler<Due>>,
    /// The app's timers and everything that fires once; [`Due::Listed`] names a place here.
    listed: Vec<Option<Timer<A>>>,
    work: work::Work<A>,
    pub(super) gallery: Gallery,
    /// The terminal, once one is connected.
    host: Option<Box<run::Host>>,
    /// Declared after `host`: it may wait for a tool, and the terminal is given back first.
    clipboard: clipboard::Clipboard,
    /// `None` until the first notice.
    notifier: Option<notice::Notify>,
    /// Runs external programs in place of the `Ui`.
    runner: Option<run::Runner>,
    quitting: bool,
    /// Whether [`Ui::run`] wakes every 250 ms to ask the widgets on screen that have a
    /// [`Widget::watch`], for values that another thread changes without a word.
    pub live_poll: bool,
    /// Frames a second, where no screen says it.
    frame_rate: f64,
    follows_screen: bool,
    /// A change the writer had no room for yet: it goes with a later frame.
    unsent: bool,
    settle_at: Option<Duration>,

    // kept for their capacity
    stack: Vec<u32>,
    changed_nodes: Vec<NodeId>,
    moved: Vec<(u32, Rect)>,
    /// What the next layout has to blank.
    vacated: Vec<Rect>,
    /// Mounted and not yet laid out for the first time.
    unseen: Vec<u32>,
}

struct Measure<'a, A: App> {
    store: &'a mut Store<A>,
    node_slots: &'a [u32],
    app: &'a A,
    now: Duration,
}

impl<A: App> Content for Measure<'_, A> {
    fn natural(&mut self, node: NodeId, available: Size) -> Option<Size> {
        let index = self.node_slots[node.index()];
        let mut widget = self.store.slots[index as usize].widget.take()?;
        let view = View {
            app: self.app,
            store: self.store,
            slot: index,
            now: self.now,
            intact: false,
            watches: true.into(),
        };
        let size = widget.measure(&view, available);
        self.store.slots[index as usize].widget = Some(widget);
        (size != Size::default()).then_some(size)
    }
}

/// The smallest rect around two.
fn around(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    let w = a.right().max(b.right()).saturating_sub(x);
    let h = a.bottom().max(b.bottom()).saturating_sub(y);
    Rect::new(x, y, w, h)
}

/// Whether the two overlap. One with no cells still does what it lies strictly inside: what
/// surrounds a widget that had none is painted again as it grows or goes.
fn overlaps(a: Rect, b: Rect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

/// Adds what of `rect` is on a screen of `size` to the rects to blank, growing the last one
/// where the two make one rect.
fn vacate(vacated: &mut Vec<Rect>, rect: Rect, size: Size) {
    // there is nothing to blank off the screen, and a long list is mostly off it
    let screen = Rect::new(0, 0, size.w, size.h);
    // the default is a widget that was nowhere yet
    if rect == Rect::default() || !overlaps(screen, rect) {
        return;
    }
    let rect = if rect.is_empty() { rect } else { rect.intersect(screen) };
    if let Some(last) = vacated.last_mut() {
        let both = around(*last, rect);
        let column = last.x == rect.x && last.w == rect.w;
        let row = last.y == rect.y && last.h == rect.h;
        let touch = column && rect.y <= last.bottom() && last.y <= rect.bottom()
            || row && rect.x <= last.right() && last.x <= rect.right();
        if touch || both == *last {
            *last = both;
            return;
        }
    }
    vacated.push(rect);
}

impl<A: App> Ui<A> {
    /// An empty screen of `width` × `height` cells.
    pub fn new(width: i32, height: i32) -> Self {
        // as `resize` does: there is no screen of no cells
        let (width, height) = (width.max(1), height.max(1));
        static TAG: AtomicU32 = AtomicU32::new(0);
        Self {
            store: Store {
                tag: TAG.fetch_add(1, Ordering::Relaxed),
                slots: Vec::new(),
                theme: Theme::default(),
                ground: None,
                focus: None,
                hovered: None,
                pressed: None,
                flashing: Vec::new(),
                keys: KeyboardState::new(),
                drag: None,
                looks: Looks::default(),
                pointer: None,
                drawers: Vec::new(),
                held_from: None,
                overlays_at_top: false,
                original_look: false,
                shaped: false,
                acts: 0,
                sharp: None,
                room: usize::MAX,
                texts: false,
                masks: None,
                toasts: toast::Toasts::default(),
            },
            layout: Layout::new(),
            node_slots: Vec::new(),
            free: Vec::new(),
            root: NONE,
            said: VecDeque::new(),
            tasks: VecDeque::new(),
            buried: HashMap::new(),
            quiet: 0,
            running: 0,
            order: Vec::new(),
            dirty: Vec::new(),
            watchers: Vec::new(),
            previews: Vec::new(),
            tree_changed: false,
            updates: 0,
            ask_again: false,
            needs_layout: false,
            fitting: Vec::new(),
            size: Size::new(width, height),
            tab_cycles: true,
            keyboard: held::Protocol::default(),
            mouse: mouse::Mouse::default(),
            overlays: overlay::Overlays::default(),
            rest: rest::Rest::default(),
            dragging: false,
            clipboard: clipboard::Clipboard::default(),
            notifier: None,
            modes: Vec::new(),
            paste_into_inputs: false,
            shift_mouse: false,
            pointer_shape: None,
            pointer_shapes: true,
            drops: Default::default(),
            let_go: None,
            drag_serial: 0,
            drag_scroll: drag::AutoScroll::default(),
            resized: false,
            hardware_scroll_set: false,
            base: CellBuffer::new(width, height),
            shapes: shapes::Gathered::default(),
            renderer: Renderer::new(width, height),
            epoch: 0,
            pass: 0,
            timers: Scheduler::new(Clock::default()),
            spare: Some(Scheduler::new(Clock::default())),
            listed: Vec::new(),
            work: work::Work::default(),
            gallery: Gallery::default(),
            host: None,
            runner: None,
            quitting: false,
            live_poll: true,
            frame_rate: FRAME_RATE,
            follows_screen: true,
            unsent: false,
            settle_at: None,
            stack: Vec::new(),
            changed_nodes: Vec::new(),
            moved: Vec::new(),
            vacated: Vec::new(),
            unseen: Vec::new(),
        }
    }

    // ---- the tree ----------------------------------------------------------------------

    /// Makes `widget` the one that fills the screen, in place of the one before.
    pub fn root<M, P: Place<A, M>>(&mut self, widget: P) -> Id<P::Widget> {
        if self.root != NONE {
            self.remove(self.store.id(self.root));
        }
        let index = self.insert(widget.node());
        self.root = index;
        self.mount(index);
        self.store.id(index).cast()
    }

    /// Adds `widget` as the last child of `parent`. With a stale `parent` the widget is
    /// dropped and the id answered is stale too.
    pub fn add<M, P: Place<A, M>>(
        &mut self,
        parent: impl Into<WidgetId>,
        widget: P,
    ) -> Id<P::Widget> {
        let Some(parent) = self.store.find(parent.into()) else {
            return WidgetId { ui: self.store.tag, index: NONE, generation: 0 }.cast();
        };
        let index = self.insert(widget.node());
        self.link(parent, index as usize);
        self.store.id(index).cast()
    }

    fn insert<W: Widget<A>>(&mut self, node: Node<W>) -> u32 {
        let layout = self.layout.add(node.style);
        let widget: Box<dyn Erased<A>> = Box::new(node.widget);
        let index = match self.free.pop() {
            Some(index) => {
                let slot = &mut self.store.slots[index as usize];
                slot.widget = Some(widget);
                slot.flags = LIVE | DIRTY;
                slot.node = layout;
                slot.resizable = Resizable::No;
                slot.shapes.clear();
                slot.windows.clear();
                index
            }
            None => {
                let index = u32::try_from(self.store.slots.len()).expect("under 4 billion widgets");
                self.store.slots.push(Slot {
                    widget: Some(widget),
                    connect: None,
                    children: Vec::new(),
                    parent: NONE,
                    generation: 0,
                    resizable: Resizable::No,
                    flags: LIVE | DIRTY,
                    pos: NONE,
                    node: layout,
                    rect: Rect::default(),
                    watched: None,
                    painted: (Rect::default(), 0),
                    pass: 0,
                    limit: Rect::default(),
                    off: false,
                    painted_times: 0,
                    failed: false,
                    shapes: Vec::new(),
                    windows: Vec::new(),
                    behind: None,
                    left: None,
                    memory: None,
                });
                index
            }
        };
        if self.node_slots.len() <= layout.index() {
            self.node_slots.resize(layout.index() + 1, NONE);
        }
        self.node_slots[layout.index()] = index;
        index
    }

    fn link(&mut self, parent: usize, child: usize) {
        self.layout.append(self.store.slots[parent].node, self.store.slots[child].node);
        self.store.slots[parent].children.push(child as u32);
        self.store.slots[child].parent = parent as u32;
        if self.store.slots[parent].flags & MOUNTED != 0 {
            self.mount(child as u32);
        }
    }

    /// Puts a subtree on screen: every widget of it hears of it and paints from nothing.
    fn mount(&mut self, top: u32) {
        if !self.overlays.hidden.is_empty() {
            let id = self.store.id(top);
            self.overlays.hidden.retain(|h| h.0 != id);
        }
        self.stack.clear();
        self.stack.push(top);
        while let Some(index) = self.stack.pop() {
            let id = self.store.id(index);
            let slot = &mut self.store.slots[index as usize];
            slot.flags = slot.flags & !HELD | MOUNTED | DIRTY;
            if slot.flags & SEEN == 0 {
                self.unseen.push(index);
            }
            self.stack.extend(slot.children.iter().rev());
            self.tasks.push_back(Task::Mounted(id, self.quiet > 0));
        }
        self.tree_changed = true;
        self.needs_layout = true;
    }

    /// Takes a mounted subtree off the screen: its cells are blanked, and its widgets hear of
    /// it, children first.
    fn unmount(&mut self, top: usize) {
        if self.store.slots[top].flags & MOUNTED == 0 {
            return;
        }
        let quiet = self.quiet > 0;
        let cover = self.store.slots[top].rect;
        // an overlay's cells are its own: taking its layer away uncovers what is below
        let layer = self.drop_layer(top as u32);
        if layer.is_none() {
            vacate(&mut self.vacated, cover, self.size);
        }
        let mut leaving = Vec::new();
        let mut unfocused = false;
        self.stack.clear();
        self.stack.push(top as u32);
        while let Some(index) = self.stack.pop() {
            // not those `remove_all` freed: a task queued for one would reach whoever gets its
            // place next
            let listed = &self.store.slots[index as usize].children;
            self.stack.extend(listed.iter().filter(|&&child| self.store.holds(index, child)));
            let slot = &mut self.store.slots[index as usize];
            slot.flags &= !MOUNTED;
            slot.pos = NONE;
            if layer.is_none() && slot.rect.intersect(cover) != slot.rect {
                vacate(&mut self.vacated, slot.rect, self.size);
            }
            let id = self.store.id(index);
            unfocused |= self.store.focus == Some(id);
            // nor may a gesture go on into it
            self.store.hovered.take_if(|held| *held == id);
            self.store.pressed.take_if(|held| *held == id);
            self.mouse.resizing.take_if(|resize| resize.id == id);
            self.drag_scroll.forget(id);
            if let Some(drag) = &mut self.store.drag {
                drag.forget(id);
            }
            leaving.push(id);
        }
        // `leaving` has parents first
        self.tasks.extend(leaving.into_iter().rev().map(|id| Task::Detached(id, quiet)));
        self.tree_changed = true;
        self.needs_layout = true;
        // What it opened closes first, and hands the keyboard back first: the latest to have
        // had it wins. While it is still taken here, none of them does.
        self.close_orphans(Some(top as u32));
        // keys must not go on into a widget that is off the screen
        if unfocused {
            self.blur();
        }
        if let Some(before) = layer {
            self.give_focus_back(before);
        }
    }

    /// Blanks what was vacated and repaints whatever stays there.
    fn erase(&mut self) {
        if self.vacated.is_empty() {
            return;
        }
        self.epoch += 1;
        let mut bounds = self.vacated[0];
        for &rect in &self.vacated {
            self.base.fill_rect(rect, Cell::EMPTY);
            bounds = around(bounds, rect);
        }
        for index in 0..self.store.slots.len() {
            let slot = &self.store.slots[index];
            if slot.flags & (MOUNTED | DIRTY) != MOUNTED {
                continue;
            }
            if overlaps(slot.rect, bounds) && self.vacated.iter().any(|&r| overlaps(slot.rect, r)) {
                self.mark(index);
            }
        }
        self.vacated.clear();
    }

    /// Destroys a widget and everything under it.
    pub fn remove(&mut self, id: impl Into<WidgetId>) {
        let Some(index) = self.store.find(id.into()) else { return };
        self.destroy(index, None);
        self.forget_removed();
    }

    /// [`Ui::remove`] for each of `ids` in turn, with the same said by everyone in the same
    /// order, in a time that grows with their number and not with its square: a parent's
    /// list of children is closed up once, at the end.
    pub fn remove_all(&mut self, ids: impl IntoIterator<Item = impl Into<WidgetId>>) {
        let mut thinned = Vec::new();
        let mut any = false;
        for id in ids {
            if let Some(index) = self.store.find(id.into()) {
                self.destroy(index, Some(&mut thinned));
                any = true;
            }
        }
        // ending the timers of the gone reorders those of one time
        if !any {
            return;
        }
        thinned.sort_unstable();
        thinned.dedup();
        for parent in thinned {
            // one that went itself has no list left
            if self.store.slots[parent as usize].flags & LIVE != 0 {
                let mut children = std::mem::take(&mut self.store.slots[parent as usize].children);
                children.retain(|&child| self.store.holds(parent, child));
                self.store.slots[parent as usize].children = children;
                self.layout.sweep(self.store.slots[parent as usize].node);
            }
        }
        self.forget_removed();
    }

    /// Ends what was started for widgets that are gone.
    fn forget_removed(&mut self) {
        self.forget_timers();
        self.work.forget(&self.store);
    }

    /// With `thinned`, the parent keeps the widget in its list and is noted there instead.
    fn destroy(&mut self, index: usize, thinned: Option<&mut Vec<u32>>) {
        let parent = self.store.slots[index].parent;
        // what a closing overlay says still finds who opened it
        let owner = self.opener(index);
        self.unmount(index);
        let node = self.store.slots[index].node;
        match thinned {
            Some(thinned) if self.store.slots[index].parent != NONE => {
                thinned.push(self.store.slots[index].parent);
                self.store.slots[index].parent = NONE;
                self.layout.remove_unswept(node);
            }
            _ => {
                self.unlink(index);
                self.layout.remove(node);
            }
        }
        if self.root == index as u32 {
            self.root = NONE;
        }
        let parent = (parent != NONE).then(|| self.store.id(parent)).or(owner);
        let mut doomed = vec![(index as u32, parent)];
        while let Some((index, parent)) = doomed.pop() {
            let id = self.store.id(index);
            let mut children = std::mem::take(&mut self.store.slots[index as usize].children);
            let held = children.drain(..).filter(|&child| self.store.holds(index, child));
            doomed.extend(held.map(|child| (child, Some(id))));
            let slot = &mut self.store.slots[index as usize];
            slot.children = children;
            self.rest.forget(id);
            self.overlays.hidden.retain(|h| h.0 != id);
            let widget = slot.widget.take();
            let connect = slot.connect.take();
            self.buried.insert(id, Buried { widget, connect, parent });
            slot.flags = 0;
            slot.parent = NONE;
            slot.pos = NONE;
            slot.rect = Rect::default();
            slot.watched = None;
            slot.painted_times = 0;
            slot.failed = false;
            // the next widget here is another one
            (slot.behind, slot.left, slot.memory) = (None, None, None);
            // a slot whose generation would start over is never used again
            if slot.generation < u32::MAX {
                slot.generation += 1;
                self.free.push(index);
            }
        }
        // an opener that was off the screen leaves what it had opened
        self.close_orphans(None);
    }

    fn unlink(&mut self, index: usize) {
        let parent = self.store.slots[index].parent;
        if parent != NONE {
            let children = &mut self.store.slots[parent as usize].children;
            take_out(children, index as u32);
            self.store.slots[index].parent = NONE;
            self.layout.detach(self.store.slots[index].node);
        }
    }

    /// Takes a widget out of the tree and keeps it, to [`Ui::attach`] again.
    pub fn detach(&mut self, id: impl Into<WidgetId>) {
        let Some(index) = self.store.find(id.into()) else { return };
        // an overlay is kept as one, and stays its opener's
        if self.overlays.layer_of(index as u32).is_some() {
            let kept = (self.store.id(index as u32), self.overlays.owner_of(index as u32));
            self.overlays.hidden.push(kept);
        }
        self.unmount(index);
        self.unlink(index);
        if self.root == index as u32 {
            self.root = NONE;
        }
    }

    /// Makes `id` the last child of `parent`; an overlay is one no longer then. Nothing
    /// happens when `parent` is `id` or lies under it, as its child or as what it, or a widget
    /// under it, opened.
    pub fn attach(&mut self, parent: impl Into<WidgetId>, id: impl Into<WidgetId>) {
        let Some((parent, index)) = self.pair(parent.into(), id.into()) else { return };
        self.unmount(index);
        self.unlink(index);
        if self.root == index as u32 {
            self.root = NONE;
        }
        // nor is a hidden one an overlay once it has a parent
        if !self.overlays.hidden.is_empty() {
            let id = self.store.id(index as u32);
            self.overlays.hidden.retain(|h| h.0 != id);
        }
        self.link(parent, index);
    }

    /// [`Ui::attach`] for a widget that stays on screen: it hears of nothing, and only
    /// moves. An overlay leaves its layer, so it does hear of it.
    pub fn reparent(&mut self, id: impl Into<WidgetId>, parent: impl Into<WidgetId>) {
        let Some((parent, index)) = self.pair(parent.into(), id.into()) else { return };
        let mounted = |i: usize| self.store.slots[i].flags & MOUNTED != 0;
        let layer = self.overlays.layer_of(index as u32).is_some();
        if !mounted(index) || !mounted(parent) || index as u32 == self.root || layer {
            self.attach(self.store.id(parent as u32), self.store.id(index as u32));
            return;
        }
        self.unlink(index);
        self.layout.append(self.store.slots[parent].node, self.store.slots[index].node);
        self.store.slots[parent].children.push(index as u32);
        self.store.slots[index].parent = parent as u32;
        self.tree_changed = true;
        self.needs_layout = true;
        // it paints over what is there now, whether or not its rect changes
        self.mark(index);
        self.store.slots[index].flags &= !HELD;
    }

    /// Both slots, unless `child` is `parent` or above it. Above a widget is its parent, or
    /// for an overlay its opener: that chain must stay free of loops, for whatever walks it,
    /// and for a widget that leaves and takes what it opened with it.
    fn pair(&self, parent: WidgetId, child: WidgetId) -> Option<(usize, usize)> {
        let (parent, child) = (self.store.find(parent)?, self.store.find(child)?);
        let mut above = Some(parent);
        while let Some(at) = above {
            if at == child {
                return None;
            }
            above = match self.store.slots[at].parent {
                NONE => self.opener(at).and_then(|id| self.store.find(id)),
                up => Some(up as usize),
            };
        }
        Some((parent, child))
    }

    /// Who opened the overlay in this slot, shown or hidden.
    fn opener(&self, index: usize) -> Option<WidgetId> {
        let shown = self.overlays.owner_of(index as u32);
        shown.or_else(|| {
            let id = self.store.id(index as u32);
            self.overlays.hidden.iter().find(|h| h.0 == id).and_then(|h| h.1)
        })
    }

    // ---- reading and changing widgets --------------------------------------------------

    /// The widget, to read. `None` for a stale id, another type, or the widget running.
    pub fn get<W: Widget<A>>(&self, id: Id<W>) -> Option<&W> {
        self.store.get(id)
    }

    /// The widget, to change: it is painted again.
    pub fn get_mut<W: Widget<A>>(&mut self, id: Id<W>) -> Option<&mut W> {
        let index = self.store.find(id.raw)?;
        self.mark(index);
        self.layout.content_changed(self.store.slots[index].node);
        let widget = self.store.slots[index].widget.as_deref_mut()?;
        (widget as &mut dyn Any).downcast_mut()
    }

    /// Calls a widget's own methods with what a handler has; it is painted again.
    pub fn with<W: Widget<A>, R>(
        &mut self,
        app: &mut A,
        id: Id<W>,
        f: impl FnOnce(&mut W, &mut Cx<'_, A, W::Event>) -> R,
    ) -> Option<R> {
        self.get(id)?;
        let index = self.store.find(id.raw)?;
        self.mark(index);
        let answer = self.call(id.raw, |widget, ui| {
            let widget = (widget as &mut dyn Any).downcast_mut::<W>()?;
            Some(f(widget, &mut Cx::new(app, ui, id.raw)))
        });
        self.settle(app);
        answer.flatten()
    }

    /// Puts a question to a widget; `true` when it answered.
    pub fn ask(&mut self, app: &mut A, id: impl Into<WidgetId>, question: &mut dyn Any) -> bool {
        let id = id.into();
        if self.store.find(id).is_none() {
            return false;
        }
        let answered = self.call(id, |w, ui| w.asked(app, ui, id, question));
        self.settle(app);
        answered.unwrap_or(false)
    }

    /// Hands what `id` says, when no widget above takes it, to `update` as the message `f`
    /// makes of it.
    pub fn on<W: Widget<A>>(
        &mut self,
        id: Id<W>,
        mut f: impl FnMut(W::Event) -> Option<A::Msg> + 'static,
    ) {
        let Some(index) = self.store.find(id.raw) else { return };
        self.store.slots[index].connect =
            Some(Box::new(move |event| f(*event.downcast::<W::Event>().ok()?)));
    }

    /// Has `id` see every key first, as [`BarAsk::Key`], for as long as it is on screen.
    pub(crate) fn preview_keys(&mut self, id: WidgetId) {
        let store = &self.store;
        self.previews.retain(|&p| p != id && store.find(p).is_some());
        self.previews.push(id);
    }

    /// Drops what is said while `f` runs.
    pub fn quietly<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        self.quiet += 1;
        let answer = f(self);
        self.quiet -= 1;
        answer
    }

    pub fn parent(&self, id: impl Into<WidgetId>) -> Option<WidgetId> {
        let parent = self.store.slots[self.store.find(id.into())?].parent;
        (parent != NONE).then(|| self.store.id(parent))
    }

    pub fn children(&self, id: impl Into<WidgetId>) -> impl Iterator<Item = WidgetId> {
        let children = self.store.find(id.into()).map(|i| &self.store.slots[i].children);
        children.into_iter().flatten().map(|&child| self.store.id(child))
    }

    /// Where layout put the widget, as of the last frame; empty for a stale id.
    pub fn rect(&self, id: impl Into<WidgetId>) -> Rect {
        self.store.find(id.into()).map_or(Rect::default(), |i| self.store.slots[i].rect)
    }

    pub(crate) fn rect_of(&self, id: WidgetId) -> Rect {
        self.rect(id)
    }

    /// How often the widget has been painted.
    pub fn paint_count(&self, id: impl Into<WidgetId>) -> u64 {
        self.store.find(id.into()).map_or(0, |i| self.store.slots[i].painted_times)
    }

    /// Whether any cell of `id` is where it may paint, as of the frame being painted: for
    /// [`Widget::prepare`] to ask.
    pub(crate) fn on_screen(&mut self, id: WidgetId) -> bool {
        let Some(index) = self.store.find(id) else { return false };
        let (limit, _) = self.surroundings(index as u32);
        !self.store.slots[index].rect.intersect(limit).is_empty()
    }

    /// Paints the widget again in the next frame.
    pub fn invalidate(&mut self, id: impl Into<WidgetId>) {
        if let Some(index) = self.store.find(id.into()) {
            self.mark(index);
        }
    }

    /// Paints everything again, and nothing may keep what it painted before.
    pub fn invalidate_all(&mut self) {
        self.epoch += 1;
        for at in 0..self.order.len() {
            self.mark(self.order[at] as usize);
        }
    }

    pub(super) fn now(&self) -> Duration {
        self.timers.clock.now()
    }

    /// Paints all of the widget again, whatever it could keep.
    pub(super) fn repaint_whole(&mut self, id: WidgetId) {
        if let Some(index) = self.store.find(id) {
            self.store.slots[index].flags &= !HELD;
            self.mark(index);
        }
    }

    fn mark(&mut self, index: usize) {
        let slot = &mut self.store.slots[index];
        slot.flags |= DIRTY;
        if slot.pos != NONE {
            self.dirty[slot.pos as usize / 64] |= 1 << (slot.pos % 64);
        }
    }

    // ---- settings ----------------------------------------------------------------------

    pub fn style(&self, id: impl Into<WidgetId>) -> Option<&Style> {
        let index = self.store.find(id.into())?;
        Some(self.layout.style(self.store.slots[index].node))
    }

    /// The widget's layout style, to change; the next frame lays out again.
    pub fn style_mut(&mut self, id: impl Into<WidgetId>) -> Option<&mut Style> {
        let index = self.store.find(id.into())?;
        self.needs_layout = true;
        Some(self.layout.style_mut(self.store.slots[index].node))
    }

    /// Hides a widget, giving up its room, or shows it again.
    pub fn set_collapsed(&mut self, id: impl Into<WidgetId>, collapsed: bool) {
        let id = id.into();
        if self.style(id).is_some_and(|s| s.collapsed != collapsed)
            && let Some(style) = self.style_mut(id)
        {
            style.collapsed = collapsed;
            if let Some(parent) = self.parent(id) {
                self.fit_later(parent);
            }
        }
    }

    /// A disabled widget, and all under it, is painted dim.
    pub fn set_enabled(&mut self, id: impl Into<WidgetId>, enabled: bool) {
        let Some(index) = self.store.find(id.into()) else { return };
        if (self.store.slots[index].flags & DISABLED == 0) == enabled {
            return;
        }
        self.store.slots[index].flags ^= DISABLED;
        if !enabled && self.focused().is_some_and(|id| !self.enabled(id)) {
            self.blur();
        }
        self.stack.clear();
        self.stack.push(index as u32);
        while let Some(index) = self.stack.pop() {
            self.stack.extend(&self.store.slots[index as usize].children);
            self.mark(index as usize);
        }
    }

    /// Whether neither the widget nor one above it is disabled.
    pub fn enabled(&self, id: impl Into<WidgetId>) -> bool {
        let Some(index) = self.store.find(id.into()) else { return false };
        let mut at = index as u32;
        while at != NONE {
            let slot = &self.store.slots[at as usize];
            if slot.flags & DISABLED != 0 {
                return false;
            }
            at = slot.parent;
        }
        true
    }

    /// Set for a widget whose cells stay as they are when its parent paints: the parent paints
    /// around it, and it is painted again on its own account only.
    pub fn set_survives_repaint(&mut self, id: impl Into<WidgetId>, survives: bool) {
        if let Some(index) = self.store.find(id.into()) {
            let flags = &mut self.store.slots[index].flags;
            *flags = *flags & !SURVIVES | if survives { SURVIVES } else { 0 };
        }
    }

    /// Blanks `rect`, cells of the widget `id` that it is about to leave, and has whatever
    /// lies there painted again in the next frame: for a part of a widget that moves over
    /// ground it does not paint itself.
    pub(crate) fn vacate(&mut self, id: WidgetId, rect: Rect) {
        match self.layer_holding(id) {
            None => vacate(&mut self.vacated, rect, self.size),
            Some(layer) => {
                self.overlays.buf_mut(layer).fill_rect(rect, Cell::EMPTY);
                self.mark(self.overlays.root(layer) as usize);
            }
        }
        self.needs_layout = true;
    }

    /// Lays out again in the next frame: for content that now measures differently.
    pub fn request_layout(&mut self) {
        self.layout.all_content_changed();
        self.needs_layout = true;
    }

    pub fn theme(&self) -> &Theme {
        &self.store.theme
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.store.theme = theme;
        self.layout.all_content_changed();
        // a shadow reaches rows that no widget paints
        self.overlays.lay_again();
        // shapes read what lies behind them off the cells, where the old colours would stay
        if self.store.ground.is_some() || self.store.shaped {
            self.lay_ground_again();
        } else {
            self.invalidate_all();
        }
    }

    /// Stands the page on this colour of the theme: every cell a widget leaves on the terminal's
    /// own background gets it, so that a light theme can be read on a dark terminal. Overlays
    /// have grounds of their own. `None`, the default, leaves the terminal's.
    pub fn set_ground(&mut self, role: Option<ThemeRole>) {
        self.store.ground = role;
        self.lay_ground_again();
    }

    /// A cell no widget paints again would keep the ground it was last given.
    pub(super) fn lay_ground_again(&mut self) {
        self.base.clear();
        for slot in &mut self.store.slots {
            slot.shapes.clear();
            // what was found has the old colours, in it and behind it
            (slot.memory, slot.left) = (None, None);
        }
        self.shapes.changed = true;
        self.overlays.lay_again();
        self.invalidate_all();
    }

    pub fn size(&self) -> Size {
        self.size
    }

    /// Lets the terminal scroll what a widget says has moved, where it is as wide as the
    /// screen. It is on by itself for a terminal known to do that cleanly; this overrides it.
    pub fn set_hardware_scroll(&mut self, on: bool) {
        self.hardware_scroll_set = true;
        self.renderer.hardware_scroll = on;
    }

    /// Whether the terminal is told the shape the pointer should have over what it is on
    /// ([`Widget::pointer_shape`](super::Widget::pointer_shape)). On unless turned off.
    pub fn set_pointer_shapes(&mut self, on: bool) {
        self.pointer_shapes = on;
    }

    /// How many frames a second follow one another while something moves: 60 for `None`, and for
    /// what is no rate. It counts from the next frame on, and only where the terminal doesn't
    /// say how often its screen shows one, or [`Ui::follow_screen`] is off.
    pub fn set_frame_rate(&mut self, rate: Option<f64>) {
        let rate = rate.filter(|rate| *rate > 0.0 && rate.is_finite());
        self.frame_rate = rate.unwrap_or(FRAME_RATE);
        if let Some(pacer) = self.host.as_mut().and_then(|host| host.pacer.as_mut()) {
            pacer.set_target(self.frame_rate);
        }
    }

    /// Whether frames follow the refreshes of the screen the terminal is on, where it says when
    /// they are; they do unless this says no. That goes before a rate of the app's own.
    pub fn follow_screen(&mut self, follow: bool) {
        self.follows_screen = follow;
    }

    /// The terminal's size, which the next frame takes on. Below one cell counts as one.
    pub fn resize(&mut self, width: i32, height: i32) {
        let size = Size::new(width.max(1), height.max(1));
        if size != self.size {
            self.close_pointer_menus();
            // the ground of the page is as large as the screen
            self.shapes.changed = true;
        }
        self.size = size;
        // also for the size it has: the terminal may have lost cells on the way there
        self.resized = true;
    }

    /// The clock frames are timed by: a test sets a virtual one.
    pub fn set_clock(&mut self, clock: Clock) {
        self.timers.clock = clock;
        if let Some(host) = &mut self.host {
            host.set_clock(clock);
        }
    }

    pub fn clock_mut(&mut self) -> &mut Clock {
        &mut self.timers.clock
    }

    // ---- what widgets say --------------------------------------------------------------

    pub(crate) fn say(&mut self, from: WidgetId, event: Box<dyn Any>) {
        if self.quiet == 0 {
            self.said.push_back((from, event));
        }
    }

    /// Runs `f` with the widget taken out of its slot, so it can use the whole `Ui`.
    fn call<R>(
        &mut self,
        id: WidgetId,
        f: impl FnOnce(&mut dyn Erased<A>, &mut Self) -> R,
    ) -> Option<R> {
        let mut widget = match self.store.find(id) {
            Some(index) => {
                self.layout.content_changed(self.store.slots[index].node);
                self.store.slots[index].widget.take()?
            }
            None => self.buried.get_mut(&id)?.widget.take()?,
        };
        self.running += 1;
        let answer = f(&mut *widget, self);
        self.running -= 1;
        self.put_back(id, widget);
        Some(answer)
    }

    fn put_back(&mut self, id: WidgetId, widget: Box<dyn Erased<A>>) {
        if let Some(index) = self.store.find(id) {
            self.store.slots[index].widget = Some(widget);
        } else if let Some(buried) = self.buried.get_mut(&id) {
            // it was removed while it ran
            buried.widget = Some(widget);
        }
    }

    /// Delivers what is waiting, unless a widget or an update is running: then whoever called
    /// that does.
    fn settle(&mut self, app: &mut A) {
        if self.running > 0 {
            return;
        }
        loop {
            if let Some(task) = self.tasks.pop_front() {
                self.run_task(app, task);
            } else if let Some((from, event)) = self.said.pop_front() {
                self.deliver(app, from, event);
            } else if let Some(id) = self.let_go.take() {
                if self.focused() == Some(id) {
                    self.set_focus(None);
                }
            } else {
                break;
            }
        }
        // clearing costs by the room kept, which a large removal leaves behind
        if !self.buried.is_empty() {
            self.buried.clear();
            // one removed before its first frame has only now heard it was mounted, and may
            // have started something
            self.forget_removed();
        }
    }

    /// Hands `message` to the app once everything already waiting has been delivered.
    pub(crate) fn hand_on(&mut self, message: A::Msg) {
        self.tasks.push_back(Task::Update(message));
    }

    fn run_task(&mut self, app: &mut A, task: Task<A::Msg>) {
        match task {
            Task::Mounted(id, quiet) => {
                self.quiet += u32::from(quiet);
                self.call(id, |w, ui| w.mounted(app, ui, id));
                self.quiet -= u32::from(quiet);
            }
            Task::Detached(id, quiet) => {
                self.quiet += u32::from(quiet);
                self.call(id, |w, ui| w.detached(app, ui, id));
                self.quiet -= u32::from(quiet);
            }
            Task::Resized(id, from, to) => {
                self.call(id, |w, ui| w.resized(app, ui, id, from, to));
            }
            Task::DescendantFocused(id, focused) => {
                self.call(id, |w, ui| w.descendant_focused(app, ui, id, focused));
            }
            Task::FocusChanged(to) => self.with_app(app, |app, ui| app.focus_changed(ui, to)),
            // not `ask`, which would settle from inside the settling
            Task::FocusHeld(id) => {
                self.call(id, |w, ui| w.asked(app, ui, id, &mut FocusHeld));
            }
            Task::DragStarted => {
                self.resolve_drag(app);
                self.ask_for_drag();
            }
            Task::DragCancel(drag) => self.end_drag(app, *drag, DropEffect::None),
            Task::Update(message) => {
                self.running += 1;
                app.update(self, message);
                self.running -= 1;
            }
            Task::KeyRelease(key) => self.hand_out_release(app, &key),
        }
    }

    /// The widget above, whether or not either of the two is still here.
    fn above(&self, id: WidgetId) -> Option<WidgetId> {
        if self.store.find(id).is_some() {
            let index = self.store.find(id)?;
            return self.parent(id).or_else(|| self.overlays.owner_of(index as u32));
        }
        self.buried.get(&id)?.parent
    }

    fn connection(&mut self, id: WidgetId) -> Option<&mut Option<Connect<A::Msg>>> {
        match self.store.find(id) {
            Some(index) => Some(&mut self.store.slots[index].connect),
            None => self.buried.get_mut(&id).map(|b| &mut b.connect),
        }
    }

    /// Parents first, nearest first; then whoever connected.
    fn deliver(&mut self, app: &mut A, from: WidgetId, event: Box<dyn Any>) {
        let mut at = self.above(from);
        while let Some(id) = at {
            if self.call(id, |w, ui| w.child(app, ui, id, from, &*event)) == Some(true) {
                return;
            }
            at = self.above(id);
        }
        let Some(mut connect) = self.connection(from).and_then(Option::take) else { return };
        let message = connect(event);
        if let Some(slot) = self.connection(from) {
            slot.get_or_insert(connect);
        }
        if let Some(message) = message {
            self.update(app, message);
        }
    }

    // ---- frames ------------------------------------------------------------------------

    /// The cells as the last frame left them.
    pub fn screen(&self) -> &CellBuffer {
        self.overlays.shown().unwrap_or(&self.base)
    }

    /// Brings the screen up to date and appends to `out` what the terminal has to be sent:
    /// nothing when nothing changed.
    pub fn frame(&mut self, app: &mut A, out: &mut Vec<u8>) -> RenderResult {
        self.settle(app);
        self.deliver_posted(app);
        // what a handler asked of the terminal goes between two frames, never inside one
        out.append(&mut self.clipboard.control);
        self.compose(app, out)
    }

    /// The rest of a frame, after what came from outside has been handled.
    fn compose(&mut self, app: &mut A, out: &mut Vec<u8>) -> RenderResult {
        let now = self.timers.clock.now();
        let due = self.settle_at.is_some_and(|at| now >= at);
        let held = !due && self.host.as_ref().is_some_and(|host| host.holds_back(now));
        if !held && std::mem::take(&mut self.resized) {
            // every cell starts over: keeping what overlaps would keep what widgets on their
            // way had painted over each other
            self.take_size();
            self.settle_at = Some(now + RESIZE_SETTLE);
        }
        let settled = self.settle_at.is_some_and(|at| now >= at);
        if settled {
            self.settle_at = None;
        }
        self.tick_timers(app);
        self.drag_scroll_due(app);
        self.follow_pictures();
        self.deliver_pictures(app);
        self.follow_shapes();
        self.rest_due(app);
        self.overlays.tick(self.timers.clock.now());
        self.gallery.tidy(now);
        if held {
            self.settle(app);
            // whatever this turn did may show in a watch
            self.ask_again = !self.watchers.is_empty();
            return RenderResult::default();
        }
        if self.tree_changed {
            self.rebuild_order();
        }
        self.ask_again = false;
        // after the order, so that a widget new in this frame is asked in it
        self.check_watches(app);
        let laid_out = self.place(app);
        self.fit(app);
        let painted = self.paint(app);
        self.ask_for_pictures();
        let mut result = RenderResult::default();
        if settled {
            self.renderer.request_clear();
        }
        let changed = std::mem::take(&mut self.overlays.changed);
        if painted || laid_out || settled || changed {
            self.compose_layers();
            self.gallery.dim(self.overlays.dimmed().map(CellBuffer::cells));
        }
        let reshaped = self.gather_shapes();
        let due = self.host.as_ref().is_some_and(|host| host.due());
        if painted || laid_out || settled || changed || reshaped || self.unsent || due {
            let cells = self.overlays.composed().unwrap_or(&mut self.base);
            let sent = match &mut self.host {
                Some(host) => host.show(&mut self.renderer, cells, &self.shapes.named, out, now),
                None => Some(self.renderer.render(cells, out, false)),
            };
            self.unsent = sent.is_none();
            result = sent.unwrap_or_default();
        }
        let updates = self.updates;
        self.settle(app);
        self.ask_again = self.updates != updates && !self.watchers.is_empty();
        result
    }

    /// Screen and renderer at the size there now is, with everything to be laid out and
    /// painted again.
    fn take_size(&mut self) {
        self.base.resize(self.size.w, self.size.h, false);
        self.renderer.resize(self.size.w, self.size.h);
        self.invalidate_all();
        self.needs_layout = true;
        self.overlays.resize(self.size);
    }

    fn check_watches(&mut self, app: &A) {
        let now = self.timers.clock.now();
        let mut kept = 0;
        for at in 0..self.watchers.len() {
            let index = self.watchers[at];
            let i = index as usize;
            // asked where it is: `watch` only reads
            let Some(widget) = self.store.slots[i].widget.as_deref() else { continue };
            let view = View {
                app,
                store: &self.store,
                slot: index,
                now,
                intact: false,
                watches: true.into(),
            };
            let value = widget.watch(&view);
            let watches = view.watches.get();
            let slot = &mut self.store.slots[i];
            if !watches {
                slot.flags |= NEVER_WATCHES;
                continue;
            }
            if slot.watched != Some(value) {
                slot.watched = Some(value);
                self.layout.content_changed(slot.node);
                self.mark(i);
            }
            self.watchers[kept] = index;
            kept += 1;
        }
        self.watchers.truncate(kept);
    }

    /// Whether a widget that is on screen has a watch.
    pub(super) fn watching(&self) -> bool {
        let screen = Rect::new(0, 0, self.size.w, self.size.h);
        self.watchers
            .iter()
            .any(|&at| !self.store.slots[at as usize].rect.intersect(screen).is_empty())
    }

    /// The paint order, the watchers and the dirty bits, from the tree as it now is.
    fn rebuild_order(&mut self) {
        self.tree_changed = false;
        self.shapes.changed = true;
        self.order.clear();
        self.watchers.clear();
        self.stack.clear();
        if self.root != NONE {
            self.stack.push(self.root);
        }
        self.order_subtree();
        // then each overlay's, bottom to top
        for layer in 0..self.overlays.len() {
            let start = self.order.len();
            self.stack.push(self.overlays.root(layer));
            self.order_subtree();
            self.overlays.set_range(layer, start, self.order.len());
        }
        self.dirty.clear();
        self.dirty.resize(self.order.len().div_ceil(64), 0);
        for (at, &index) in self.order.iter().enumerate() {
            if self.store.slots[index as usize].flags & DIRTY != 0 {
                self.dirty[at / 64] |= 1 << (at % 64);
            }
        }
    }

    /// What `stack` holds and everything under it, parents first.
    fn order_subtree(&mut self) {
        while let Some(index) = self.stack.pop() {
            let at = self.order.len();
            let slot = &mut self.store.slots[index as usize];
            slot.pos = at as u32;
            self.order.push(index);
            if slot.flags & NEVER_WATCHES == 0 {
                self.watchers.push(index);
            }
            self.stack.extend(slot.children.iter().rev());
        }
    }

    /// Gives the page and the overlays their places, where that is asked for: whether it was.
    fn place(&mut self, app: &A) -> bool {
        self.arrange_overlays(app);
        let relayout = self.overlays.take_relayout();
        if self.needs_layout {
            self.lay_out(app);
            // an overlay may stand by a widget of the page, which has only now moved
            self.arrange_overlays(app);
            if let Some(first) = self.overlays.take_relayout() {
                self.take_rects(first);
            }
            true
        } else if let Some(first) = relayout {
            // the base is where it was: a window dragged over it costs it nothing
            self.take_rects(first);
            true
        } else {
            false
        }
    }

    fn lay_out(&mut self, app: &A) {
        self.needs_layout = false;
        if self.root == NONE {
            self.base.clear();
            self.epoch += 1;
            self.vacated.clear();
        } else {
            let root = self.store.slots[self.root as usize].node;
            let now = self.timers.clock.now();
            let mut content =
                Measure { store: &mut self.store, node_slots: &self.node_slots, app, now };
            self.layout.compute(root, self.size.w, self.size.h, &mut content);
        }

        self.take_rects(0);
    }

    /// Asks `id` to size its children after the next layout, if they go by its room.
    fn fit_later(&mut self, id: WidgetId) {
        let widget = self.store.find(id).and_then(|at| self.store.slots[at].widget.as_ref());
        if widget.is_some_and(|w| w.flags().fits_children) {
            self.fitting.push(id);
        }
    }

    /// Has children sized by their parents' room, and laid out so.
    fn fit(&mut self, app: &mut A) {
        // each pass settles one more level of them; one that never settles goes on next frame
        for _ in 0..8 {
            for id in std::mem::take(&mut self.fitting) {
                self.call(id, |widget, ui| widget.fit(app, ui, id));
            }
            if !self.needs_layout {
                break;
            }
            self.place(app);
        }
    }

    /// Takes the last pass's rects to the widgets from `first` in the paint order on, and
    /// blanks what they left.
    fn take_rects(&mut self, first: usize) {
        self.moved.clear();
        self.changed_nodes.clear();
        // the page and each overlay is a tree of its own
        if first == 0 && self.root != NONE {
            let root = self.store.slots[self.root as usize].node;
            self.layout.collect_changed(root, &mut self.changed_nodes);
        }
        for layer in 0..self.overlays.len() {
            let slot = &self.store.slots[self.overlays.root(layer) as usize];
            if slot.pos as usize >= first {
                self.layout.collect_changed(slot.node, &mut self.changed_nodes);
            }
        }
        for &node in &self.changed_nodes {
            let index = self.node_slots[node.index()];
            let slot = &mut self.store.slots[index as usize];
            let from = std::mem::replace(&mut slot.rect, self.layout.rect(node));
            self.moved.push((index, from));
        }
        for at in 0..self.moved.len() {
            let (index, from) = self.moved[at];
            let to = self.store.slots[index as usize].rect;
            self.mark(index as usize);
            if from != to {
                self.fit_later(self.store.id(index));
                // it may stand over rows that glide now, or no more
                self.shapes.changed |= self.shapes.glides;
                let parent = self.store.slots[index as usize].parent;
                let above = (parent != NONE).then(|| &self.store.slots[parent as usize].widget);
                if above.and_then(|w| w.as_deref()).is_some_and(|w| w.flags().paints_by_children) {
                    self.mark(parent as usize);
                }
                match self.layer_holding(self.store.id(index)) {
                    None => vacate(&mut self.vacated, from, self.size),
                    // the layer's own cells, which all of it paints again
                    Some(layer) => {
                        self.overlays.buf_mut(layer).fill_rect(from, Cell::EMPTY);
                        self.mark(self.overlays.root(layer) as usize);
                    }
                }
                if self.store.slots[index as usize].flags & SEEN != 0 {
                    let id = self.store.id(index);
                    self.tasks.push_back(Task::Resized(id, from, to));
                }
            }
        }
        for index in self.unseen.drain(..) {
            let slot = &mut self.store.slots[index as usize];
            if slot.flags & MOUNTED != 0 {
                slot.flags |= SEEN;
            }
        }
        // cells are painted only inside a widget's rect, so blanking what was left behind
        // is enough to keep the room no widget covers blank
        self.erase();
    }

    /// Where the ancestors let the widget paint, and whether it or one of them is disabled.
    fn surroundings(&mut self, index: u32) -> (Rect, bool) {
        self.stack.clear();
        let mut at = index;
        while at != NONE && self.store.slots[at as usize].pass != self.pass {
            self.stack.push(at);
            at = self.store.slots[at as usize].parent;
        }
        while let Some(index) = self.stack.pop() {
            let slot = &self.store.slots[index as usize];
            let mut limit = Rect::new(0, 0, self.size.w, self.size.h);
            let mut off = slot.flags & DISABLED != 0;
            if slot.parent != NONE {
                let parent = &self.store.slots[slot.parent as usize];
                limit = parent.limit;
                off |= parent.off;
                if let Some(clip) = parent.widget.as_ref().and_then(|w| w.child_clip(parent.rect)) {
                    limit = limit.intersect(clip);
                }
            }
            let slot = &mut self.store.slots[index as usize];
            (slot.pass, slot.limit, slot.off) = (self.pass, limit, off);
        }
        let slot = &self.store.slots[index as usize];
        (slot.limit, slot.off)
    }

    /// Where painting starts: under an overlay that hides it the base keeps its marks, for
    /// when it shows again.
    fn first_painted(&self) -> usize {
        if self.base_blocked() { self.overlays.range(0).start } else { 0 }
    }

    /// Paints what is dirty, parents before children. `true` when anything was.
    fn paint(&mut self, app: &mut A) -> bool {
        self.pass += 1;
        let mut any = false;
        let mut from = self.first_painted();
        // one reading for the pass: it costs about as much as painting a label
        let now = self.timers.clock.now();
        while let Some(at) = next_bit(&self.dirty, from) {
            from = at + 1;
            self.dirty[at / 64] &= !(1 << (at % 64));
            let index = self.order[at];
            let slot = &self.store.slots[index as usize];
            // removed or moved since the order was made, by a widget painted before it
            if slot.pos != at as u32 || slot.flags & DIRTY == 0 {
                continue;
            }
            any |= self.paint_one(app, index, now);
        }
        any
    }

    fn paint_one(&mut self, app: &mut A, index: u32, now: Duration) -> bool {
        let id = self.store.id(index);
        let drawn = self.call(id, |widget, ui| {
            widget.prepare(app, ui, id);
            // it may have removed or detached itself just now
            let i = ui.store.find(id)?;
            if ui.store.slots[i].flags & MOUNTED == 0 {
                return None;
            }
            let (limit, off) = ui.surroundings(index);
            let slot = &ui.store.slots[i];
            let rect = slot.rect;
            let area = rect.intersect(limit);
            let intact = slot.flags & HELD != 0 && slot.painted == (area, ui.epoch);
            let clip = if slot.parent == NONE { rect } else { area };
            // where it had a shape the cells may still hold its own last paint, so what it
            // laid then says what lies behind
            let known = intact || slot.painted.0 == area;
            let layer = ui.layer_holding(id);
            let outline = layer.and_then(|layer| ui.overlays.boxed(layer));
            let cells = match layer {
                Some(layer) => {
                    ui.overlays.changed = true;
                    ui.overlays.buf_mut(layer)
                }
                None => &mut ui.base,
            };
            let before = cells.set_clip(clip);
            let ground = ui.store.ground.filter(|_| layer.is_none());
            let theme_ground = ground.map_or(Color::DEFAULT, |role| ui.store.theme.get(role));
            let popup = match layer {
                Some(_) => ui.store.theme.overlay_ground(),
                None => Color::DEFAULT,
            };
            let (terminal, glides) = (ui.shapes.terminal, ui.shapes.glides);
            let masks = ui.store.masks;
            let under = Under { terminal, theme: theme_ground, popup, glides, masks };
            let mut said = std::mem::take(&mut ui.shapes.said);
            said.clear();
            // what the drawings before this one take of the room for all of them
            let mut earlier = std::mem::take(&mut ui.shapes.earlier);
            earlier.clear();
            let pos = ui.store.slots[i].pos;
            for &drawer in &ui.store.drawers {
                let slot = &ui.store.slots[drawer as usize];
                if slot.pos < pos && slot.flags & MOUNTED != 0 && !slot.rect.is_empty() {
                    let drawings = slot.shapes.iter().filter(|s| s.kind == Kind::Drawing);
                    earlier.extend(drawings.copied());
                }
            }
            let drew_before = ui.store.drawers.contains(&index);
            let held = |slot: &Slot<A>, drawings: &Drawings| area::needed(&slot.shapes, drawings);
            let had = drew_before.then(|| held(&ui.store.slots[i], &ui.shapes.named.drawings));
            let (old, new, named, scratch) = ui.shapes.lend(&mut ui.store.slots[i].shapes);
            // an overlay with the original look lays no shapes
            let guesses = ui.store.shaped && !(layer.is_some() && ui.store.original_look);
            let flags = guesses.then(|| widget.flags()).filter(|flags| !flags.as_painted);
            let mut memory = None;
            if flags.is_some() {
                let slot = &mut ui.store.slots[i];
                memory = slot.memory.take();
                if !intact {
                    // the theme's ground goes onto the cells once the widget has painted
                    let rim = guess::rim(cells, area, theme_ground);
                    // where nothing painted since, it is the widget's own
                    let own = slot.left == Some(rim) && slot.painted.0 == area;
                    slot.behind = if own { slot.behind } else { rim.ground };
                }
            }
            let mut canvas = Canvas::new(cells, rect, clip, &ui.store.theme)
                .with_pictures(ui.gallery.brush())
                .with_scrolls(&mut said);
            if ui.store.shaped {
                let Named { drawings, texts } = named;
                let (room, earlier) = (ui.store.room, earlier.as_slice());
                let sharp = ui.store.sharp.map(|row| Sharp { drawings, row, room, earlier });
                canvas = canvas.with_shapes(new, known.then_some(old), under, sharp);
                if ui.store.texts {
                    canvas = canvas.with_texts(texts);
                }
            }
            let view =
                View { app, store: &ui.store, slot: index, now, intact, watches: true.into() };
            canvas.overlaid = layer.is_some() && !ui.store.original_look;
            canvas.looks = under.looks();
            let failed = guarded::<A, ()>(|| widget.paint(&view, &mut canvas)).err();
            let drew = canvas.drew;
            if let Some(what) = &failed {
                paint_error(&mut canvas, widget.name(), what);
            }
            if masks.is_some() {
                mask::note(new, cells);
            }
            let theme = &ui.store.theme;
            if ground.is_some() {
                stand_on(cells, area, theme_ground);
                shapes::stand_on(new, theme_ground);
            }
            if let Some(flags) = flags.filter(|_| failed.is_none()) {
                let state = PartState {
                    hover: view.hovered(),
                    focus: view.focused(),
                    pressed: view.pressed(),
                    disabled: off,
                    ..PartState::default()
                };
                let widget = &*widget;
                let element = |at| guarded::<A, _>(|| widget.click_element(&view, at)).unwrap_or(0);
                let selected = || widget.selected_text(&view).is_some_and(|text| !text.is_empty());
                let known = Known {
                    flags,
                    state,
                    pointer: ui
                        .store
                        .pointer
                        .map(|at| Point::new(at.x.wrapping_sub(rect.x), at.y.wrapping_sub(rect.y))),
                    held: ui.store.pressed.is_some(),
                    acts: ui.store.acts,
                    behind: ui.store.slots[i].behind,
                    plain: match layer {
                        Some(_) => theme.overlay_ground(),
                        None => theme_ground,
                    },
                    under,
                    said: &said,
                    outline,
                    element: &element,
                    selects: &|| guarded::<A, _>(selected).unwrap_or(true),
                };
                let texts = ui.store.texts.then_some(&mut named.texts);
                guess::guess(
                    cells,
                    (rect, area),
                    theme,
                    &known,
                    &mut memory,
                    scratch,
                    (new, texts),
                );
            }
            if off {
                ui.shapes.dim(theme);
            }
            let slot = &mut ui.store.slots[i];
            slot.memory = memory;
            ui.shapes.keep(&mut slot.shapes);
            ui.shapes.said = said;
            ui.shapes.earlier = earlier;
            if drew || drew_before {
                let has = drew.then(|| held(&ui.store.slots[i], &ui.shapes.named.drawings));
                if !drew {
                    ui.store.drawers.retain(|&drawer| drawer != index);
                } else if !drew_before {
                    ui.store.drawers.push(index);
                }
                // more or less is left for those after it
                if had != has {
                    // not `mark`: the cells borrow another part of `ui`
                    for &drawer in &ui.store.drawers {
                        let slot = &mut ui.store.slots[drawer as usize];
                        if slot.pos > pos && slot.flags & MOUNTED != 0 {
                            slot.flags |= DIRTY;
                            // one put there by a `prepare` of this pass has no place yet
                            if slot.pos != NONE {
                                ui.dirty[slot.pos as usize / 64] |= 1 << (slot.pos % 64);
                            }
                        }
                    }
                }
            }
            let slot = &mut ui.store.slots[i];
            let time = ui.store.theme.shapes.glide;
            let moved = ui.shapes.keep_windows(&mut slot.windows, rect, ui.store.held_from, time);
            cells.set_clip(before);
            // the rows of the screen, which an overlay's cells are not
            if let (None, Some((rows, up))) = (layer, moved) {
                ui.renderer.scroll_hint(rows, up);
            }
            if off {
                dim(cells, area, &ui.store.theme);
            }
            if flags.is_some() {
                ui.store.slots[i].left = Some(guess::rim(cells, area, theme_ground));
            }
            ui.gallery.painted_by(id, intact);
            Some((area, off, failed))
        });
        let (Some(Some((area, off, failed))), Some(i)) = (drawn, self.store.find(id)) else {
            return false;
        };
        let slot = &mut self.store.slots[i];
        // painted over by what is around it, so what it paints around is gone too
        let wiped = slot.flags & HELD == 0;
        slot.flags = slot.flags & !(DIRTY | HELD) | if off { 0 } else { HELD };
        slot.painted = (area, self.epoch);
        slot.painted_times += 1;
        let first = failed.is_some() && !slot.failed;
        slot.failed = failed.is_some();
        if slot.failed {
            slot.flags &= !HELD;
        }
        // painting over its rect erased its children: they come later in the order
        for child in 0..self.store.slots[i].children.len() {
            let child = self.store.slots[i].children[child] as usize;
            if wiped || self.store.slots[child].flags & SURVIVES == 0 {
                self.store.slots[child].flags &= !HELD;
                self.mark(child);
            }
        }
        if let Some(what) = failed
            && first
        {
            self.widget_failed(app, id, &what);
        }
        true
    }

    /// Hands a widget input. One that panics is reported and has used it: nothing else
    /// should act on what it took half.
    fn input_to(
        &mut self,
        app: &mut A,
        id: WidgetId,
        f: impl FnOnce(&mut dyn Erased<A>, &mut A, &mut Self) -> bool,
    ) -> bool {
        match self.call(id, |w, ui| guarded::<A, _>(|| f(w, app, ui))) {
            Some(Ok(used)) => used,
            Some(Err(what)) => {
                self.widget_failed(app, id, &what);
                true
            }
            None => false,
        }
    }

    pub(super) fn widget_failed(&mut self, app: &mut A, id: WidgetId, what: &str) {
        self.running += 1;
        app.widget_error(self, id, what);
        self.running -= 1;
    }
}

/// Runs a widget's `call`. With [`App::CATCHES_WIDGET_ERRORS`] a panic in it is answered
/// with what it said.
pub(super) fn guarded<A: App, R>(call: impl FnOnce() -> R) -> Result<R, String> {
    if !A::CATCHES_WIDGET_ERRORS {
        return Ok(call());
    }
    // what it half changed stays half changed
    restore::catching(|| catch_unwind(AssertUnwindSafe(call))).map_err(|panic| message(&*panic))
}

fn stand_on(cells: &mut CellBuffer, area: Rect, ground: Color) {
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            if let Some(cell) = cells.get_mut(x, y)
                && cell.bg.is_default()
            {
                cell.bg = ground;
            }
        }
    }
}

/// What a widget that could not paint shows instead.
fn paint_error(canvas: &mut Canvas<'_>, name: &str, what: &str) {
    canvas.fill(Color::DEFAULT);
    let line = format!("! {name}: {what}");
    let style = TextStyle { fg: canvas.color(ThemeRole::Danger), ..TextStyle::default() };
    canvas.text_fit(0, 0, canvas.width(), &line, style);
}

/// The first set bit at or after `from`.
fn next_bit(bits: &[u64], from: usize) -> Option<usize> {
    let mut word = from / 64;
    let mut current = *bits.get(word)? & (!0 << (from % 64));
    while current == 0 {
        word += 1;
        current = *bits.get(word)?;
    }
    Some(word * 64 + current.trailing_zeros() as usize)
}

/// The colours of fills that say something, which a disabled widget doesn't.
fn coloured(theme: &Theme) -> [Color; 4] {
    [ThemeRole::Accent, ThemeRole::Success, ThemeRole::Warning, ThemeRole::Danger]
        .map(|role| theme.get(role))
}

/// The disabled look, the same for every widget: what it painted, in the dim colour.
fn dim(buf: &mut CellBuffer, area: Rect, theme: &Theme) {
    let (ink, faint) = (theme.get(ThemeRole::Dim), theme.get(ThemeRole::Faint));
    let fills = coloured(theme);
    let bright = crate::Color::palette(232);
    for y in area.y.max(0)..area.bottom().min(buf.height()) {
        for x in area.x.max(0)..area.right().min(buf.width()) {
            let Some(cell) = buf.get_mut(x, y) else { continue };
            if cell.ch() != ' ' || cell.is_pad() {
                cell.fg = ink;
            }
            // coloured fills (a button, a selected segment) go flat; surfaces stay
            if fills.contains(&cell.bg) {
                cell.bg = faint;
            }
            if cell.fg == bright && cell.bg == faint {
                cell.fg = ink;
            }
            cell.set_style(cell.style().without(CellStyle::BOLD));
        }
    }
}

#[cfg(test)]
mod tests;
