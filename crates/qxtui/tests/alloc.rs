//! What a frame must not do: allocate. A test binary of its own, for the counting allocator.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::io::{IoSlice, IoSliceMut, Write};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, OwnedFd};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use qxtui::Rect;
use qxtui::color::Color;
use qxtui::core::canvas::Canvas;
use qxtui::core::{App, Styled, Ui, View, Widget};
use qxtui::geom::Size;
use qxtui::render::drawing::{Camera, Mark, Marks, Measure, Points};
use qxtui::render::status_line::{StatusItem, StatusLine};
use qxtui::render::{Anchor, CellBuffer, TextStyle};
use qxtui::terminal::{HeadlessTerminal, Key, KeyEvent, Terminal, Waker};
use qxtui::text::syntax::{SyntaxLines, for_name};
use qxtui::widgets::{
    BarButton, Container, Finder, FinderItem, FinderPreview, Label, Menu, MenuBar, Modal, Picker,
    Prompt, Setting, SettingsSection, SettingsView, Suggestion, TabStrip, TextField, TreeItem,
    TreeView,
};
use rustix::fs::{MemfdFlags, SealFlags};
use rustix::net::{
    AddressFamily, RecvAncillaryBuffer, RecvFlags, SendAncillaryBuffer, SendAncillaryMessage,
    SendFlags, SocketAddrUnix, SocketType,
};

struct Counting;

thread_local! {
    // by thread, so that tests running beside each other don't count each other's
    static ALLOCATIONS: Cell<u64> = const { Cell::new(0) };
}

fn count() {
    // a thread that is ending has no counter left, and no test running
    let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
}

// SAFETY: every call is the system allocator's, with the same arguments.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: the caller's promises are System's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: as above.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

fn allocations(run: impl FnOnce()) -> u64 {
    let before = ALLOCATIONS.get();
    run();
    ALLOCATIONS.get() - before
}

#[test]
fn a_status_line_that_fits_is_painted_without_allocating() {
    let item = |text: &str, priority| StatusItem { priority, ..StatusItem::new(text) };
    let left = [item(" NORMAL ", 10), item("", 3), item(" a.cs ", 9)];
    let right = [item("Ln 1, Col 1 ", 8), item("C# ", 4)];
    let line = StatusLine { left: &left, right: &right, ..StatusLine::default() };
    let mut buf = CellBuffer::new(40, 1);
    let clip = Rect::new(0, 0, 40, 1);
    line.paint(&mut buf, clip, 0, 0, 40);
    let made = allocations(|| {
        for _ in 0..100 {
            line.paint(&mut buf, clip, 0, 0, 40);
        }
    });
    assert_eq!(made, 0);
}

#[test]
fn typing_inside_a_word_is_highlighted_without_allocating() {
    let mut doc: Vec<String> = (0..100).map(|i| format!("int line{i} = {i}; // row")).collect();
    let mut lines = SyntaxLines::new(for_name("cs"), doc.len());
    lines.ensure(100, |i| &doc[i]);
    // the two versions of the line: the same tokens, one letter apart
    let versions = ["int xy5 = 5;", "int xz5 = 5;"];
    let mut made = 0;
    for round in 0..4 {
        versions[round % 2].clone_into(&mut doc[5]);
        made = allocations(|| {
            lines.edit(5, 0, 0);
            lines.ensure(100, |i| &doc[i]);
        });
    }
    assert_eq!(made, 0);
}

#[derive(Default)]
struct Game {
    held: usize,
}

impl App for Game {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, (): ()) {}
}

#[test]
fn keys_held_going_down_and_up_are_taken_without_allocating() {
    let (mut ui, mut app) = (Ui::new(20, 4), Game::default());
    ui.root(Label::new("x"));
    let terminal = HeadlessTerminal::new(Size { w: 20, h: 4 }).unwrap();
    let term = terminal.handle();
    ui.connect(terminal).unwrap();
    ui.key_releases(true);
    ui.turn(&mut app);
    term.input(b"\x1b[?31u");
    ui.turn(&mut app);
    // twelve go down together, repeat and come up again
    let keys = |kind: u8| (0..12).map(|k| format!("\x1b[{};1:{kind}u", 97 + k)).collect::<String>();
    let steps = [keys(1), keys(2), keys(3)];
    let mut made = 0;
    for round in 0..9 {
        term.input(steps[round % 3].as_bytes());
        made = made * u64::from(round % 3 != 0) + allocations(|| ui.turn(&mut app));
        app.held = app.held.max(ui.keys().count());
    }
    assert_eq!((app.held, made), (12, 0));
}

#[test]
fn whole_frames_of_a_tree_a_field_and_a_modal_are_drawn_without_allocating() {
    let (mut ui, mut app) = (Ui::new(80, 24), Game::default());
    let root = ui.root(Container::column());
    let filter = ui.add(root, TextField::new().placeholder("filter"));
    let mut notes = TreeItem::new(0, "notes");
    notes.children = (1..40).map(|i| TreeItem::new(i, format!("note {i}"))).collect();
    let tree = ui.add(root, TreeView::new(notes).grow(1.0));
    let mut modal = Modal::new("New note").chip("ok").chip("cancel");
    modal.body_rows = 1;
    let modal = ui.open(modal);
    let name = ui.add(modal, TextField::new().placeholder("name"));
    ui.focus(name);
    let mut out = Vec::with_capacity(1 << 20);
    for _ in 0..3 {
        ui.invalidate_all();
        ui.frame(&mut app, &mut out);
    }
    // one with nothing new, then one that paints the three again
    let steady = allocations(|| {
        for _ in 0..100 {
            out.clear();
            ui.frame(&mut app, &mut out);
        }
    });
    let painted = allocations(|| {
        for _ in 0..100 {
            out.clear();
            ui.invalidate(filter);
            ui.invalidate(tree);
            ui.invalidate(name);
            ui.frame(&mut app, &mut out);
        }
    });
    assert_eq!((steady, painted), (0, 0));
}

#[test]
fn whole_frames_under_a_toast_are_drawn_without_allocating() {
    let (mut ui, mut app) = (Ui::new(80, 24), Game::default());
    let root = ui.root(Container::column());
    let name = ui.add(root, TextField::new().placeholder("name"));
    ui.set_toast_area(|_, screen| Rect::new(10, 0, screen.w - 10, screen.h));
    ui.toast("saved the notes of the last week, which are too many for a single line of a toast");
    let mut out = Vec::with_capacity(1 << 20);
    for _ in 0..3 {
        ui.invalidate_all();
        ui.frame(&mut app, &mut out);
    }
    assert_eq!(ui.overlay_count(), 1);
    // one with nothing new, one that paints the page and one that paints all
    let steady = allocations(|| {
        for _ in 0..100 {
            out.clear();
            ui.frame(&mut app, &mut out);
        }
    });
    let page = allocations(|| {
        for _ in 0..100 {
            out.clear();
            ui.invalidate(name);
            ui.frame(&mut app, &mut out);
        }
    });
    let painted = allocations(|| {
        for _ in 0..100 {
            out.clear();
            ui.invalidate_all();
            ui.frame(&mut app, &mut out);
        }
    });
    assert_eq!((steady, page, painted), (0, 0, 0));
}

#[test]
fn whole_frames_of_a_long_list_and_a_prompt_are_drawn_without_allocating() {
    let (mut ui, mut app) = (Ui::new(80, 24), Game::default());
    ui.root(Label::new("x"));
    let items = (0..100_000).map(|i| format!("item {i}")).collect();
    let list = ui.open(Picker::new("pick", items).search(|query, items: &[String], out| {
        let held = items.iter().enumerate().filter(|(_, item)| item.contains(query));
        out.extend(held.map(|(i, _)| i as u32));
    }));
    let prompt = ui.open(Prompt::new("name", "a name"));
    let mut out = Vec::with_capacity(1 << 20);
    for _ in 0..3 {
        ui.invalidate_all();
        ui.frame(&mut app, &mut out);
    }
    let steady = allocations(|| {
        for _ in 0..100 {
            out.clear();
            ui.frame(&mut app, &mut out);
        }
    });
    let painted = allocations(|| {
        for _ in 0..100 {
            out.clear();
            ui.invalidate(list);
            ui.invalidate(prompt);
            ui.frame(&mut app, &mut out);
        }
    });
    assert_eq!((steady, painted), (0, 0));
}

#[test]
fn whole_frames_of_a_settings_page_are_drawn_without_allocating() {
    let (mut ui, mut app) = (Ui::new(100, 30), Game::default());
    ui.root(Label::new("x"));
    let items = (0..40)
        .map(|i| {
            let title = format!("Setting {i}");
            let setting = match i % 4 {
                0 => Setting::toggle(title, |_: &Game| true, |_| ()),
                1 => Setting::choice(title, ["Top", "Bottom", "Off"], |_: &Game| 1, |_| ()),
                2 => Setting::number(title, 0..=1000, |_: &Game| 7, |_| ()).unit("ms"),
                _ => Setting::action(title, "Edit…", || ()),
            };
            setting.description("What it does, said at some length so that it is wrapped.")
        })
        .collect();
    let page = ui.open(SettingsView::new("Settings", vec![SettingsSection::new("All", items)]));
    let mut out = Vec::with_capacity(1 << 20);
    for _ in 0..3 {
        ui.invalidate_all();
        ui.frame(&mut app, &mut out);
    }
    let steady = allocations(|| {
        for _ in 0..100 {
            out.clear();
            ui.frame(&mut app, &mut out);
        }
    });
    let painted = allocations(|| {
        for _ in 0..100 {
            out.clear();
            ui.invalidate(page);
            ui.frame(&mut app, &mut out);
        }
    });
    assert_eq!((steady, painted), (0, 0));
}

#[test]
fn whole_frames_of_a_finder_with_a_long_list_and_a_preview_are_drawn_without_allocating() {
    let (mut ui, mut app) = (Ui::new(120, 30), Game::default());
    ui.root(Label::new("x"));
    ui.hold_jobs();
    let mut finder = Finder::new("Files").preview(|item, _| {
        let language = Some("x.cs".to_owned());
        let text = format!("var found = \"{}\"; // here", item.text);
        Some(FinderPreview { language, line: Some(0), ..FinderPreview::new(text) })
    });
    finder.set_items((0..100_000).map(|i| FinderItem::new(format!("src/item{i}.cs"))).collect());
    let finder = ui.open(finder);
    let mut out = Vec::with_capacity(1 << 20);
    ui.frame(&mut app, &mut out);
    // a query, so that the matched letters are lit
    ui.dispatch_key(&mut app, &KeyEvent::of_char('7'));
    for _ in 0..4 {
        ui.frame(&mut app, &mut out);
        ui.run_held_jobs();
    }
    ui.invalidate_all();
    ui.frame(&mut app, &mut out);
    let steady = allocations(|| {
        for _ in 0..100 {
            out.clear();
            ui.frame(&mut app, &mut out);
        }
    });
    let painted = allocations(|| {
        for _ in 0..100 {
            out.clear();
            ui.invalidate(finder);
            ui.frame(&mut app, &mut out);
        }
    });
    assert_eq!((steady, painted), (0, 0));
}

#[test]
fn a_menu_bar_and_a_tab_strip_are_drawn_without_allocating() {
    let (mut ui, mut app) = (Ui::new(60, 10), Game::default());
    let root = ui.root(Container::column());
    let mut bar = MenuBar::new([Menu::new("File", |_| Vec::new())]);
    bar.search = Some("a search box with a long label".into());
    bar.leading = vec![BarButton::new("←")];
    bar.trailing = vec![BarButton::new("◧")];
    let bar = ui.add(root, bar);
    let mut strip = TabStrip::new((0..20).map(|i| format!("file{i}.rs")));
    (strip.closable, strip.addable) = (true, true);
    let strip = ui.add(root, strip);
    let mut out = Vec::with_capacity(1 << 20);
    for _ in 0..3 {
        ui.invalidate_all();
        ui.frame(&mut app, &mut out);
    }
    let painted = allocations(|| {
        for i in 0..100 {
            out.clear();
            ui.invalidate(bar);
            ui.get_mut(strip).expect("a live strip").set_selected(i % 20);
            ui.frame(&mut app, &mut out);
        }
    });
    assert_eq!(painted, 0);
}

/// Two addresses over its rows, the second new to the row at every other frame.
struct Linked(usize);

impl Styled for Linked {}

impl Widget<Game> for Linked {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Game>, canvas: &mut Canvas<'_>) {
        self.0 += 1;
        canvas.fill(Color::DEFAULT);
        for y in 0..canvas.height() {
            let address = ["https://one.example/a b", "https://two.example"][self.0 % 2];
            canvas.link(0, y, canvas.width() / 2, "https://one.example/a b");
            canvas.link(canvas.width() / 2, y, canvas.width(), address);
        }
    }
}

#[test]
fn whole_frames_with_links_are_drawn_without_allocating() {
    let (mut ui, mut app) = (Ui::new(80, 24), Game::default());
    let root = ui.root(Container::column());
    let linked = ui.add(root, Linked(0));
    ui.style_mut(linked).unwrap().grow = 1.0;
    let mut out = Vec::with_capacity(1 << 20);
    for _ in 0..4 {
        ui.invalidate_all();
        ui.frame(&mut app, &mut out);
    }
    let painted = allocations(|| {
        for _ in 0..100 {
            out.clear();
            ui.invalidate_all();
            ui.frame(&mut app, &mut out);
            assert!(!out.is_empty());
        }
    });
    assert_eq!(painted, 0);
}

/// Rows of characters of several code points, moving a column in every frame.
struct Faces(u32);

impl Styled for Faces {}

impl Widget<Game> for Faces {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Game>, canvas: &mut Canvas<'_>) {
        self.0 += 1;
        for y in 0..8 {
            let text = "❤\u{FE0F} 👨\u{200D}👩\u{200D}👧 👍🏽 🇩🇪 e\u{301}";
            canvas.text((self.0 % 7) as i32, y, text, TextStyle::default());
        }
    }
}

#[test]
fn whole_frames_of_characters_already_known_are_drawn_without_allocating() {
    let (mut ui, mut app) = (Ui::new(80, 24), Game::default());
    let root = ui.root(Container::column());
    let faces = ui.add(root, Faces(0));
    ui.style_mut(faces).unwrap().grow = 1.0;
    let mut out = Vec::with_capacity(1 << 20);
    for _ in 0..16 {
        ui.invalidate_all();
        ui.frame(&mut app, &mut out);
    }
    let painted = allocations(|| {
        for _ in 0..100 {
            out.clear();
            ui.invalidate_all();
            ui.frame(&mut app, &mut out);
            assert!(!out.is_empty());
        }
    });
    assert_eq!(painted, 0);
}

/// A web of lines and dots that moves and is looked at from elsewhere in every frame, and the
/// names of some dots, which move along.
struct Web(Points, Marks, u32);

impl Web {
    fn new() -> Self {
        let mut web = Self(Points::new(), Marks::new(), 0);
        web.0.edit().extend((0..400_u16).map(|n| [f32::from(n % 20), f32::from(n / 20)]));
        let (width, ink) = (Measure::zoomed(0.2, 0.5, 2.0), Color::rgb(90, 100, 110));
        web.1.edit().extend((0..900_u32).map(|n| Mark::line(n % 400, n * 7 % 400, width, ink)));
        web.1.edit().extend((0..400_u32).map(|n| Mark::disc(n, Measure::fixed(0.5), ink)));
        web
    }
}

impl Styled for Web {}

impl Widget<Game> for Web {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Game>, canvas: &mut Canvas<'_>) {
        self.2 += 1;
        self.0.edit()[(self.2 % 400) as usize][0] += 0.5;
        self.1.edit()[0].alpha = self.2 as u8;
        let zoom = 1.0 + (self.2 % 30) as f32 / 10.0;
        let ground = Color::rgb(10, 12, 14);
        canvas.fill(ground);
        let camera = Camera { x: 2.0, y: 3.0, zoom };
        canvas.drawing(canvas.bounds(), (&self.0, &self.1), camera, ground);
        let style = TextStyle { bg: ground, ..TextStyle::default() };
        let [mut x, y] = canvas.units().cells([2.0, 3.0]);
        x += (self.2 % 40) as f32 / 16.0;
        for (name, row) in ["one", "two words", "界 wide"].iter().zip(0_u8..) {
            canvas.free_text([x + 9.0, y + f32::from(row)], name, style, Anchor::Middle);
        }
    }
}

#[test]
fn whole_frames_of_a_drawing_in_braille_are_drawn_without_allocating() {
    let (mut ui, mut app) = (Ui::new(80, 24), Game::default());
    let root = ui.root(Container::column());
    let web = ui.add(root, Web::new());
    ui.style_mut(web).unwrap().grow = 1.0;
    let mut out = Vec::with_capacity(1 << 20);
    let mut turn = || {
        out.clear();
        ui.invalidate_all();
        ui.frame(&mut app, &mut out);
        assert!(!out.is_empty());
    };
    // once at every zoom, for the frame of most bytes
    (0..60).for_each(|_| turn());
    assert_eq!(allocations(|| (0..100).for_each(|_| turn())), 0);
}

/// The least a terminal gives a buffer for its drawings, in bytes.
const DRAWN: u32 = 1_573_120;

/// Talks with an app as a terminal does that takes the screen from shared memory
/// (docs/PICTURE-PROTOCOL.md, annex A), and with it shapes, drawings, free texts and what glides
/// if it `draws`. Tells of every frame once its buffer is free again: how many marks its first
/// drawing has, and how many free texts there are.
fn take_cells(listener: &OwnedFd, frames: &Sender<[u32; 2]>, draws: bool) {
    let app = rustix::net::accept(listener).unwrap();
    let say = |kind: u32, body: &[u32], attached: &[OwnedFd]| {
        let head = [8 + body.len() as u32 * 4, kind | (attached.len() as u32) << 16];
        let bytes: Vec<u8> = head.iter().chain(body).flat_map(|n| n.to_le_bytes()).collect();
        let attached: Vec<_> = attached.iter().map(AsFd::as_fd).collect();
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(3))];
        let mut control = SendAncillaryBuffer::new(&mut space);
        assert!(control.push(SendAncillaryMessage::ScmRights(&attached)));
        let sent =
            rustix::net::sendmsg(&app, &[IoSlice::new(&bytes)], &mut control, SendFlags::NOSIGNAL);
        // the app may just have gone
        let _ = sent;
    };
    let mut read = [0; 4096];
    let (mut buffers, mut shapes, mut drawings) = (Vec::new(), 0, 0);
    loop {
        let into = &mut [IoSliceMut::new(&mut read)];
        let mut none = RecvAncillaryBuffer::default();
        let got = match rustix::net::recvmsg(&app, into, &mut none, RecvFlags::empty()) {
            // the app closed with a reply unread: said once, before what is still queued
            Err(rustix::io::Errno::CONNRESET) => continue,
            got => got.unwrap(),
        };
        let words = read[..got.bytes].as_chunks::<4>().0.iter().map(|n| u32::from_le_bytes(*n));
        match words.collect::<Vec<_>>()[..] {
            [] => return,
            [_, 0x0001, ..] => {
                let features = 4 | 16 | if draws { 64 | 128 | 256 | 512 } else { 0 };
                say(0x8001, &[1, features, 1 << 28, 0, 4096, 4096, 64, 0, 0, 0, 0, 0], &[])
            }
            [_, 0x0005, generation, w, h, ..] => {
                let (offset, stride) = (16, w * 12);
                shapes = (offset + stride * h + w * h * 8 + h * 32).next_multiple_of(8);
                drawings = shapes + 8 + 256 * 40;
                let len = if draws { drawings + DRAWN } else { shapes };
                let memory = |len: u32| {
                    let flags = MemfdFlags::ALLOW_SEALING | MemfdFlags::CLOEXEC;
                    let fd = rustix::fs::memfd_create("qxtui-test", flags).unwrap();
                    rustix::fs::ftruncate(&fd, len.into()).unwrap();
                    rustix::fs::fcntl_add_seals(&fd, SealFlags::SHRINK | SealFlags::GROW).unwrap();
                    fd
                };
                buffers = vec![memory(len), memory(len), memory(4096)];
                let body = [0, generation, 2, 4, w, h, 1, stride, offset, 0, 0, 0, len, 0, 4096, 0];
                let more = [shapes, 0, 256, 0, drawings, 0, DRAWN, 0];
                let body = [&body[..], if draws { &more } else { &[] }].concat();
                say(0x8002, &body, &buffers);
            }
            [_, 0x0006, generation, buffer, low, high, ..] => {
                let read = |at: u32| {
                    let mut word = [0; 4];
                    rustix::io::pread(&buffers[buffer as usize], &mut word, at.into()).unwrap();
                    u32::from_le_bytes(word)
                };
                let mut there = [0; 2];
                if draws {
                    let kinds = (0..read(shapes)).map(|n| read(shapes + 16 + n * 40) & 0xFF);
                    there = [read(drawings + 16), kinds.filter(|kind| *kind == 7).count() as u32];
                }
                say(0x8005, &[0, generation, buffer, 0, low, high], &[]);
                let _ = frames.send(there);
            }
            _ => {}
        }
    }
}

#[test]
fn frames_in_shared_memory_are_written_and_told_of_without_allocating() {
    assert_eq!(allocated_for_shared_frames(false), 0);
}

#[test]
fn drawings_go_into_shared_memory_without_allocating() {
    assert_eq!(allocated_for_shared_frames(true), 0);
}

/// How often a hundred frames allocated that went to [`take_cells`], once all is made.
fn allocated_for_shared_frames(draws: bool) -> u64 {
    let name = format!("qxtui-alloc-{}-{draws}", std::process::id());
    let path = std::env::temp_dir().join(name);
    let _ = std::fs::remove_file(&path);
    let listener = rustix::net::socket(AddressFamily::UNIX, SocketType::SEQPACKET, None).unwrap();
    rustix::net::bind(&listener, &SocketAddrUnix::new(&path).unwrap()).unwrap();
    rustix::net::listen(&listener, 1).unwrap();
    let (frame, frames) = channel();
    let terminal = std::thread::spawn(move || take_cells(&listener, &frame, draws));

    let (mut ui, mut app) = (Ui::new(60, 14), Game::default());
    let root = ui.root(Container::column());
    let strip = ui.add(root, TabStrip::new((0..20).map(|i| format!("file{i}.rs"))));
    let linked = ui.add(root, Linked(0));
    ui.style_mut(linked).unwrap().grow = 1.0;
    let web = draws.then(|| ui.add(root, Web::new()));
    if let Some(web) = web {
        ui.style_mut(web).unwrap().grow = 1.0;
    }
    let rows = (1..40).map(|n| TreeItem::new(n, format!("row {n}")));
    let rows = rows.fold(TreeItem::new(0, "root"), TreeItem::child);
    let tree = ui.add(root, TreeView::new(rows).without_root().height(4));
    ui.focus(tree);
    let screen = HeadlessTerminal::new(Size { w: 60, h: 14 }).unwrap();
    let term = screen.handle();
    ui.connect(screen).unwrap();
    ui.turn(&mut app);
    let address = format!("1;{};unix:{}", "0".repeat(32), path.display());
    let address: String = address.bytes().map(|b| format!("{b:02x}")).collect();
    term.input(format!("\x1bP>|foot(1.2)\x1b\\\x1bP1+r7a656d6573={address}\x1b\\").as_bytes());

    let mut made = 0;
    let end = Instant::now() + Duration::from_secs(10);
    for i in 0..120 {
        ui.get_mut(strip).unwrap().set_selected(i % 20);
        ui.invalidate(linked);
        // its rows scroll, and the mark of the current one goes along
        ui.dispatch_key(&mut app, &KeyEvent::of(if i / 30 % 2 == 0 { Key::Down } else { Key::Up }));
        web.into_iter().for_each(|web| ui.invalidate(web));
        // the first ones make what the later ones use
        made *= u64::from(i > 20);
        let there = loop {
            assert!(Instant::now() < end, "frame {i} never came");
            if let Ok(there) = frames.try_recv() {
                break there;
            }
            made += allocations(|| ui.turn(&mut app));
            std::thread::sleep(Duration::from_micros(100));
        };
        assert!(i <= 20 || there == if draws { [1300, 3] } else { [0; 2] }, "{i}: {there:?}");
    }
    drop(ui);
    terminal.join().unwrap();
    let _ = std::fs::remove_file(&path);
    made
}

#[test]
fn a_field_s_suggestions_are_drawn_without_allocating() {
    let (mut ui, mut app) = (Ui::new(40, 12), Game::default());
    let root = ui.root(Container::column());
    let words = |_: &Game, text: &str| {
        let longer = ["apple", "apricot and a label far wider than the field is"];
        longer.iter().map(|word| Suggestion::from(format!("{text}{word}"))).collect()
    };
    let field = ui.add(root, TextField::new().suggest(words));
    ui.focus(field);
    let terminal = HeadlessTerminal::new(Size { w: 40, h: 12 }).unwrap();
    let term = terminal.handle();
    ui.connect(terminal).unwrap();
    term.input(b"a");
    ui.turn(&mut app);
    let mut out = Vec::with_capacity(1 << 20);
    for _ in 0..3 {
        ui.invalidate_all();
        ui.frame(&mut app, &mut out);
    }
    assert_eq!(ui.get(field).map(|f| f.suggestions().len()), Some(2), "no list to draw");
    let painted = allocations(|| {
        for _ in 0..100 {
            out.clear();
            ui.invalidate_all();
            ui.frame(&mut app, &mut out);
        }
    });
    assert_eq!(painted, 0);
}

/// A headless terminal whose writer stops at a frame with [`STUCK`] in it while the gate is
/// shut.
const STUCK: &str = "ZQXJ";

struct Slow {
    inner: HeadlessTerminal,
    gate: Arc<Mutex<()>>,
    /// Told of each write: whether it is the one that stops.
    writing: Sender<bool>,
}

struct Gated(Box<dyn Write + Send>, Arc<Mutex<()>>, Sender<bool>);

impl Write for Gated {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let stuck = bytes.windows(STUCK.len()).any(|at| at == STUCK.as_bytes());
        _ = self.2.send(stuck);
        if stuck {
            drop(self.1.lock().unwrap_or_else(PoisonError::into_inner));
        }
        self.0.write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

impl Terminal for Slow {
    fn size(&self) -> Size {
        self.inner.size()
    }

    fn enter(&mut self) -> std::io::Result<()> {
        self.inner.enter()
    }

    fn exit(&mut self, keep_screen: bool) -> std::io::Result<()> {
        self.inner.exit(keep_screen)
    }

    fn writer(&self) -> Box<dyn Write + Send> {
        Box::new(Gated(self.inner.writer(), self.gate.clone(), self.writing.clone()))
    }

    fn read(&mut self, into: &mut [u8]) -> usize {
        self.inner.read(into)
    }

    fn wait(&mut self, limit: Option<Duration>) {
        self.inner.wait(limit);
    }

    fn waker(&self) -> Waker {
        self.inner.waker()
    }

    fn take_resize(&mut self) -> bool {
        self.inner.take_resize()
    }

    fn resize_pending(&self) -> bool {
        self.inner.resize_pending()
    }
}

#[test]
fn a_frame_made_while_the_writer_is_behind_allocates_nothing() {
    let (mut ui, mut app) = (Ui::new(40, 12), Game::default());
    let root = ui.root(Container::column());
    let label = ui.add(root, Label::new("behind"));
    let gate = Arc::new(Mutex::new(()));
    let inner = HeadlessTerminal::new(Size { w: 40, h: 12 }).unwrap();
    let (writing, written) = channel();
    ui.connect(Slow { inner, gate: gate.clone(), writing }).unwrap();
    let mut out = Vec::with_capacity(1 << 20);
    // what connecting wrote is out of the way: a writer still busy with it would have the
    // screen held before the frame that is counted
    while written.recv_timeout(Duration::from_millis(100)).is_ok() {}
    ui.frame(&mut app, &mut out);
    let shut = gate.lock().unwrap();
    // its frame is now the writer's, which cannot finish it
    ui.invalidate_all();
    ui.get_mut(label).expect("added above").set_text(STUCK);
    ui.turn(&mut app);
    while !written.recv_timeout(Duration::from_secs(10)).expect("the writer never wrote") {}
    out.clear();
    ui.get_mut(label).expect("added above").set_text("behind still");
    let painted = allocations(|| {
        ui.frame(&mut app, &mut out);
    });
    drop(shut);
    assert!(!out.is_empty(), "no frame was made");
    assert_eq!(painted, 0);
}
