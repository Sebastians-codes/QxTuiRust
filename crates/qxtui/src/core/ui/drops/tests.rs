use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use super::*;
use crate::anim::Clock;
use crate::core::canvas::Canvas;
use crate::core::{Cx, Flags, Styled, Widget};
use crate::geom::Size;
use crate::terminal::{HeadlessHandle, HeadlessTerminal};
use crate::widgets::Container;

type Log = Rc<RefCell<Vec<String>>>;

struct Quiet {
    pastes: Log,
}

impl App for Quiet {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, (): ()) {}

    fn on_paste(&mut self, _ui: &mut Ui<Self>, text: &str) -> bool {
        self.pastes.borrow_mut().push(text.to_owned());
        true
    }
}

/// Takes what is dragged from outside when `takes`, asking to move it.
struct Target {
    name: char,
    log: Log,
    takes: bool,
    kind: Option<&'static str>,
}

impl Styled for Target {}

impl Widget<Quiet> for Target {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Quiet>, _canvas: &mut Canvas<'_>) {}

    fn drag_over(&mut self, _cx: &mut Cx<'_, Quiet, ()>, drag: &mut Drag, at: Point) -> DropEffect {
        assert!(drag.offer().is_none_or(|offer| offer.data().is_none()) && drag.has_files());
        self.log.borrow_mut().push(format!("over {} {},{}", self.name, at.x, at.y));
        if let Some(kind) = self.kind {
            drag.want(kind);
        }
        if self.takes { DropEffect::Move } else { DropEffect::None }
    }

    fn drag_leave(&mut self, _cx: &mut Cx<'_, Quiet, ()>, _drag: &Drag) {
        self.log.borrow_mut().push(format!("leave {}", self.name));
    }

    fn dropped(&mut self, _cx: &mut Cx<'_, Quiet, ()>, drag: &Drag, at: Point, how: DropEffect) {
        let Some(offer) = drag.offer() else {
            let line = format!("drop {} {how:?} {:?}", self.name, drag.files());
            return self.log.borrow_mut().push(line);
        };
        let data = String::from_utf8_lossy(offer.data().unwrap()).into_owned();
        let paths = offer.paths();
        if offer.is_pasted() {
            let line = format!("pasted {} {},{}", offer.is_placed(), at.x, at.y);
            self.log.borrow_mut().push(line);
        }
        self.log.borrow_mut().push(format!("drop {} {how:?} {data:?} {paths:?}", self.name));
    }
}

/// `a` on the left ten columns, which takes nothing; `b` on the right ten, which does.
struct Rig {
    ui: Ui<Quiet>,
    app: Quiet,
    terminal: HeadlessHandle,
    log: Log,
    /// What the source of a drag heard of its moves.
    moved: Log,
    b: WidgetId,
}

impl Rig {
    fn new() -> Self {
        Self::wanting(None)
    }

    fn wanting(kind: Option<&'static str>) -> Self {
        let log = Log::default();
        let mut ui = Ui::new(20, 4);
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        let root = ui.root(Container::row());
        let mut add = |name, takes| {
            let id = ui.add(root, Target { name, log: log.clone(), takes, kind });
            ui.style_mut(id).unwrap().grow = 1.0;
            WidgetId::from(id)
        };
        let (_, b) = (add('a', false), add('b', true));
        let terminal = HeadlessTerminal::new(Size { w: 20, h: 4 }).unwrap();
        let handle = terminal.handle();
        ui.connect(terminal).unwrap();
        ui.accept_drops(true);
        ui.drops.local = Some(true);
        let app = Quiet { pastes: Log::default() };
        let mut rig = Self { ui, app, terminal: handle, log, moved: Log::default(), b };
        rig.turn();
        rig
    }

    fn turn(&mut self) -> String {
        self.ui.turn(&mut self.app);
        self.ui.drain();
        String::from_utf8_lossy(&self.terminal.take_output()).into_owned()
    }

    /// Sends `bodies` as sequences of the protocol: what was answered, and what was heard.
    fn say(&mut self, bodies: &[&str]) -> (Vec<String>, Vec<String>) {
        for body in bodies {
            self.terminal.input(format!("\x1b]72;{body}\x1b\\").as_bytes());
        }
        let out = self.turn();
        let answers = out
            .split("\x1b]72;")
            .skip(1)
            .map(|rest| rest.split("\x1b\\").next().unwrap_or("").to_owned());
        (answers.collect(), std::mem::take(&mut self.log.borrow_mut()))
    }
}

const LIST: &str = "text/plain text/uri-list";

/// "file:///tmp/a%20b\r\n" in base64.
const DATA: &str = "ZmlsZTovLy90bXAvYSUyMGINCg==";

#[test]
fn a_drag_from_outside_is_answered_dropped_and_handed_over() {
    let mut rig = Rig::new();
    let (said, heard) = rig.say(&[&format!("t=m:x=2:y=1:o=3;{LIST}")]);
    assert_eq!(said, ["t=m:o=0"]);
    assert_eq!(heard, ["over a 2,1"]);

    let (said, heard) = rig.say(&["t=m:x=14:y=1:o=3"]);
    assert_eq!(said, ["t=m:o=2;text/uri-list"]);
    assert_eq!(heard, ["over b 4,1"]);
    // the same answer is not given twice
    assert_eq!(rig.say(&["t=m:x=15:y=1:o=3"]).0, [""; 0]);

    let (said, heard) = rig.say(&[&format!("t=M:x=15:y=1:o=3;{LIST}")]);
    assert_eq!(said, ["t=r:x=2"]);
    assert_eq!(heard, ["over b 5,1", "leave b"]);
    assert!(rig.ui.drag().is_none());

    let (said, heard) = rig.say(&[&format!("t=r:x=2;{DATA}"), "t=r:x=2"]);
    assert_eq!(said, ["t=r:o=2"]);
    let want = r#"drop b Move "file:///tmp/a%20b\r\n" ["/tmp/a b"]"#;
    assert_eq!(heard, [want]);
}

#[test]
fn another_machines_paths_name_no_files_here() {
    let mut rig = Rig::new();
    rig.ui.drops.local = Some(false);
    rig.say(&[&format!("t=M:x=14:y=1:o=3;{LIST}")]);
    let (_, heard) = rig.say(&[&format!("t=r:x=2;{DATA}"), "t=r:x=2"]);
    assert_eq!(heard, [r#"drop b Move "file:///tmp/a%20b\r\n" []"#]);
}

#[test]
fn a_drag_that_may_only_be_copied_is_not_moved() {
    let mut rig = Rig::new();
    let (said, _) = rig.say(&[&format!("t=m:x=14:y=1:o=1;{LIST}")]);
    assert_eq!(said, ["t=m:o=1;text/uri-list"]);
}

#[test]
fn a_widget_may_want_another_kind_than_the_files() {
    let mut rig = Rig::wanting(Some("text/plain"));
    let (said, _) = rig.say(&[&format!("t=m:x=14:y=1:o=3;{LIST}")]);
    assert_eq!(said, ["t=m:o=2;text/plain"]);
    assert_eq!(rig.say(&[&format!("t=M:x=14:y=1:o=3;{LIST}")]).0, ["t=r:x=1"]);
}

#[test]
fn leaving_and_broken_drops_leave_nothing_behind() {
    let mut rig = Rig::new();
    let over = format!("t=m:x=14:y=1:o=3;{LIST}");
    rig.say(&[&over]);
    let (said, heard) = rig.say(&["t=m:x=-1:y=-1"]);
    assert_eq!((said, heard), (vec![], vec!["leave b".to_owned()]));
    assert!(rig.ui.drag().is_none());

    // the data can't be had
    rig.say(&[&format!("t=M:x=14:y=1:o=3;{LIST}")]);
    let (said, heard) = rig.say(&["t=R:x=2;EIO", "t=r:x=2;eHg=", "t=r:x=2"]);
    assert_eq!((said, heard), (vec!["t=r:o=0".to_owned()], vec![]));

    // let go where nothing takes it
    let (said, _) = rig.say(&[&format!("t=M:x=2:y=1:o=3;{LIST}")]);
    assert_eq!(said.last().unwrap(), "t=r:o=0");

    // another drag comes before the data of the last
    rig.say(&[&format!("t=M:x=14:y=1:o=3;{LIST}")]);
    let (said, heard) = rig.say(&[&over]);
    assert_eq!(said, ["t=r:o=0", "t=m:o=2;text/uri-list"]);
    assert_eq!(heard, ["over b 4,1"]);

    // the pointer reports again: that drag ended without a word, and a release among its
    // reports drops nothing
    rig.terminal.input(b"\x1b[<0;15;2m");
    let (said, heard) = rig.say(&[]);
    assert_eq!((said, heard), (vec!["t=m:o=0".to_owned()], vec!["leave b".to_owned()]));
}

#[test]
fn the_target_may_be_gone_when_the_data_comes() {
    let mut rig = Rig::new();
    rig.say(&[&format!("t=M:x=14:y=1:o=3;{LIST}")]);
    rig.ui.remove(rig.b);
    let (said, heard) = rig.say(&[&format!("t=r:x=2;{DATA}"), "t=r:x=2"]);
    assert_eq!((said, heard), (vec!["t=r:o=0".to_owned()], vec![]));
}

#[test]
fn drops_are_asked_for_and_given_up() {
    let mut rig = Rig::new();
    rig.ui.accept_drops(false);
    assert!(rig.turn().contains("\x1b]72;t=A\x1b\\"));
    assert_eq!(rig.say(&[&format!("t=m:x=14:y=1:o=3;{LIST}")]), (vec![], vec![]));
    rig.ui.accept_drops(true);
    assert!(rig.turn().contains("\x1b]72;t=a\x1b\\"));
    // a terminal is given back without them
    let terminal = rig.terminal.clone();
    drop(rig);
    let out = String::from_utf8_lossy(&terminal.take_output()).into_owned();
    assert!(out.contains("\x1b]72;t=A\x1b\\"), "{out:?}");
}

#[test]
fn a_press_is_told_to_the_desktop_where_a_paste_may_stand_for_a_drop() {
    let mut rig = Rig::new();
    rig.terminal.input(b"\x1b[<0;15;2M\x1b[<32;16;2M\x1b[<0;16;2m");
    rig.turn();
    assert_eq!(rig.terminal.take_pressed(), [Point::new(14, 1)]);
    rig.ui.accept_drops(false);
    rig.terminal.input(b"\x1b[<0;15;2M\x1b[<0;15;2m");
    rig.turn();
    assert_eq!(rig.terminal.take_pressed(), []);
}

#[test]
fn pasted_files_are_offered_as_a_drop() {
    let dir = std::env::temp_dir().join(format!("qxtui-drops-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("it's one");
    std::fs::write(&file, "").unwrap();
    let quoted = format!("'{}/it'\\''s one' ", dir.display());
    let mut rig = Rig::new();
    let paste = |rig: &mut Rig, text: &str| {
        rig.terminal.input(format!("\x1b[200~{text}\x1b[201~").as_bytes());
        rig.turn();
        let heard = std::mem::take(&mut *rig.log.borrow_mut());
        (heard, std::mem::take(&mut *rig.app.pastes.borrow_mut()))
    };

    // over `a`, which takes nothing: it stays a paste
    rig.terminal.input(b"\x1b[<35;3;2M");
    rig.turn();
    assert_eq!(paste(&mut rig, &quoted).1, std::slice::from_ref(&quoted));

    // let go over `b`, of which the terminal says nothing
    rig.terminal.point_at(Some(Point::new(14, 1)));
    let (heard, pastes) = paste(&mut rig, &quoted);
    assert_eq!(pastes, [""; 0]);
    let drop = heard.iter().find(|line| line.starts_with("drop b Copy")).unwrap();
    assert!(drop.ends_with(&format!("[{file:?}]")), "{drop}");
    assert!(heard.iter().any(|line| line == "pasted true 4,1"), "{heard:?}");

    // a pointer that hasn't left where the terminal last saw it dragged nothing here
    rig.terminal.input(b"\x1b[<35;15;2M");
    rig.turn();
    rig.log.borrow_mut().clear();
    assert_eq!(paste(&mut rig, &quoted).1, std::slice::from_ref(&quoted));

    // nor is there a place where the desktop names none: the keyboard's widget is asked
    rig.terminal.point_at(None);
    rig.ui.focus(rig.b);
    let (heard, _) = paste(&mut rig, &quoted);
    assert!(heard.iter().any(|line| line.starts_with("pasted false ")), "{heard:?}");
    rig.terminal.point_at(Some(Point::new(14, 1)));

    // where the terminal has yet to tell of the pointer it may be resting anywhere, and the
    // paste be the keyboard's
    let mut fresh = Rig::new();
    fresh.terminal.point_at(Some(Point::new(14, 1)));
    fresh.ui.focus(fresh.b);
    let (heard, _) = paste(&mut fresh, &quoted);
    assert!(heard.iter().any(|line| line.starts_with("pasted false ")), "{heard:?}");

    // unquoted, and more than one: the spaces in a name are not those between names
    let second = dir.join("two words");
    std::fs::write(&second, "").unwrap();
    let bare = format!("{} {}", file.display(), second.display());
    let (heard, pastes) = paste(&mut rig, &bare);
    assert_eq!(pastes, [""; 0]);
    let drop = heard.iter().find(|line| line.starts_with("drop b Copy")).unwrap();
    assert!(drop.ends_with(&format!("[{file:?}, {second:?}]")), "{drop}");

    // words that are no files are a paste
    for text in ["hello", "/no/such/file/anywhere", "'unclosed", ""] {
        assert_eq!(paste(&mut rig, text), (vec![], vec![text.to_owned()]));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_large_drop_read_at_once_stays_whole() {
    let mut rig = Rig::new();
    rig.say(&[&format!("t=M:x=15:y=1:o=1;{LIST}")]);
    // 1.5 MB: far more sequences than are kept one by one
    let chunk = format!("t=r:x=2:m=1;{}", "QUFB".repeat(1024));
    let mut bodies = vec![chunk.as_str(); 512];
    bodies.push("t=r:x=2:m=0");
    let (said, heard) = rig.say(&bodies);
    assert_eq!(said.last().unwrap(), "t=r:o=1");
    assert_eq!(heard.len(), 1);
    assert_eq!(heard[0].matches('A').count(), 512 * 3072);
}

#[test]
fn a_drop_that_lost_something_fails() {
    let mut rig = Rig::new();
    rig.say(&[&format!("t=M:x=15:y=1:o=1;{LIST}")]);
    let long = format!("t=r:x=2:m=1;{}", "QUFB".repeat(2000));
    let (said, heard) = rig.say(&[&long, "t=r:x=2:m=0"]);
    assert_eq!(said, ["t=r:o=0"]);
    assert_eq!(heard, [""; 0]);
}

#[test]
fn a_mouse_report_ends_a_drag_only_when_it_came_after_it() {
    let mut rig = Rig::new();
    rig.terminal.input(b"\x1b[<35;3;2M");
    let (said, _) = rig.say(&[&format!("t=m:x=14:y=1:o=3;{LIST}")]);
    assert_eq!(said, ["t=m:o=2;text/uri-list"]);
    assert_eq!(rig.say(&["t=m:x=15:y=1:o=3"]).1, ["over b 5,1"]);

    rig.terminal.input(b"\x1b]72;t=m:x=16:y=1:o=3\x1b\\\x1b[<35;3;2M");
    rig.turn();
    assert_eq!(rig.log.borrow().last().unwrap(), "leave b");
}

#[test]
fn a_terminal_with_the_protocol_pastes_nothing_that_was_dropped() {
    let mut rig = Rig::new();
    rig.say(&["t=q;"]);
    rig.terminal.input(b"\x1b[<35;15;2M\x1b[200~/tmp\x1b[201~");
    rig.turn();
    assert_eq!(*rig.app.pastes.borrow(), ["/tmp"]);
    assert!(rig.log.borrow().is_empty());
}

#[test]
fn a_uri_names_a_file_of_this_machine_or_none() {
    let path = |uri: &str| file_of(uri.as_bytes());
    assert_eq!(path("file:///a%20b%2F%zz"), Some("/a b/%zz".into()));
    assert_eq!(path("file://localhost/x"), Some("/x".into()));
    assert_eq!(path("file://elsewhere/x"), None);
    assert_eq!(path("file:///x%00y"), None);
    assert_eq!(path("https://x/y"), None);
}

/// Drags the file it names once the held pointer moves.
struct Source {
    log: Log,
    /// What each picture is for: one white pixel, held where it stands in the list.
    pictures: Vec<(Option<DropEffect>, bool)>,
    /// Carries a payload of its own and says its files.
    own: bool,
    moved: Log,
}

impl Styled for Source {}

impl Widget<Quiet> for Source {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { clickable: true, captures_mouse: true, ..Flags::default() }
    }

    fn paint(&mut self, _cx: &View<'_, Quiet>, _canvas: &mut Canvas<'_>) {}

    fn mouse(&mut self, cx: &mut Cx<'_, Quiet, ()>, event: &MouseEvent) -> bool {
        if event.kind == MouseKind::Motion {
            let files = vec!["/tmp/a b".into()];
            let payload: Box<dyn std::any::Any> =
                if self.own { Box::new(()) } else { Box::new(FileDrag(files.clone())) };
            let pictures = (0..).zip(&self.pictures).map(|(at, &(answer, makes_way))| {
                let (size, hold) = (Size { w: 1, h: 1 }, Point::new(at, 0));
                DragPicture { answer, makes_way, size, hold, rgba: vec![255; 4] }
            });
            let look = DragLook { pictures: pictures.collect(), ..DragLook::default() };
            let data = DragData { payload, label: "a b".into(), look, ..DragData::default() };
            let me = cx.ui.me();
            if cx.ui.begin_drag(me, data, Point::new(event.x, event.y)) && self.own {
                cx.ui.drag_files(files);
            }
        }
        true
    }

    fn drag_moved(&mut self, _cx: &mut Cx<'_, Quiet, ()>, drag: &Drag) {
        let line = format!("{},{} ctrl={}", drag.at.x, drag.at.y, drag.ctrl());
        self.moved.borrow_mut().push(line);
    }

    fn drag_ended(&mut self, _cx: &mut Cx<'_, Quiet, ()>, _drag: &Drag, how: DropEffect) {
        self.log.borrow_mut().push(format!("ended {how:?}"));
    }
}

const ID: &str = "1:here";

/// The source over the left ten columns of a [`Rig`], with drags offered.
fn dragging_rig() -> Rig {
    source_rig(false, Vec::new())
}

fn picturing_rig(pictures: Vec<(Option<DropEffect>, bool)>) -> Rig {
    source_rig(false, pictures)
}

fn source_rig(own: bool, pictures: Vec<(Option<DropEffect>, bool)>) -> Rig {
    let mut rig = Rig::new();
    let root = rig.ui.root(Container::row());
    let source =
        rig.ui.add(root, Source { log: rig.log.clone(), pictures, own, moved: rig.moved.clone() });
    let target = Target { name: 'b', log: rig.log.clone(), takes: true, kind: None };
    let target = rig.ui.add(root, target);
    rig.ui.style_mut(source).unwrap().grow = 1.0;
    rig.ui.style_mut(target).unwrap().grow = 1.0;
    rig.turn();
    rig.ui.drops.machine = Some(ID.to_owned());
    rig.ui.offer_file_drags(true);
    assert!(rig.turn().contains(&format!("\x1b]72;t=o:x=1;{ID}\x1b\\")));
    rig
}

/// Presses on the source and moves to `column` of the target: what was written.
fn drag_to(rig: &mut Rig, column: i32) -> String {
    rig.terminal.input(b"\x1b[<0;3;2M");
    let mut out = rig.turn();
    rig.terminal.input(format!("\x1b[<32;{column};2M").as_bytes());
    out += &rig.turn();
    out
}

const GESTURE: &str = "t=o:x=2:y=1:X=20:Y=20";

fn asked_for() -> Vec<String> {
    let sent = [&*drops::offer(b"file:///tmp/a%20b\r\n", "", false), drops::START].concat();
    let sent = String::from_utf8(sent).unwrap();
    sent.split_terminator("\x1b\\").map(|s| s["\x1b]72;".len()..].to_owned()).collect()
}

#[test]
fn a_drag_of_files_becomes_the_window_systems_and_its_end_reaches_the_source() {
    let mut rig = dragging_rig();
    assert!(!drag_to(&mut rig, 15).contains("t=o:o="));
    assert_eq!(std::mem::take(&mut *rig.log.borrow_mut()), ["over b 4,1"]);
    let (said, heard) = rig.say(&[GESTURE]);
    assert_eq!(said, asked_for());
    assert_eq!(heard, [""; 0]);

    assert_eq!(rig.say(&["t=E;OK"]).1, ["leave b"]);
    assert!(!rig.ui.dragging);
    // over this window it is still the drag it was, with its own files and effect
    let (said, heard) = rig.say(&[&format!("t=m:x=14:y=1:o=3;{LIST}")]);
    assert_eq!(said, ["t=m:o=2;text/uri-list"]);
    assert_eq!(heard, ["over b 4,1"]);
    assert_eq!(rig.say(&["t=m:x=-1:y=-1"]).1, ["leave b"]);
    assert!(!rig.ui.dragging);
    assert_eq!(rig.say(&["t=e:x=2:o=2", "t=e:x=3"]).1, [""; 0]);
    assert_eq!(rig.say(&["t=e:x=4:y=0"]).1, ["ended Move"]);
    assert_eq!(rig.say(&["t=e:x=4:y=0"]).1, [""; 0]);
}

#[test]
fn a_gesture_before_the_widgets_drag_asks_too() {
    let mut rig = dragging_rig();
    rig.terminal.input(b"\x1b[<0;3;2M");
    rig.turn();
    assert_eq!(rig.say(&[GESTURE]).0, [""; 0]);
    rig.terminal.input(b"\x1b[<32;4;2M");
    assert!(rig.turn().contains("t=o:o=3;text/uri-list"));
    rig.say(&["t=E;OK"]);
    // cancelled, whatever was said of it before
    assert_eq!(rig.say(&["t=e:x=2:o=1", "t=e:x=4:y=1"]).1, ["ended None"]);
}

#[test]
fn a_refused_drag_stays_in_the_window_and_one_let_go_of_is_called_off() {
    let mut rig = dragging_rig();
    drag_to(&mut rig, 15);
    rig.log.borrow_mut().clear();
    rig.say(&[GESTURE]);
    rig.log.borrow_mut().clear();
    assert_eq!(rig.say(&["t=E;EPERM"]).1, [""; 0]);
    rig.terminal.input(b"\x1b[<0;15;2m");
    rig.turn();
    let heard = std::mem::take(&mut *rig.log.borrow_mut());
    assert_eq!(heard, ["over b 4,1", "leave b", "drop b Move [\"/tmp/a b\"]", "ended Move"]);

    drag_to(&mut rig, 15);
    rig.say(&[GESTURE]);
    rig.terminal.input(b"\x1b[<0;15;2m");
    rig.turn();
    assert_eq!(rig.say(&["t=E;OK"]).0, ["t=E:y=-1"]);
}

#[test]
fn a_new_press_ends_a_drag_whose_end_never_came() {
    let mut rig = dragging_rig();
    drag_to(&mut rig, 15);
    rig.say(&[GESTURE, "t=E;OK"]);
    rig.log.borrow_mut().clear();
    rig.terminal.input(b"\x1b[<0;15;2M");
    rig.turn();
    assert_eq!(std::mem::take(&mut *rig.log.borrow_mut()), ["ended None"]);
    rig.ui.offer_file_drags(false);
    assert!(rig.turn().contains("t=o:x=2"));
}

#[test]
fn a_drag_whose_look_is_still_to_come_is_asked_for_once_it_has() {
    let mut rig = dragging_rig();
    drag_to(&mut rig, 15);
    assert!(rig.ui.set_drag_look(DragLook { coming: true, ..DragLook::default() }));
    assert_eq!(rig.say(&[GESTURE]).0, [""; 0]);
    let (size, hold) = (Size { w: 1, h: 1 }, Point::new(0, 0));
    let picture = || DragPicture { answer: None, makes_way: false, size, hold, rgba: vec![255; 4] };
    let look = || DragLook { pictures: vec![picture()], ..DragLook::default() };
    assert!(rig.ui.set_drag_look(look()));
    let (said, _) = rig.say(&[]);
    let at = said.iter().position(|body| body.starts_with("t=p:x=-1:")).unwrap();
    assert_eq!(said[at..], ["t=p:x=-1:y=32:X=1:Y=1:m=0;/////w==", "t=P:x=-1"]);
    // the terminal has the look it was given, before it takes the drag over and after
    assert!(!rig.ui.set_drag_look(look()));
    rig.say(&["t=E;OK"]);
    assert!(!rig.ui.set_drag_look(look()));
}

/// Shown from the start, over what takes a copy, over what says no, and over a target that has
/// more to say.
fn four_pictures() -> Vec<(Option<DropEffect>, bool)> {
    let copy = Some(DropEffect::Copy);
    vec![(None, false), (copy, false), (Some(DropEffect::None), false), (copy, true)]
}

#[test]
fn a_drags_pictures_go_before_its_start_and_say_where_they_are_held_only_to_who_knows() {
    for (known, second) in [("", ""), (":hot=1", ":h=1:v=0")] {
        let mut rig = picturing_rig(four_pictures());
        rig.say(&[&format!("t=q;a=1{known}")]);
        drag_to(&mut rig, 15);
        let (said, _) = rig.say(&[GESTURE]);
        let at = said.iter().position(|body| body.starts_with("t=p:x=-1:")).unwrap();
        assert_eq!(said[at + 1], format!("t=p:x=-2:y=32:X=1:Y=1{second}:m=0;/////w=="));
        assert_eq!(said[at + 4..], ["t=P:x=-1"]);
    }
}

#[test]
fn the_picture_follows_what_a_drop_would_do() {
    let mut rig = picturing_rig(four_pictures());
    drag_to(&mut rig, 15);
    rig.say(&[GESTURE]);
    assert_eq!(rig.say(&["t=E;OK"]).0, [""; 0]);
    // over other windows, as the terminal tells
    assert_eq!(rig.say(&["t=e:x=2:o=1"]).0, ["t=P:x=1"]);
    assert_eq!(rig.say(&["t=e:x=2:o=1"]).0, [""; 0]);
    assert_eq!(rig.say(&["t=e:x=2:o=0"]).0, ["t=P:x=2"]);
    // none is for moving: the first one again
    assert_eq!(rig.say(&["t=e:x=2:o=2"]).0, ["t=P:x=0"]);
}

/// Answers a drag over it as `says`: what it would do, whether it refuses and makes way.
struct Says(DropEffect, bool, bool);

impl Styled for Says {}

impl Widget<Quiet> for Says {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Quiet>, _canvas: &mut Canvas<'_>) {}

    fn drag_over(&mut self, _: &mut Cx<'_, Quiet, ()>, drag: &mut Drag, _: Point) -> DropEffect {
        (drag.refused, drag.makes_way) = (self.1, self.2);
        self.0
    }
}

#[test]
fn over_the_apps_own_window_its_widgets_choose_the_picture() {
    let mut rig = picturing_rig(four_pictures());
    let row = rig.ui.root(Container::row());
    let (log, moved) = (rig.log.clone(), rig.moved.clone());
    let source = Source { log, pictures: four_pictures(), own: false, moved };
    let source = rig.ui.add(row, source);
    let mut ids = vec![WidgetId::from(source)];
    for says in [
        Says(DropEffect::Copy, false, true),
        Says(DropEffect::None, true, true),
        Says(DropEffect::None, false, true),
    ] {
        ids.push(rig.ui.add(row, says).into());
    }
    ids.iter().for_each(|&id| rig.ui.style_mut(id).unwrap().grow = 1.0);
    rig.turn();
    drag_to(&mut rig, 4);
    rig.say(&[GESTURE, "t=E;OK"]);
    let mut over = |x: i32| {
        let (said, _) = rig.say(&[&format!("t=m:x={x}:y=1:o=3;{LIST}")]);
        said.into_iter().filter(|body| body.starts_with("t=P")).collect::<Vec<_>>()
    };
    assert_eq!(over(7), ["t=P:x=3"]);
    assert_eq!(over(12), ["t=P:x=2"]);
    // nobody's place: neither yes nor no
    assert_eq!(over(17), ["t=P:x=0"]);
}

#[test]
fn what_travels_with_the_pointer_here_goes_while_the_terminal_is_asked_and_comes_back() {
    let mut rig = dragging_rig();
    rig.ui.set_overlay_settings(OverlaySettings { animate: false, ..rig.ui.overlay_settings() });
    let label = |rig: &Rig| {
        let row = |y| (0..20).map(move |x| (x, y));
        let cells = (0..4).flat_map(row);
        cells.filter_map(|(x, y)| rig.ui.screen().get(x, y)).any(|cell| cell.ch() == '⧉')
    };
    drag_to(&mut rig, 8);
    assert!(label(&rig));
    rig.say(&[GESTURE]);
    assert!(!label(&rig));
    rig.say(&["t=E;EPERM"]);
    assert!(label(&rig));
}

#[test]
fn a_drag_that_comes_home_and_is_dropped_needs_no_data() {
    for own in [false, true] {
        let mut rig = source_rig(own, Vec::new());
        drag_to(&mut rig, 15);
        rig.say(&[GESTURE, "t=E;OK"]);
        let (said, heard) = rig.say(&[&format!("t=M:x=14:y=1:o=3;{LIST}")]);
        assert_eq!(said, ["t=r:o=2"]);
        assert_eq!(heard, ["over b 4,1", "leave b", "drop b Move [\"/tmp/a b\"]", "ended Move"]);
        assert_eq!(rig.say(&["t=e:x=4:y=0"]).1, [""; 0]);
    }
}

/// Whether the label that travels with the pointer is on the screen.
fn labelled(rig: &Rig) -> bool {
    let cells = (0..4).flat_map(|y| (0..20).map(move |x| (x, y)));
    cells.filter_map(|(x, y)| rig.ui.screen().get(x, y)).any(|cell| cell.ch() == '⧉')
}

#[test]
fn a_drag_that_comes_home_is_heard_by_its_source_with_its_keys() {
    let mut rig = dragging_rig();
    drag_to(&mut rig, 15);
    rig.say(&[GESTURE, "t=E;OK"]);
    rig.moved.borrow_mut().clear();
    let over = format!("t=m:x=14:y=1:o=3;{LIST}");
    rig.say(&[&over]);
    assert_eq!(std::mem::take(&mut *rig.moved.borrow_mut()), ["14,1 ctrl=false"]);
    // a terminal that knows the keys says them by a report of the held pointer
    rig.terminal.input(b"\x1b[<48;16;2M");
    rig.turn();
    rig.say(&[&over]);
    assert_eq!(rig.moved.borrow().last().unwrap(), "14,1 ctrl=true");
}

#[test]
fn a_drag_that_comes_home_forgets_the_pixel_it_left_from() {
    let mut rig = dragging_rig();
    // a terminal of 10 by 20 pixel cells whose mouse reports pixels
    for reply in ["\x1b[6;20;10t\x1b[?1016;2$y", "\x1b[?1016;1$y"] {
        rig.terminal.input(reply.as_bytes());
        rig.turn();
    }
    for report in ["\x1b[<0;26;31M", "\x1b[<32;146;31M", "\x1b[<32;147;31M"] {
        rig.terminal.input(report.as_bytes());
        rig.turn();
    }
    assert!(rig.ui.store.drag.as_ref().is_some_and(|drag| drag.pixel().is_some()));
    rig.say(&[GESTURE, "t=E;OK"]);
    rig.say(&[&format!("t=m:x=14:y=1:o=3;{LIST}")]);
    assert!(rig.ui.store.drag.as_ref().is_some_and(|drag| drag.pixel().is_none()));
}

#[test]
fn a_drag_that_comes_home_is_drawn_where_the_terminal_shows_no_pictures() {
    for (says, drawn) in [("t=q;", false), ("t=q;icon=0", true)] {
        let mut rig = dragging_rig();
        rig.ui
            .set_overlay_settings(OverlaySettings { animate: false, ..rig.ui.overlay_settings() });
        rig.say(&[says]);
        drag_to(&mut rig, 15);
        rig.say(&[GESTURE, "t=E;OK"]);
        assert!(!labelled(&rig));
        rig.say(&[&format!("t=m:x=14:y=1:o=3;{LIST}")]);
        assert_eq!(labelled(&rig), drawn, "{says}");
        rig.say(&["t=m:x=-1:y=-1"]);
        assert!(!labelled(&rig), "{says}");
    }
}

#[test]
fn esc_over_the_own_window_calls_off_the_terminals_drag_too() {
    let mut rig = dragging_rig();
    drag_to(&mut rig, 15);
    rig.say(&[GESTURE, "t=E;OK", &format!("t=m:x=14:y=1:o=3;{LIST}")]);
    rig.log.borrow_mut().clear();
    rig.terminal.input(b"\x1b[27u");
    assert!(rig.turn().contains("t=E:y=-1"));
    assert_eq!(*rig.log.borrow(), ["leave b", "ended None"]);
}

/// A marked drag from another window of the app, over this one.
fn marked_list() -> String {
    format!("text/uri-list {}files.8-1 {}files.8-1", drops::MARK_COPY, drops::MARK_MOVE)
}

#[test]
fn a_marked_drag_is_offered_for_copying_only() {
    let mut rig = dragging_rig();
    drag_to(&mut rig, 15);
    rig.ui.drag_mark("files.8-1; rm");
    let said = rig.say(&[GESTURE]).0;
    let kinds = format!(
        "t=o:o=1;text/uri-list {}files.8-1rm {}files.8-1rm",
        drops::MARK_COPY,
        drops::MARK_MOVE
    );
    assert_eq!(said[..3], [&kinds, "t=p:x=1:m=0", "t=p:x=2:m=0"]);
}

#[test]
fn a_marked_drag_is_moved_by_the_target_that_says_so() {
    for (index, shown, ended) in [(2, "t=P:x=2", "ended Move"), (1, "t=P:x=1", "ended Copy")] {
        let mut rig = picturing_rig(vec![
            (None, false),
            (Some(DropEffect::Copy), false),
            (Some(DropEffect::Move), false),
        ]);
        drag_to(&mut rig, 15);
        rig.ui.drag_mark("files.8-1");
        rig.say(&[GESTURE, "t=E;OK", "t=e:x=2:o=1"]);
        let accepted = format!("t=e:x=1:y={index}");
        let said = rig.say(&[&accepted]).0;
        if index == 2 {
            assert_eq!(said, [shown]);
        }
        rig.log.borrow_mut().clear();
        assert_eq!(rig.say(&["t=e:x=3", "t=e:x=4:y=0:o=1"]).1, [ended]);
    }
    // what one target said does not hold for the next
    let mut rig = dragging_rig();
    drag_to(&mut rig, 15);
    rig.ui.drag_mark("files.8-1");
    rig.say(&[GESTURE, "t=E;OK", "t=e:x=2:o=1", "t=e:x=1:y=2", "t=e:x=2:o=0", "t=e:x=2:o=1"]);
    rig.log.borrow_mut().clear();
    assert_eq!(rig.say(&["t=e:x=4:y=0"]).1, ["ended Copy"]);
}

#[test]
fn a_marked_drag_of_another_window_is_answered_as_a_copy_that_names_what_happens() {
    let mut rig = Rig::new();
    let list = marked_list();
    let (said, _) = rig.say(&[&format!("t=m:x=14:y=1:o=1;{list}")]);
    assert_eq!(said, [format!("t=m:o=1;{}files.8-1 text/uri-list", drops::MARK_MOVE)]);
    assert_eq!(rig.ui.store.drag.as_ref().and_then(Drag::offer).unwrap().mark(), Some("files.8-1"));
    // a terminal that knows the keys reports the held pointer
    rig.terminal.input(b"\x1b[<48;16;2M");
    rig.turn();
    assert!(rig.ui.store.drag.as_ref().is_some_and(Drag::ctrl));
    let said = rig.say(&[&format!("t=M:x=14:y=1:o=1;{list}")]).0;
    assert_eq!(said, ["t=r:x=1"]);
    let (said, heard) = rig.say(&["t=r:x=1:m=1;ZmlsZTovLy90bXAvYQ0K", "t=r:x=1:m=0"]);
    assert_eq!(said, ["t=r:o=1"]);
    assert!(heard.iter().any(|line| line.starts_with("drop b Move")), "{heard:?}");
}

#[test]
fn esc_calls_off_a_drag_that_is_over_another_window() {
    let mut rig = dragging_rig();
    drag_to(&mut rig, 15);
    rig.say(&[GESTURE, "t=E;OK", "t=e:x=2:o=1"]);
    rig.log.borrow_mut().clear();
    rig.terminal.input(b"\x1b[27u");
    assert!(rig.turn().contains("t=E:y=-1"));
    assert_eq!(*rig.log.borrow(), ["ended None"]);
    // the terminal's own word of it finds nothing left
    rig.log.borrow_mut().clear();
    assert_eq!(rig.say(&["t=e:x=4:y=1"]).1, [""; 0]);
}

#[test]
fn only_a_drag_of_the_apps_own_other_window_is_named_at_the_pointer() {
    let painted = |list: &str| {
        let mut rig = Rig::new();
        rig.turn();
        rig.terminal.input(format!("\x1b]72;t=m:x=14:y=1:o=1;{list}\x1b\\").as_bytes());
        rig.turn()
    };
    let kin = painted(&marked_list());
    assert!(kin.contains("move"), "{kin:?}");
    let strangers = painted(LIST);
    assert!(!strangers.contains("copy") && !strangers.contains("move"), "{strangers:?}");
}

#[test]
fn a_drag_says_that_its_pictures_carry_the_sign_only_where_they_do_and_are_shown() {
    let both = [None, Some(DropEffect::Copy), Some(DropEffect::Move)].map(|answer| (answer, false));
    let copy_only = vec![(None, false), (Some(DropEffect::Copy), false), (both[2].0, true)];
    let cases = [
        ("t=q;a=1", both.to_vec(), true),
        // a terminal that shows no pictures
        ("t=q;icon=0", both.to_vec(), false),
        // one sign is missing where the target makes no way, and there are no pictures at all
        ("t=q;a=1", copy_only, false),
        ("t=q;a=1", Vec::new(), false),
    ];
    for (says, pictures, signs) in cases {
        for mark in ["", "files.8-1"] {
            let mut rig = picturing_rig(pictures.clone());
            rig.say(&[says]);
            drag_to(&mut rig, 15);
            rig.ui.drag_mark(mark);
            let said = rig.say(&[GESTURE]).0;
            assert_eq!(said[0].ends_with(&format!(" {}", drops::SIGNS)), signs, "{said:?}");
            // each name beside the files has its empty entry
            let names = said[0].split(' ').count() - 1;
            let empty =
                said.iter().filter(|body| body.starts_with("t=p:x=") && body.ends_with(":m=0"));
            let empty = empty.filter(|body| (1..=3).any(|at| **body == format!("t=p:x={at}:m=0")));
            assert_eq!(empty.count(), names, "{said:?}");
        }
    }
}

/// A target that would do `0` and says `1` of it.
struct Words(DropEffect, Option<&'static str>);

impl Styled for Words {}

impl Widget<Quiet> for Words {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Quiet>, _canvas: &mut Canvas<'_>) {}

    fn drag_over(&mut self, _: &mut Cx<'_, Quiet, ()>, drag: &mut Drag, _: Point) -> DropEffect {
        drag.hint = self.1.map(Into::into);
        self.0
    }
}

#[test]
fn a_target_says_no_sign_again_that_the_dragged_picture_carries() {
    let painted = |effect, hint, list: &str| {
        let mut rig = Rig::new();
        let root = rig.ui.root(Container::row());
        let id = rig.ui.add(root, Words(effect, hint));
        rig.ui.style_mut(id).unwrap().grow = 1.0;
        rig.ui.remove(rig.b);
        rig.turn();
        rig.say(&[&format!("t=m:x=10:y=1:o=3;{list}")]);
        let cells = (0..4).flat_map(|y| (0..20).map(move |x| (x, y)));
        cells
            .filter_map(|(x, y)| rig.ui.screen().get(x, y))
            .map(|cell| cell.ch())
            .collect::<String>()
    };
    let marked = marked_list();
    let signed = format!("{marked} {}", drops::SIGNS);
    let strange = format!("{LIST} {}", drops::SIGNS);
    for (effect, chip) in [(DropEffect::Move, "→ move"), (DropEffect::Copy, "+ copy")] {
        assert!(painted(effect, None, &marked).contains(chip));
        assert!(painted(effect, None, &signed).trim().is_empty());
        // its own words are in no picture
        let worded = painted(effect, Some("here"), &signed);
        assert_eq!(worded.trim(), "here");
        assert_eq!(painted(effect, Some("here"), &strange).trim(), "here");
        assert!(painted(effect, Some("here"), LIST).contains(&format!("{chip} here")));
    }
    assert!(painted(DropEffect::None, Some("here"), &signed).trim().is_empty());
}
