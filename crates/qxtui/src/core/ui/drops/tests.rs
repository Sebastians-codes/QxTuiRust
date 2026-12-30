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
        let mut rig = Self { ui, app: Quiet { pastes: Log::default() }, terminal: handle, log, b };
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
            let payload = Box::new(FileDrag(vec!["/tmp/a b".into()]));
            let data = DragData { payload, label: "a b".into(), count: 1, lift: None };
            let me = cx.ui.me();
            cx.ui.begin_drag(me, data, Point::new(event.x, event.y));
        }
        true
    }

    fn drag_ended(&mut self, _cx: &mut Cx<'_, Quiet, ()>, _drag: &Drag, how: DropEffect) {
        self.log.borrow_mut().push(format!("ended {how:?}"));
    }
}

const ID: &str = "1:here";

/// The source over the left ten columns of a [`Rig`], with drags offered.
fn dragging_rig() -> Rig {
    let mut rig = Rig::new();
    let root = rig.ui.root(Container::row());
    let source = rig.ui.add(root, Source { log: rig.log.clone() });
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
    let sent = String::from_utf8(drops::start(b"file:///tmp/a%20b\r\n")).unwrap();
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
fn a_drag_that_comes_home_and_is_dropped_needs_no_data() {
    let mut rig = dragging_rig();
    drag_to(&mut rig, 15);
    rig.say(&[GESTURE, "t=E;OK"]);
    let (said, heard) = rig.say(&[&format!("t=M:x=14:y=1:o=3;{LIST}")]);
    assert_eq!(said, ["t=r:o=2"]);
    assert_eq!(heard, ["over b 4,1", "leave b", "drop b Move [\"/tmp/a b\"]", "ended Move"]);
    assert_eq!(rig.say(&["t=e:x=4:y=0"]).1, [""; 0]);
}
