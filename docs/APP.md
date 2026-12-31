# The second wave: the app and the widgets

Approved. xidian and Edi will be written against it.

## Read this page

**The choice.** The library owns every widget, in one table called `Ui`. Your code holds small
copyable ids (`Id<TreeView>`), never a widget. A widget says what happened ("submitted",
"row 3 activated") as a value, and your app gets it as a message in one `update` function.

```rust
struct Xidian { vault: Vault, … }                 // your state, yours to own

impl App for Xidian {
    type Msg = Msg;
    fn update(&mut self, ui: &mut Ui<Xidian>, msg: Msg) {
        match msg {
            Msg::Open(path) => self.open(ui, path),
            …
        }
    }
}
```

**What it means for xidian and Edi.**

- Your own widgets (24 in xidian, 16 in Edi) stay widgets: a struct and a `Widget`
  implementation each. That is the main thing you will write.
- C# events become messages. C# `Func` hooks ("does this link resolve?") stay functions, and
  are handed the app's state to read. `App?.Something` becomes a call on the context a widget
  is given.
- A widget's key, mouse and timer handlers may change your state directly (Edi's editor edits
  the document there, as it does now). Painting itself can only read; what a widget must do
  once it knows its size goes in a step just before.
- One difference in order: what a widget says is delivered when its handler has returned, not
  in the middle of it. It is still before the next key and before the frame is drawn.
- There are no reference cycles, no `Rc<RefCell<…>>` and no lifetimes in your types.

**Settled.**

1. **Windows** comes later, as one task after the widgets and before xidian moves. Until then the
   terminal stays behind a trait.
2. **Edi's plugins**: the bundled ones are compiled in. The protocol for outside ones is decided
   with the Edi rewrite.
3. **Widgets neither app uses** (23 of them, about 4 300 lines of C#: list view, table, text
   view, scroll view, markdown view, code view and smaller ones) are ported after both apps run.

## The speed goal

Using the framework must be a lot faster than in C#, not only the parts below it.

- Whole frames are **as fast as possible**. There is no number to stop at. A scene slower than the
  C# (built native) fails.
- Each scene is tuned until its profile is flat and two ideas in a row give under 3%. A scene
  still above half the C#'s time when handed in comes with its profile and what was tried.
- Data layouts are chosen for speed from the start, each backed by a measurement.
- A steady frame allocates nothing, and a frame with nothing to do costs next to nothing.
- The scenes come with A1 and grow with each task, for a deep and a wide tree: a steady frame,
  one label changed, everything changed, a resize, adding and removing 1,000 widgets.
- A review also looks for time left lying around, not only for mistakes.

## The design and its one real alternative

The alternative is the Elm or immediate-mode shape (what most Rust TUI libraries do): each
frame a function of your state builds a description of the screen, and the library matches it
against the last one. It reads well and needs no ids. It was rejected because:

- QxTui repaints only what changed. A rebuilt tree has to be compared to find that, which is
  work and allocation in every frame, where a steady frame here is to make none.
- Cursor, scroll, selection and animations must survive the rebuild, matched by position or by
  keys the app hands out: the ids again, but hidden and easy to get wrong.
- Whole-screen parity wants the same tree on both sides. The C# tree is retained.
- Edi's plugins mount widgets into slots and keep them while hidden.

A retained tree of `Rc<RefCell<dyn Widget>>` is the closest to the C# and is what
`AGENTS.md` forbids: every callback into a parent is a chance to borrow twice and panic.

## Where it departs from the proposal in PLAN.md

1. **Widgets can see the app's state.** The proposal's context held theme, focus, clock,
   repaint, send and work. Without the state, every list would need a copy of its rows and
   xidian's note pane could not ask whether a link resolves.
2. **Handlers may change that state**, not only send messages. An editor edits its document and
   then moves the cursor in the new text; sending the edit away and waiting would split every
   such handler in two. The borrow checker allows it because `Ui` does not contain your state.
3. **A widget's message goes to its parents first**, then to whoever connected to it. The
   proposal sent everything to `update`; a composite widget (find bar, prompt) has to hear its
   own children.
4. **The message type is per widget** (`Widget::Event`), not the app's `Msg`. Library widgets
   can't know your `Msg`.
5. **Prove it with `TreeView`, a text field and a modal**, not `ListView`: neither app uses
   `ListView`.

## Ownership and ids

```rust
pub struct Ui<A: App> { /* slots, focus, overlays, queues, buffers, clock */ }

pub struct WidgetId { ui: u32, index: u32, generation: u32 }   // any widget
pub struct Id<W> { raw: WidgetId, … }                           // Copy, Send
```

- A slot holds the boxed widget, its parent, its children, its layout node, its flags
  (dirty, focused, hovered, …) and its timers.
- `ui.add(parent, widget) -> Id<W>`, `ui.remove(id)` (destroys it and what is under it, with
  its timers and animations), `ui.detach(id)` / `ui.attach(parent, id)` (keeps it: hidden
  pages, Edi's slots), `ui.reparent(id, parent)` (Edi's splits).
- **A stale id** reads as nothing: `ui.get(id)` and `get_mut` give `None`, `focus` and
  `remove` do nothing, a timer or a worker's answer for it is dropped. It never panics. A slot
  whose generation would wrap is not used again. An id from another `Ui` (Edi runs one per
  view) is stale too.
- **The widget that is running** is taken out of its slot for the call, so it can use the whole
  `Ui` without borrowing itself. `get` of its own id gives `None`; it has `self`. No other
  widget is out unless it was called through `with`: whatever climbs to parents (events, the
  wheel) does so by a loop, after the call, so no widget sits on the stack below another.
- A widget that removes itself finishes its call, its messages still go out, and it is
  dropped then.
- `detached` is the C#'s `OnDetach`: it runs when a widget is closed, hidden, detached or
  removed, whoever did it, with a `Cx`, and what it says is delivered. That is how a prompt or
  the finder says "cancelled".

## The widget and what it is given

```rust
pub trait Widget<A: App>: Any {
    type Event: 'static;                       // () when it says nothing

    fn prepare(&mut self, cx: &mut Cx<A, Self::Event>) {}   // just before paint
    fn paint(&mut self, cx: &View<A>, canvas: &mut Canvas);
    fn measure(&mut self, cx: &View<A>, room: Size) -> Size { … }

    fn key(&mut self, cx: &mut Cx<A, Self::Event>, key: &KeyEvent) -> bool { false }
    fn mouse(&mut self, cx: …, at: &Mouse) -> bool { false }
    fn click(&mut self, cx: …, at: Point) {}
    fn double_click(&mut self, cx: …, at: Point) {}
    fn paste(&mut self, cx: …, text: &str) -> bool { false }

    fn child(&mut self, cx: …, from: WidgetId, event: &dyn Any) -> bool { false }
    fn watch(&self, cx: &View<A>) -> u64 { 0 }
    fn flags(&self) -> Flags { Flags::default() }        // focusable, clickable, scrollable, …

    // and, as in the C#: mounted, detached, resized, tick, animate, received (from a worker),
    // key_release, tooltip, hover_item, rested, unrested, pointer_left, menu_at, caret,
    // selected_text, select_all, accepts_drop, drag_over, drag_leave, drag_auto_scroll,
    // dropped, hit_test, overlay_box, before_frame, descendant_focused
    fn asked(&mut self, cx: …, question: &mut dyn Any) -> bool { false }
}
```

Every method beyond `paint` has a default, as the C# virtuals do. A throwaway sketch of the
ids, the two contexts and the delivery of messages compiles and runs; the signatures here are
otherwise unchecked.

```rust
/// While painting and measuring: nothing changes.
pub struct View<'a, A> { pub app: &'a A, … }      // theme, rect, focused, hovered, time,
                                                  // get(id) of any other widget

/// While handling: two halves that borrow apart.
pub struct Cx<'a, A, E> {
    pub app: &'a mut A,
    pub ui: Tree<'a, A, E>,   // add, remove, get, get_mut, focus, emit, repaint, open,
}                             // copy, capture, animate, after, spawn, rect, theme, time
```

A call may keep nothing it is given: the lifetimes see to that. It keeps ids.

### Acting before painting

The C# does more than paint in `Render`: it hints a scroll, sends a picture once its fitted
size is known, starts a load for that size, arms a timer, and brings a highlighter that all
views share up to date. Here that is `prepare`, which has a full `Cx`. It is called for each
widget about to be painted, right before its `paint` and in paint order, with layout done, so
it sees what `Render` would. `paint` stays read-only; `Canvas` takes the scroll hint. What
`prepare` says is delivered after the frame, and a change it makes to the tree shows in the
next one. `before_frame` is the C#'s `BeforeFrame`: before layout, overlays only.

`cx.ui.repaint()` of itself inside `prepare` does nothing: the widget is painted right after,
and that paint answers the request, as `Invalidate` inside the C#'s `Render` is lost when
`Render` returns. So an app whose `prepare` asks every time still goes idle. A widget that wants
another frame asks for it by what changes: a timer, an animation, work or `watch`. Repainting
*another* widget from `prepare` is seen: in this frame if that one is painted later, else in the
next. Two widgets that ask for each other every time never go idle, as in the C#.

Pictures need no subscriptions (docs/PICTURES.md). `ui.picture` and `ui.video` answer a handle,
`canvas.picture` paints it, and the library sends the pixels, again when the terminal forgot
them; a widget that shows a picture is painted anew by itself when that needs other cells.
One that takes the place of another comes by `ui.picture_then`, as a message once the terminal has
it, so nothing goes blank in between.
`View` has `graphics()`: how true pictures look in this terminal (it answers a moment after the
start) and the cell's size in pixels. A widget that lays itself out by those returns them from
`watch`. `crates/qxtui/examples/video.rs` is a whole player.

Where the terminal reads cells from shared memory (docs/PICTURE-PROTOCOL.md, annex A) the screen
goes there that way instead of as escape codes, and back to them when that ends. The app sees
nothing of it. For that every app, with pictures or without, has a connection to a terminal that
offers Zemes, and one more thread, `qxtui-pictures`, which sleeps until the terminal says something.
No frame waits for either: until the terminal has said what it takes, the screen is printed.
`allow_shared_cells(false)` keeps to escape codes, for an app whose output somebody records. Called
before the app has its terminal, it also leaves the connection and the thread away, unless there
are pictures.

### Settings on a widget, and widgets of unknown type

What the C# sets on any widget from outside is kept in its slot and set through the `Ui`:
enabled, collapsed, tooltip and its delay, resizable, survives a parent's repaint.
`ui.glide(id, shown)` slides one in or out. What a widget is, it says in `flags`: focusable,
clickable, scrollable, captures the mouse, takes the right button, casts a shadow, animates
its entrance.

xidian looks for "whatever on top takes a paste", and its window asks its body whether Tab is
at the last control. An app has `ui.overlay_count()` and `overlay_at(i)`; a `WidgetId` can be
tried as a type (`ui.get(id.cast::<ToastStack>())` is `None` for anything else);
`ui.send_paste(id, text)` reaches whatever widget takes pastes; and for an app's own
questions, `ui.ask(id, &mut question)` calls `asked` with any value the two widgets agree on.

`with` calls a widget's own methods from outside, which is how an app drives one:

```rust
ui.with(self, field, |f, cx| f.set_text(cx, "name"));
ui.send_key(self, pane, Key::PageDown);
```

## Messages, and how a parent hears its child

A handler calls `cx.ui.emit(event)`. When it has returned:

1. the event is offered to the parent's `child`, then to each ancestor, until one says `true`;
2. if none does, the function connected with `ui.on(id, …)` turns it into a `Msg`;
3. with no connection it is dropped, as a C# event with no subscriber is.

`update` then runs for each `Msg`, in the order said, before the next input event is read.
`update` is never entered from inside `update` or from inside a widget.

```rust
ui.on(tree, |e| match e {
    TreeEvent::Activated(path) => Some(Msg::Open(path)),
    _ => None,
});
```

The function can capture what only the creator knows (which file this prompt renames), so
`Msg` carries it.

**A setter speaks only where the C# one does.** `set_text` says nothing and works through
`get_mut`; selecting a tree node from code raises `SelectionChanged` in the C#, so that method
takes a `Cx` and is called through `with`. The compiler keeps the two apart. Since delivery is
later, a "don't react, I did this" flag around the call would be down again in time for
nothing; `ui.quietly(|ui| …)` instead drops what is said inside it (xidian's `_quiet`).

**Questions are not messages.** Where the C# asks and uses the answer at once (`CanMove`,
`AcceptsDrop`, `Resolves`, `Tabs`, a row painter), the widget holds a function of
`&View<A>`. It can read the state and other widgets; it can't change anything.

**Where the order differs** from the C#: code that follows a raised event in a widget, and
reads what the handler changed, must move into the handler or into `child`. Porting each widget
includes looking for this; the whole-screen scripts are what catch a miss.

## Focus, mouse, overlays

All ported from `App.cs` as it is, rule for rule, since parity is whole screens:

- **Focus** is one id in the `Ui`. Tab walks focusable, enabled widgets in tree order unless
  the app turns that off. Ancestors on both ends repaint and hear `descendant_focused`.
- **Keys** go: the app's `key_preview`, overlays top down, Tab, the focused widget (not its
  parents, as in the C#), selection copy, the app's `on_key`.
- **A tab strip** takes no focus of its own accord. An app that wants its tabs worked by keyboard
  sets `focusable`; focused, it takes Left and Right (the tab beside, stopping at the ends), Home
  and End, and Delete to close the selected tab where tabs are closable.
- **Mouse**: a widget flagged `captures_mouse` gets every event from its press to the release;
  a release that never comes is ended by the next press or a plain hover; right drag resizes
  and right release opens the menu unless a widget takes the right button; wheel climbs to the
  first scrollable; double click is the same widget and element within the window, timed by
  the `Ui`'s clock; drag and drop carries a `Box<dyn Any>`.
- **Shift with the mouse** is the terminal's own, for selecting its text, unless the app says
  `ui.shift_mouse(true)` (XTSHIFTESCAPE). Then a terminal that knows it sends Shift+click and
  Shift+wheel on, and every way of leaving takes the wish back. One that doesn't keeps them, so
  whatever Shift does must be reachable without it too.
- **Onto a tab**: `TabStrip::takes_on_tabs` lets a drag be dropped on a tab itself, and a
  drag resting on one shows that tab (`drag_select_delay`).
- **The mouse pointer's shape** (OSC 22: foot, kitty, ghostty) follows what it is on: a
  `Split`'s line, links, buttons and text fields say theirs already, and a widget of your own
  says it in `Widget::pointer_shape`. It is sent only when it changes and reset on every way of
  leaving. Elsewhere the pointer stays as it is, so it is never the only sign of anything.
  `Ui::set_pointer_shapes(false)` leaves the pointer alone.
- **Drops from other programs** reach `drag_over` and `dropped` like the app's own drags, with
  an `Offer` as the payload, once the app says `ui.accept_drops(true)`. While a drag hovers,
  only its kinds and the operations it allows are known; `Offer::paths` and `data` answer in
  `dropped`. Paths are local ones only, and none over SSH. Under a terminal without kitty's drag
  protocol a paste of nothing but existing paths is offered as a drop, and stays a paste when no
  widget takes it. On Hyprland the drop is where the pointer is, asked of the compositor, and
  `Offer::is_placed` is true. A terminal may put its cells anywhere in the pixels its window has
  to spare, so a cell is named only where it is certain; every press narrows where the cells can
  be. Elsewhere, and where the pointer hasn't been seen to move since the terminal last told of
  it, the focused widget is asked and it is false, so take only what would be right wherever the
  files were let go. `Offer::is_pasted` tells either: it may have been the keyboard's paste, so
  ask before what can't be taken back.
- **Files dragged to other programs**: after `ui.offer_file_drags(true)`, a drag that stands for
  files leaves the window where the terminal has kitty's drag protocol. It stands for them when its
  payload is `FileDrag`, or when the app names them with `ui.drag_files` right after `begin_drag`,
  keeping its own payload. Over the app's own window it is still that drag, and `drag_ended` tells
  what the other program did with it. Without the protocol, and over SSH, it stays in the window.
  A terminal decides when the window system takes over: hyq once the pointer leaves the pane, so
  everything inside works as with any drag; kitty at once, and it then says no modifier keys over
  the app's own window.
- **One app's windows** move each other's files with `ui.drag_mark(mark)` after `begin_drag`. A
  marked drag is offered for copying only, so no other program can move or delete the files. A
  window of the app reads the mark with `Offer::mark` and may answer `DropEffect::Move`: it then
  moves the files itself, the source hears `Move` and deletes nothing. The mark says what the
  receiver needs to decide, such as the app's name; without one the files are anybody's and are
  copied. Keys held over another window are known only where the terminal reports them.
  The target says at the pointer what a drop would do, under the dragger's picture. It leaves that
  out where the drag says that its pictures carry the sign, which it does when they have one for
  `Copy` and one for `Move` and the terminal shows pictures; a hint of the target's own stays.
- **How a drag looks** is the app's to say with `DragData::look`; without it, it is the lifted item
  or the label here, and the terminal's own sheet elsewhere. `pictures` has one for each answer a
  drop can get: the first from the start, and then whichever fits what is under the pointer. It
  is the same one everywhere: the window system shows it where it has the drag, over the app's own
  window and others alike, and QxTui lays it around the pointer where the drag is its own and the
  terminal shows pictures as they are. In hyq it lies over the page, which goes on beside its edges
  and under its shadow, and follows the pointer by the pixel. Other terminals have it in their
  cells, and a cell holds the page's text or picture or a part of this one: where only a soft shadow
  or the tip of a corner would fall on one it stays the page's, elsewhere it comes back when the
  drag has moved on.
  Each is held at `hold`, except by a terminal that can't be told that, which has the pointer at
  its upper left corner. A look that takes a moment to make may follow: begin the drag with
  `coming` set, so that no quick drop is lost, and hand it over with `ui.set_drag_look`, also an
  empty one if it can't be made. Till then nothing shows at the pointer and the drag stays in the
  window. `cells` is for terminals without pictures: it paints around the pointer,
  which is at `Drag::at` on a canvas as large as the screen, and answers which areas it painted, so
  that the page shows between them.
  `Drag::answer` is what a drop would do now. In `drag_over` a target may add `refused` (it is
  the one meant and says no, which is not the same as being nobody's place) and `makes_way`
  (what it shows there should stay to be seen: use the smaller picture). An app with a helper of
  its own for the terminals without the protocol takes the same pictures from `Drag::pictures`,
  as window systems want them from `DragPicture::argb`.
- **Overlays** are extra roots, each with its own cell buffer: `ui.open(widget) -> Id<W>`, then
  `ui.close(id)` (destroy) or `ui.hide(id)` (keep, `ui.show(id)` opens it again). What it does
  as an overlay (hides the base, closes on a press beside it, shadow, entrance, raising) the
  widget says in `overlay()`, its box in `overlay_box`, its body's place in `body_rect`.
  Closing puts focus back where it was. A widget that closes itself over an answer (`Prompt`,
  `Picker`, `Finder`) does so before the app hears it: the overlay is gone and the focus back,
  so a handler that moves the focus or opens the next overlay wins. A focused widget inside an overlay hears a key before
  that overlay does; a dimming or clearing modal takes all that is left, so nothing behind it
  hears one. A clearing one freezes the painting below; under a dimming one the page goes on
  painting, faint; a floating card passes on the keys it has no use
  for. A click beside an
  overlay's box reaches what is under it. Entrance and exit animate as in the C#. `ui.is_open(id)`
  is true from `open` to `close` or `hide`. A default
  background inside an overlay's box is the theme's overlay ground (`Theme::overlay`, key
  "overlay"; "none" leaves it see-through).
- **An overlay opened by a widget** (`cx.ui.open`: a text field's suggestions, a menu bar's
  menu, a submenu, a dropdown) belongs to it. What the overlay says is offered to the owner's
  `child` first and climbs from the owner, and it is closed when the owner leaves. One opened
  by the app (`ui.open`) has no owner; a widget that wants a dialog to outlive it says so in a
  message and lets the app open it. Hiding keeps the owner: `show` answers false while the
  owner is off screen, and destroying the owner destroys what it opened.
- **Tooltips, context menus and toasts** are overlays the `Ui` opens itself.
- **A toast** (`ui.toast("saved")`, or a `Toast` for its kind, time and frame) is one at a time:
  a new one takes the place of the one that is up. Like a tooltip it is in front of everything,
  also of what opens or is raised after it, and takes no key and no press. The pointer's hover and
  the keyboard stay as they are when it comes and when it goes. `Ui::copy` says in one how much
  was copied, `Ui::copy_silently` doesn't.

## Layout and repaint

One tree. Every node of the existing `layout::Layout` is a widget (`Container` paints
nothing), and the `Ui` answers the layout's questions about content by asking widgets to
`measure`. The `Ui`'s own walks use a kept stack; the layout under them recurses, which is
fine for any real screen (a chain of 10 000 passes, 50 000 overflows).

Layout runs when a style, the children or the terminal's size changed, and when asked:
`request_layout()`, the C#'s `RequestLayout`, for content that now measures differently.
`get_mut` and `with` don't lay out by themselves, so that a layout happens where the C# one
does.

A layout asks only beside what was touched. What a widget measures is kept until its style, its
children or its content may have changed (`style_mut`, `add`, `remove`, `get_mut`, `with`, a
watch that fired), and a part of the tree with nothing touched in it that gets the same size
again is moved as a whole. A widget whose `measure` reads something else says so with
`request_layout()`, which makes the next layout measure everything.

A widget is painted again when:

- it was taken by `get_mut` or `with` (the common way C# code forgets to `Invalidate` can't
  happen);
- one of its handlers used a key or mouse event, or it called `cx.ui.repaint()`;
- its rect, focus, hover or pressed state changed, or the theme did;
- what `watch` returns changed (checked on every frame that runs, as `Watch` is);
- a timer or animation of its own stepped;
- something under or over it was repainted in a way that disturbs it (the C# rules).

Painting once too often gives the same cells, so the same bytes: parity doesn't care, only
speed. A widget that repaints only what moved (the tree view while scrolling) asks
`cx.intact()`, the C#'s `PaintIntact`.

One C# sharp edge is kept: repainting a widget repaints its children, not its siblings. A
widget that alters a sibling's cells (xidian's sidebar shade) must repaint the two together.

Values the app shows that change under it use the same `watch`. For a label or title made by a
function, the function writes into a string the widget keeps, and the widget compares it with
what it showed: no allocation. Values that change on another thread are looked at every 250 ms
(`live_poll`, which can be turned off), as in the C#.

## Signals, animation, time

`Signal<T>` and `anim::Scheduler<T>` are ported already. The `Ui` owns the one scheduler,
tagged with the widget and a key of its choosing:

```rust
cx.ui.animate(FADE, 0.0, 1.0, Ease::OUT);      // Widget::animate(cx, FADE, value) each step
cx.ui.every(BLINK, ms(500));                   // Widget::tick(cx, BLINK)
ui.after(ms(2000), || Msg::HideHint);          // the app's own
```

A widget that shows a signal returns `signal.version()` from `watch`. There are no
subscriptions to drop.

## Work off the main thread

There is one thread for the app and no async runtime.

```rust
let sender = ui.sender();              // Send + Clone, wakes a sleeping loop
sender.post(Msg::FileChanged(path));   // -> update
sender.to(finder, batch);              // -> that widget's `received`; dropped if it is gone
sender.run(|ui, app| …);               // the C#'s Invoke
ui.spawn(|cancel| { …; Msg::Scanned(found) });
cx.ui.spawn(|cancel| Box::new(preview));   // -> the widget's `received`, cancelled with it
```

`post`, `to` and `spawn` need what they carry to be `Send`, `Msg` included; an app that uses
none of them may have a `Msg` that isn't. A job that panics is reported to `App::fault`; it
doesn't end the app.

## Themes

`Theme` and theme files are ported already. The `Ui` holds the theme; `ui.set_theme` repaints
all. Widgets ask `cx.theme()` and never keep it. An app cross-fading between two themes (Edi)
uses `after_frame` and reads cells back, as now.

The default is VeryVague (`Theme::very_vague`, Edi's). Its panel and field are the terminal's
own and overlays stand on `#19191e`. A theme file that names no base starts from it too;
`"base": "night-rgb"` starts from night in 24-bit hues, as files did before. A file on VeryVague
that sets `"panel"` gets pop-ups that follow that panel.

Tab strips and menu bars stand on `ThemeRole::Bar` (key `"bar"`): a small step off the page in
VeryVague, the faint colour in a theme that names none. A file on VeryVague with a `"panel"` or
`"faint"` of its own has its bars in its faint colour, unless it names `"bar"`. A status line's
ground is the app's own; give it `theme.get(ThemeRole::Bar)` to match them.

`ui.set_ground(Some(ThemeRole::PanelBg))` stands the page on the theme's background, so a light
theme can be read on a dark terminal. Off by default: most widgets leave the terminal's.

## A choice, a button

`Segments` is a choice between a few options side by side; it sends `SegmentsEvent::Chosen`. A
widget that draws such a thing among others of its own paints a `Strip`, or a button with
`paint_button`: the settings page draws with the same two.

## A settings page

`SettingsView` shows the app's values: it asks `get` as it draws and sends what `set` makes of a
choice. `Setting::list` is for many options (themes): keys and clicks choose, and each choice is
sent as it is made, so the app can show it at once; the wheel only scrolls, the list first and
the page at its end.

A setting whose value is a text (a folder, a name) is a `Setting::action` with the text as its
description. Once the app has a new one, `page.describe(title, text)` shows it where the page
stands. A `Prompt` asks for it; with `.may_be_empty()` an empty Enter takes the text away.

Typing narrows the list through the search line at the top. A page of a few settings, such as a
dialog, leaves it away with `page.search = false`.

`draft(save, cancel)` adds Save and Cancel. **The app keeps the draft**: without one each move is
already the app's new value. With one, each move is still sent, so the app holds the old values
from when it opens the page, puts them back on `cancel` and keeps what it has on `save`. One of
the two is sent exactly once, whatever way out: the buttons, Ctrl+S, Esc, the cross, a click
beside the box, or the app closing the page. A page that is part of a layout stays, and answers
again once something has changed. See `settings_page` in `examples/demo.rs`.

## The frame loop, input, writer

`ui.run(&mut app)`, or `ui.frame(&mut app)` for a host that drives it. A frame does what
`RunFrame` does, in the same order: input bytes, colours, posted messages, pastes, the lone
Esc, keys, probes, mouse, resize, timers, watches, overlays, layout, painting, composing,
presenting, and the frame-rate backpressure.

- The loop sleeps in `poll` on the terminal and a wake pipe until the next timer.
- While something moves, frames follow one another **at the rate of the screen** the terminal's
  window is on. That takes a terminal that shares the screen's cells and says when it shows them
  (Zemes' `Next`); elsewhere it is the app's own rate. Where the terminal also says by when it
  takes a frame, each begins just in time for that, reckoned from the longest of late and with a
  margin that grows when one is missed, so that a key pressed meanwhile is seen soon. Elsewhere
  each begins at a refresh, and for a while also where frames are missed whatever the margin. When
  the window moves to another screen the frames follow it. Animations go by the clock, so they last
  as long at 60 as at 240. Two settings, which may change at any time:

  | | the terminal says when | it doesn't |
  | --- | --- | --- |
  | as it comes | the screen's rate, also over one the app set | the app's own |
  | `ui.follow_screen(false)` | the app's own | the app's own |

  The app's own is `ui.set_frame_rate(Some(30.0))`, and 60 without it.
- When nobody sees the screen and the terminal says so, animations stand still and only what
  changed is sent, at most four times a second, whatever the two settings say: somebody may still
  read it. Input, messages and timers are handled at once as ever. The last change always gets
  there, and as soon as the screen is seen again it is drawn as it is by then. The app hears
  nothing of it.
- The writer is its own thread with a mailbox of one, ported from `FramePresenter`. Waking it
  costs about as much as drawing a small frame, so the loop writes a frame of up to 64 KB itself
  when the thread is idle with nothing queued. It writes without waiting: what the terminal has
  no room for goes to the thread, ahead of everything else, and counts as claimed, so it can be
  cut by a resize but not replaced. The second writer comes from `Terminal::direct_writer`:
  `PosixTerminal` opens the tty again for it, since the non-blocking flag sits on the open file
  and the shell shares the one inherited; `StreamTerminal` has one only if its host gives it one
  (`set_direct`), and without one every frame goes through the thread.
- **Many views** (Edi's server): one `App` value holds everything shared, one `Ui` per view,
  and a host drives them on one thread. See below.

### Many views

Edi's core asks every view things and uses the answer at once, and tells all of them things.

- In `update`, `ui.view()` says whose message it is and `ui.each_view(|other| …)` reaches the
  other `Ui`s: the host lends them for the call.
- A widget's handler has only its own `Ui`. So what the core may ask about a view (the lines in
  sight) its widgets keep written in the app's state, and what the core tells all views (a
  toast) it queues there for each view to take in `App::before_frame(ui)`.
- Work from outside is `host.post(|app| …)`, after which every view gets a frame.

Clipboard, external command runner and terminal are per `Ui` (`ui.set_clipboard`,
`ui.set_runner`), as Edi's server replaces them per view.

### Suspend, resize, reattach

As the C#: a resize clears, repaints, and repaints again once the terminal has been still for
120 ms. `ui.run_external(command)` leaves the screen, waits, and comes back. `ui.reattach()`
forgets what was asked of the terminal and sends a full frame.

Noticing a resize needs a signal handler, which `rustix` doesn't offer safely. It is a new
dependency either way (**the overseer's call**): `libc` for `sigaction` (a few `unsafe` lines
writing to the wake pipe), or the `signal-hook` crate. `libc` is recommended. Asking the size in the loop would
delay a resize by up to the idle sleep of a second.

### Panics

A guard restores the terminal when the loop is left by any road. A panic hook restores it
before the message is printed, but a hook runs before anything can catch the panic, so the
`Ui` marks the thread while it is inside a call whose panic it will catch, and the hook leaves
the terminal alone then. A panic in `update` or in the writer thread is not caught.

An app may ask for what `WidgetError` does: a panic in a widget's handler or paint is caught
and handed to the app, a widget that failed to paint shows the error in its rect, the rest
goes on. The widget goes back into its slot and is called again, as in the C#; whatever it
half changed stays half changed. A job's panic is caught the same way.

Catching needs a build that unwinds. This repository's release profile aborts, so the demo
needs a profile of its own, and an app that wants this must not set `panic = "abort"`; in an
aborting build the hook restores the terminal for every panic.

## The API as it reads

### A list

```rust
// rows are read from the app's state as they are painted: nothing is copied
let list = ui.add(page, ListView::new(
    |app: &Xidian| app.results.len(),
    |cx: &View<Xidian>, row: usize, c: &mut Canvas| c.text(0, 0, &cx.app.results[row].title),
));
ui.on(list, |e| match e {
    ListEvent::Activated(row) => Some(Msg::OpenResult(row)),
    _ => None,
});
ui.focus(list);
ui.get_mut(list)?.select(3);
```

`TreeView<K>` owns its nodes and names them with the app's own key type:

```rust
let tree = ui.add(left, TreeView::<PathBuf>::new("vault"));
ui.get_mut(tree)?.set_children(&dir, notes.map(|n| TreeItem::new(n.path, n.title)));
ui.on(tree, |e| match e {
    TreeEvent::Activated(path) => Some(Msg::Open(path)),
    TreeEvent::Dropped(path, onto) => Some(Msg::Move(path, onto)),
    TreeEvent::Menu(path, at) => Some(Msg::NoteMenu(path, at)),
    _ => None,
});
```

### A text field

```rust
let field = ui.add(bar, TextField::new().placeholder("filter"));
ui.on(field, |e| match e {
    TextEvent::Changed(text) => Some(Msg::Filter(text)),
    TextEvent::Submitted(text) => Some(Msg::Pick(text)),
});
```

The editing itself is a plain struct, `LineEdit` (text, cursor, selection, undo): `TextField`
wraps it, and a widget that draws its own field (prompt, picker, finder, xidian's and Edi's
filter boxes) holds one and hands it keys.

A field completes with `.suggest(|app: &A, text: &str| …)`, which is asked with the app and
answers `Suggestion`s (a text, and a label where the two differ). The list is an overlay the
field opens: Down and Up move in it, Tab accepts, a click or Enter submits one, Escape closes it.

A row of a right-click menu can act inside the widget whose `menu` offered it, where an
ordinary `MenuItem` only sends the app a message: `MenuItem::own("copy", n)`, and picking it
asks that widget `MenuPicked(n)` through `asked`. The field's cut, copy, paste and select all
are such rows.

A composite hears its children:

```rust
struct FindBar { query: Id<TextField>, replace: Id<TextField> }

fn child(&mut self, cx: &mut Cx<Edi, FindEvent>, from: WidgetId, e: &dyn Any) -> bool {
    let Some(TextEvent::Changed(text)) = e.downcast_ref() else { return false };
    if from == self.query {
        cx.app.search.set(text.clone());              // the state, changed here
        cx.ui.emit(FindEvent::Searched);      // and told upwards
    }
    true
}
```

### A modal

```rust
fn ask_delete(&self, ui: &mut Ui<Self>, path: PathBuf) {
    let modal = ui.open(
        Modal::new("Delete note")
            .line(format!("{} goes to the trash", path.display()))
            .chip("delete")
            .chip("keep"),
    );
    ui.on(modal, move |e| match e {
        ModalEvent::Chip(0) => Some(Msg::Delete(modal, path.clone())),
        _ => Some(Msg::Close(modal)),
    });
}
// in update:  Msg::Delete(modal, path) => { ui.close(modal); self.vault.trash(path) }
```

Tab and Shift+Tab go round the widgets inside a dimming or clearing modal, so a dialog of several
fields needs no key handling of its own.

As in the C#, a chip (a click or its number) does not close the modal: the app does. Esc
closes it and says `ModalEvent::Dismissed`. A
widget inside is added as its body, which gives the app its id to read when a chip is pressed.
Give it the rows (`body_rows`) and the focus: what it takes (a field's digits, say) presses no
chip, and Esc still closes the modal unless the widget has its own use for it:

```rust
let mut rename = Modal::new("Rename").chip("rename").chip("cancel");
rename.body_rows = 1;
let modal = ui.open(rename);
let name = ui.add(modal, TextField::new());
ui.focus(name);
// Msg::Rename: let text = ui.get(name)?.text().to_owned();
```

### A screen of xidian: the shell (`Shell/Shell.cs`)

```rust
fn build(ui: &mut Ui<Xidian>) -> Panes {
    let page = ui.root(Container::column());
    let bar = ui.add(page, MenuBar::new(|cx, menus| cx.app.menus(menus)));
    let middle = ui.add(page, Container::row().grow(1.0));
    let status = ui.add(page, Container::row().height(1));

    let left = ui.add(middle, SidePanel::new(Side::Left));
    let left_split = ui.add(middle, Splitter::new("‹"));
    let centre = ui.add(middle, Container::column().grow(1.0));
    let right_split = ui.add(middle, Splitter::new("›"));
    let right = ui.add(middle, SidePanel::new(Side::Right));

    let tabs = ui.add(centre, TabStrip::new(|cx: &View<Xidian>, out| {
        // another widget's state, read while painting
        let dirty = cx.get(cx.app.panes.note).is_some_and(|p| p.dirty());
        cx.app.tabs(dirty, out)
    }));
    let note = ui.add(centre, NotePane::new());

    ui.add(status, StatusBar::new(|cx, parts| cx.app.status_parts(parts)).grow(1.0));
    let chip = ui.add(status, ChipButton::new(": commands").width(14));

    ui.on(chip, |()| Some(Msg::Run(":")));
    ui.on(left_split, |SplitEvent::Chevron| Some(Msg::Fold(Side::Left)));
    ui.on(tabs, |e| match e {
        TabEvent::Chose(i) => Some(Msg::ShowTab(i)),
        TabEvent::Closed(i) => Some(Msg::CloseTab(i)),
        TabEvent::Moved(from, to) => Some(Msg::MoveTab(from, to)),
        TabEvent::Dropped(path) => Some(Msg::Open(path)),
        …
    });
    ui.on(note, |e| match e {
        NoteEvent::Edited => Some(Msg::NoteEdited),
        NoteEvent::FollowLink(target) => Some(Msg::Follow(target)),
        NoteEvent::Copied(what) => Some(Msg::Toast(what)),
        …
    });
    ui.every(ms(250), || Msg::CheckLayout);
    ui.tab_cycles_focus(false);
    Panes { left, right, tabs, note, bar, middle }
}

impl App for Xidian {
    fn key_preview(&mut self, ui: &mut Ui<Self>, k: &KeyEvent) -> bool {
        if k.key == Key::F10 && !self.window_up() {
            ui.with(self, self.panes.bar, |bar, cx| bar.open(cx, 0));
            return true;
        }
        …
    }
}
```

The note pane's questions (`Resolves`, `Backlinks`, `EmbedLines`, `RenderBlock`) are not
hooks any more: `NotePane` is xidian's widget, so it calls `cx.app.resolves(link)`.

### A screen of Edi: the editor page (`App/EdiApp.cs`)

```rust
fn build(ui: &mut Ui<Edi>, edi: &mut Edi) -> ViewIds {
    let root = ui.root(Container::column());
    let status_top = ui.add(root, SlotHost::new(Slot::Status).height(1));
    let menu = ui.add(root, SlotHost::new(Slot::Menu).height(1));
    let tabs = ui.add(root, SlotHost::new(Slot::Tabs).height(1));
    let row = ui.add(root, Container::row().grow(1.0));
    let status_bottom = ui.add(root, SlotHost::new(Slot::Status).height(1));

    let left = ui.add(row, SlotHost::new(Slot::LeftBar));
    ui.add(row, Divider::new(left, edi.left_width).min(12).max(120));
    let column = ui.add(row, Container::column().grow(1.0));
    let editor_slot = ui.add(column, SlotHost::new(Slot::Editor).grow(1.0));
    let bottom = ui.add(column, SlotHost::new(Slot::Bottom).height(7));
    …
    let editor = ui.add(editor_slot, EditorView::new(edi.views[ui.view()].buffer));
    ui.focus(editor);
    …
}

impl Widget<Edi> for EditorView {
    type Event = EditorEvent;

    fn key(&mut self, cx: &mut Cx<Edi, EditorEvent>, key: &KeyEvent) -> bool {
        let Some(c) = key.text() else { return false };
        let buffer = &mut cx.app.buffers[self.buffer];       // the shared document
        buffer.insert(self.cursor, c);
        self.cursor = buffer.after(self.cursor);             // and on with the new text
        cx.ui.emit(EditorEvent::Typed);                      // completion, language server
        true
    }
    fn watch(&self, cx: &View<Edi>) -> u64 {
        cx.app.buffers[self.buffer].version()               // another view typed
    }
    …
}
```

A plugin's panel is `Box<dyn AnyWidget<Edi>>` (every `Widget` is one), mounted with
`ui.add_boxed(slot, panel)`. A slot whose binding changes detaches and attaches; it destroys
only what will not come back.

### An app's own widget

What `FindBar` and `EditorView` above are: a struct, `impl Widget<YourApp>`, `ui.add`. A
widget meant for any app is `impl<A: App> Widget<A>` and reaches app state only through the
functions it was given. There is nothing to register.

What the two apps do with `App`, and where it is:

| C# | Here |
| --- | --- |
| `Focus`, `Focused`, `PushOverlay`, `PopOverlay`, `OverlayCount`, `SetRoot` | the same names on `Ui` and `cx.ui` (`open`, `close`) |
| `Post`, `Invoke`, `Effect`, `OnMessage` | `sender`, `spawn`, `update` |
| `KeyPreview`, `OnKey`, `OnKeyRelease`, `MousePreview`, `OnPaste`, `WidgetError`, `FocusChanged`, `CellSizeChanged`, `GraphicsAvailableChanged`, `GraphicsReset` | methods of `App`; a widget watches `graphics()`; nobody hears of a reset |
| `IsOpen`, `OverlayAt` | `is_open`, `overlay_at` |
| `InvalidateAll`, `RequestLayout`, `PasteIntoFocusedInput`, `Stats` | on `Ui` |
| `ClipboardReader`, `ClipboardWriter`, `ExternalRunner` | `set_clipboard`, `set_runner`, per `Ui` |
| `ToastPlacement`, `OverlayShadows`, `AnimateOverlays`, `KittyKeyboard`, `KittyGraphics` (`allow_pictures`), target frame rate (`set_frame_rate`) | settings on `Ui` |
| `Scheduler` | `after`, `every`, `animate` |
| `Copy`, clipboard read and write, `Toast`, `BeginDrag`, `ScrollHint` | on `Ui` and `cx.ui` |
| `SendGraphics`, `GraphicsAvailable`, cell pixel size | `ui.picture`, `ui.video`, `graphics()` |
| `TryReadScreen`, `AfterFrame`, `BackWidth/Height`, `Pointer` | `screen_cell`, `after_frame`, `size`, `pointer` |
| `RunExternal`, `Quit`, `Run`, `Wake` | the same |
| xidian's `ITerminal` wrapper for Alt keys | wrap the `Terminal` trait |

## Cost against the C#

A steady frame allocates nothing: the queues, the walk stack and the buffers are kept, taking
a widget out of its slot moves a pointer, and painting boxes nothing. The C# virtual call and
delegate are a `dyn` call and a boxed closure here, made once.

Where time or memory could be lost, each measured before anything is done about it:

- **Walking the tree** through slots, where the C# walks a flat list of objects. Remedy: keep
  the pre-order list, rebuilt when the tree changes.
- **An emitted event is boxed** when it carries data. They follow input, so a steady frame has
  none; a widget that emitted from a tick would break that, and the allocation test would say.
- **`watch` on every frame** for every widget that has one: keep it to a few numbers.
- **`dyn Fn` rows** can't be inlined into the list's loop, as C# delegates mostly aren't.

## Whole-screen parity and the test clock

`parity/oracle` gets a handler that builds a widget tree from a script on both sides, then
takes steps: input bytes, a resize, a message, an advance of the clock, a finished job. After
each step it compares the cells and the bytes of the frame. Trees and steps are random but
seeded, weighted to the edges.

The clock is `anim::Clock`, which the `Ui` is built with; a test advances it and nothing
sleeps, as with `VirtualTimeSource`. The terminal of a test is a headless one that hands input
in and keeps the output. Jobs in a test run when the script says, on the frame thread. Making
the writer thread and the C# side's background work (the finder's) answer in the same order
every run is the first thing the harness task has to settle.

## The C# widgets

Lines are the C# file's. "Uses" is what the app builds or calls itself, in the app's own code.

| Widget | Lines | xidian | Edi | Notes |
| --- | ---: | --- | --- | --- |
| Container | 11 | yes | | |
| Label | 71 | | yes | |
| Divider | 142 | | yes | |
| Split | 157 | | yes | editor splits |
| Panel | 351 | | yes | also plugin panels |
| Modal | 532 | yes | yes | |
| Prompt | 110 | | yes | |
| TextField | 817 | | yes | masks, suggestions, multiline |
| Picker | 219 | | yes | command palette |
| Finder | 1013 | | yes | preview off thread, items added while open |
| MenuBar | 407 | own | yes | |
| ContextMenuPopup, MenuItem | 371 | own | yes | also the `Ui`'s own menus |
| TabStrip | 371 | own | yes | |
| KeyGuide | 107 | | yes | |
| SettingsView | 529 | | yes | |
| Toast | 195 | parts | yes | xidian stacks its own, with its roles and icons |
| TreeView, TreeNode | 868 | yes | | Edi builds nodes, not a view; its explorer is its own |
| VScroll | 129 | yes | | inside most scrolling widgets too |
| TooltipBox | 85 | inside | inside | the `Ui`'s tooltips |
| Button | 145 | | | used by Composite |
| Composite | 71 | | | replaced by `child` |
| Dropdown, DropdownPopup | 195 | | | |
| ListView | 1079 | | | |
| Table, TableColumn | 447 | | | |
| TextView | 596 | | | |
| CodeView | 609 | | | its painter's parts are ported |
| MarkdownView | 170 | | | xidian uses the painter, not the view |
| ScrollView | 179 | | | |
| Router | 93 | | | `detach`/`attach` |
| Bar, Checkbox, Paragraph, ProgressBar, RadioGroup, Segmented, Separator, Slider, Sparkline, Spinner, TabBar, ToggleGroup | 746 | | | |

## Order of work, for three workers

Each task has its code, the C# tests of what it ports, and its whole-screen parity; the usual
"break it in three places" holds.

**1. The ground** (nothing else can start on top until A1 is merged; B1 and C1 run beside it)

- **A1** `Ui`: slots and ids, `Widget`, `View` and `Cx`, events, messages, layout glue,
  painting and composing, repaint rules. With `Container` and `Label`.
- **B1** The terminal: `Terminal` trait, `PosixTerminal`, resize, the writer thread, the frame
  pacer, `StreamTerminal`, headless.
- **C1** The whole-screen harness, both sides; `Canvas`; `LineEdit`.

**2. The app's behaviour**

- **A2** Keys, focus, mouse, capture, wheel, double click, hover, drag and drop.
- **B2** Timers and animation in the `Ui`, the frame loop's order, the sender and jobs,
  suspend, reattach, panics.
- **C2** `TextField`, `VScroll`, `TreeView`.

**3. The proof**

- **A3** Overlays, modals, backdrops, entrances, tooltips, context menus; `Modal`.
- **C3** A demo with a tree, a field and a modal; whole-frame benchmark scenes; a new
  steady-frame allocation test in `crates/qxtui/tests/alloc.rs`. The C# has none for a whole
  frame (its own measure painting alone), so its figure has to be measured too.
- The user tries the demo. What it shows wrong in this design is changed before the widgets.

**4. The rest of what the apps need**

- **A4** Clipboard, selection, paste, kitty images, `AppHost` and the core scheduler, file
  watcher, desktop notices.
- **B3** `Panel`, `Divider`, `Split`, `MenuBar`, `ContextMenuPopup`, `TabStrip`, `KeyGuide`,
  `Toast`.
- **C4** `Prompt`, `Picker`, `Finder`, `SettingsView`.

Then the apps; then the widgets they don't use.

## Left out

- Inline mode (`InlineTerminal`, `IInlineHost`) and hot reload.
- Windows, until after the widgets.
- `Composite`: a widget adds children in `mounted` and hears them in `child`.
- Events as such, `Func` hooks into a parent, and a widget's `App` reference.
- The widgets neither app uses, until both run.

## C# bugs to fix on the way

Bugs found in the original are fixed, not copied, and listed in `parity/DIVERGENCES.md`.

- **TreeView keeps its selection as a row number.** Opening or closing a folder above moves the
  selection to another node (`TreeView.cs`, `_selected`). Here the selection is a node.
- **A widget can keep stale cells** if its code forgets `Invalidate`; taking it with `get_mut`
  repaints it.
- **An exception on the writer's or another non-widget thread ends the session** with the
  terminal left as it was. Here it is restored.
- **Reported, to check when the code is ported:** an overlay that reports no `OverlayBox` hides
  the focused widget's caret wherever the caret is.

This is not a review of the widgets' code: porting each will likely find more.
