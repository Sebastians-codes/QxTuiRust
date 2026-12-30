use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use super::*;
use crate::anim::Clock;
use crate::core::canvas::Canvas;
use crate::core::ui::hosted::AppHost;
use crate::core::{Cx, Flags, Styled, View, Widget};
use crate::geom::Size;
use crate::render;
use crate::terminal::{HeadlessTerminal, Key, KeyEvent, MouseKind};
use crate::widgets::Container;

type Log = Rc<RefCell<Vec<String>>>;

struct Quiet;

impl App for Quiet {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, (): ()) {}
}

/// A source once the pointer leaves the cell it was pressed on; a target when `takes`.
struct Box_ {
    name: char,
    log: Log,
    takes: bool,
    from: Option<Point>,
    /// Whether it refuses and makes way.
    says: (bool, bool),
}

impl Box_ {
    fn note(&self, line: String) {
        self.log.borrow_mut().push(line);
    }
}

impl Styled for Box_ {}

impl Widget<Quiet> for Box_ {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Quiet>, _canvas: &mut Canvas<'_>) {}

    fn flags(&self) -> Flags {
        Flags { clickable: true, captures_mouse: true, ..Flags::default() }
    }

    fn mouse(&mut self, cx: &mut Cx<'_, Quiet, ()>, event: &MouseEvent) -> bool {
        let at = Point::new(event.x, event.y);
        match event.kind {
            MouseKind::Press => self.from = Some(at),
            MouseKind::Release => self.from = None,
            MouseKind::Motion if self.from.is_some_and(|from| from != at) => {
                self.from = None;
                let data = DragData {
                    payload: Box::new(self.name),
                    label: "one".into(),
                    ..DragData::default()
                };
                let me = cx.ui.me();
                assert!(cx.ui.begin_drag(me, data, at));
                return true;
            }
            _ => {}
        }
        false
    }

    fn click(&mut self, _cx: &mut Cx<'_, Quiet, ()>, _at: Point) {
        self.note(format!("click {}", self.name));
    }

    fn drag_over(&mut self, _cx: &mut Cx<'_, Quiet, ()>, drag: &mut Drag, at: Point) -> DropEffect {
        self.note(format!("over {} {},{}", self.name, at.x, at.y));
        (drag.refused, drag.makes_way) = self.says;
        match (self.takes, drag.ctrl()) {
            (false, _) => DropEffect::None,
            (true, false) => DropEffect::Move,
            (true, true) => DropEffect::Copy,
        }
    }

    fn drag_auto_scroll(&mut self, _cx: &mut Cx<'_, Quiet, ()>, dir: i32) -> bool {
        self.note(format!("scroll {} {dir}", self.name));
        self.takes
    }

    fn drag_leave(&mut self, _cx: &mut Cx<'_, Quiet, ()>, _drag: &Drag) {
        self.note(format!("leave {}", self.name));
    }

    fn dropped(&mut self, _cx: &mut Cx<'_, Quiet, ()>, drag: &Drag, at: Point, effect: DropEffect) {
        let from = drag.payload().downcast_ref::<char>().copied().unwrap_or('?');
        self.note(format!("drop {from} on {} {},{} {effect:?}", self.name, at.x, at.y));
    }

    fn drag_ended(&mut self, _cx: &mut Cx<'_, Quiet, ()>, _drag: &Drag, effect: DropEffect) {
        self.note(format!("ended {effect:?}"));
    }
}

struct Rig {
    ui: Ui<Quiet>,
    log: Log,
    a: Id<Box_>,
    b: Id<Box_>,
}

impl Rig {
    /// `a` on the left ten columns, which takes nothing; `b` on the right ten, which does.
    fn new() -> Self {
        let log = Log::default();
        let mut ui = Ui::new(20, 4);
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        let root = ui.root(Container::row());
        let mut add = |name, takes| {
            let id = ui.add(
                root,
                Box_ { name, log: log.clone(), takes, from: None, says: (false, false) },
            );
            ui.style_mut(id).unwrap().grow = 1.0;
            id
        };
        let (a, b) = (add('a', false), add('b', true));
        ui.frame(&mut Quiet, &mut Vec::new());
        Self { ui, log, a, b }
    }

    fn send(&mut self, kind: MouseKind, button: i32, x: i32, ctrl: bool) -> Vec<String> {
        let event =
            MouseEvent { x, y: 1, button, kind, px: -1, py: -1, shift: false, ctrl, alt: false };
        self.ui.dispatch_mouse(&mut Quiet, &event);
        std::mem::take(&mut self.log.borrow_mut())
    }

    /// Presses on `a` and moves one cell, which starts the drag.
    fn pick_up(&mut self) -> Vec<String> {
        self.send(MouseKind::Press, 0, 2, false);
        self.send(MouseKind::Motion, 0, 3, false)
    }
}

#[test]
fn a_drag_asks_what_is_under_the_pointer_and_drops_on_what_takes_it() {
    let mut rig = Rig::new();
    assert_eq!(rig.pick_up(), ["over a 3,1"]);
    assert_eq!(rig.ui.store.pressed, None);
    assert_eq!(rig.send(MouseKind::Motion, 0, 14, false), ["over b 4,1"]);
    assert_eq!(rig.ui.drag().unwrap().target(), Some(rig.b.into()));
    assert_eq!(rig.ui.drag().unwrap().effect(), DropEffect::Move);
    assert_eq!(rig.send(MouseKind::Motion, 0, 4, false), ["over a 4,1", "leave b"]);
    assert_eq!(rig.ui.drag().unwrap().effect(), DropEffect::None);
    // Ctrl at the release copies; no click comes of it
    assert_eq!(
        rig.send(MouseKind::Release, 0, 15, true),
        ["over b 5,1", "leave b", "drop a on b 5,1 Copy", "ended Copy"]
    );
    assert!(rig.ui.drag().is_none());
}

#[test]
fn let_go_where_nothing_takes_it_ends_with_nothing() {
    let mut rig = Rig::new();
    rig.pick_up();
    assert_eq!(rig.send(MouseKind::Release, 0, 5, false), ["over a 5,1", "ended None"]);
}

#[test]
fn escape_a_lost_release_and_a_call_cancel_without_a_drop() {
    let mut rig = Rig::new();
    rig.pick_up();
    rig.send(MouseKind::Motion, 0, 14, false);
    rig.ui.dispatch_key(&mut Quiet, &KeyEvent::of(Key::Escape));
    assert_eq!(std::mem::take(&mut *rig.log.borrow_mut()), ["leave b", "ended None"]);

    rig.pick_up();
    rig.send(MouseKind::Motion, 0, 14, false);
    // hover with no button held
    assert_eq!(rig.send(MouseKind::Motion, 3, 14, false), ["leave b", "ended None"]);

    rig.pick_up();
    rig.send(MouseKind::Motion, 0, 14, false);
    rig.ui.cancel_drag();
    rig.send(MouseKind::WheelUp, 0, 14, false);
    assert!(rig.ui.drag().is_none());
    assert!(rig.send(MouseKind::Release, 0, 14, false).is_empty());
}

#[test]
fn a_target_that_leaves_is_forgotten_and_one_drag_runs_at_a_time() {
    let mut rig = Rig::new();
    rig.pick_up();
    rig.send(MouseKind::Motion, 0, 14, false);
    let data = DragData { payload: Box::new(()), label: String::new(), ..DragData::default() };
    let a = rig.a;
    assert!(!rig.ui.begin_drag(a, data, Point::new(0, 0)));
    rig.ui.remove(rig.b);
    assert_eq!(rig.ui.drag().unwrap().target(), None);
}

#[test]
fn a_drag_cancelled_makes_room_for_the_next_at_once() {
    let mut rig = Rig::new();
    rig.pick_up();
    rig.send(MouseKind::Motion, 0, 14, false);
    let data = DragData { payload: Box::new(()), label: String::new(), ..DragData::default() };
    rig.ui.cancel_drag();
    let a = rig.a;
    assert!(rig.ui.begin_drag(a, data, Point::new(0, 0)));
    // the next event tells of the first one's end, and the second runs on
    let told = rig.send(MouseKind::Motion, 0, 15, false);
    assert!(told.starts_with(&["leave b".into(), "ended None".into()]), "{told:?}");
    assert!(rig.ui.drag().is_some());
}

#[test]
fn the_ghost_says_how_many_more_come_with_it() {
    let mut rig = Rig::new();
    rig.ui.set_overlay_settings(OverlaySettings { animate: false, ..rig.ui.overlay_settings() });
    let lift = Some(Lift { area: Rect::new(0, 0, 3, 1), grab: Point::new(0, 0) });
    let data = DragData {
        payload: Box::new(()),
        label: "a".into(),
        count: 11,
        lift,
        ..DragData::default()
    };
    let a = rig.a;
    assert!(rig.ui.begin_drag(a, data, Point::new(2, 1)));
    rig.ui.frame(&mut Quiet, &mut Vec::new());
    let screen = rig.ui.screen();
    let row: String = (0..20).map(|x| screen.get(x, 1).expect("on screen").ch()).collect();
    assert!(row.contains(" +10 "), "{row:?}");
}

#[test]
fn an_apps_own_look_is_painted_around_the_pointer_and_hides_nothing_else() {
    let mut rig = Rig::new();
    rig.ui.set_overlay_settings(OverlaySettings { animate: false, ..rig.ui.overlay_settings() });
    let cells: PaintDrag = Box::new(|drag, canvas| {
        let mark = match drag.answer() {
            Some(DropEffect::None) => "no",
            Some(_) => "yes",
            None => "?",
        };
        let Point { x, y } = drag.at();
        canvas.text(x - 2, y + 1, mark, TextStyle::default());
        // painted, and not said to be: it stays out
        canvas.text(x, y - 1, "x", TextStyle::default());
        if let Some(cell) = canvas.cell(x - 1, y - 1) {
            *cell = Cell::new('#', Color::DEFAULT, Color::DEFAULT);
        }
        vec![Rect::new(x - 2, y + 1, mark.len() as i32, 1), Rect::new(x - 1, y - 1, 1, 1)]
    });
    let look = DragLook { cells: Some(cells), ..DragLook::default() };
    let a = rig.a;
    assert!(rig.ui.begin_drag(a, DragData { look, ..DragData::default() }, Point::new(5, 1)));
    let mut shown = |x| {
        rig.send(MouseKind::Motion, 0, x, false);
        rig.ui.frame(&mut Quiet, &mut Vec::new());
        let row = |y| (0..20).filter_map(|x| rig.ui.screen().get(x, y)).map(|c| c.ch()).collect();
        [0, 1, 2].map(|y| <String as AsRef<str>>::as_ref(&row(y)).trim_end().to_owned())
    };
    assert_eq!(shown(5), ["    #", "", "   ?"]);
    assert_eq!(shown(12), ["           #", "", "          yes"]);
    // cut at the edge
    assert_eq!(shown(1), ["#", "", ""]);
}

#[test]
fn a_target_says_no_or_asks_for_room_anew_at_every_step() {
    let mut rig = Rig::new();
    rig.pick_up();
    let asked = |rig: &mut Rig, x, refused, makes_way| {
        rig.ui.get_mut(rig.a).unwrap().says = (refused, makes_way);
        rig.ui.get_mut(rig.b).unwrap().says = (refused, makes_way);
        rig.send(MouseKind::Motion, 0, x, false);
        let drag = rig.ui.drag().unwrap();
        (drag.answer(), drag.makes_way)
    };
    assert_eq!(asked(&mut rig, 4, false, false), (None, false));
    // it is refused, and who refuses has no say in the rest
    assert_eq!(asked(&mut rig, 5, true, true), (Some(DropEffect::None), false));
    assert_eq!(asked(&mut rig, 4, false, false), (None, false));
    // what is taken is not refused
    assert_eq!(asked(&mut rig, 14, true, true), (Some(DropEffect::Move), true));
    assert_eq!(asked(&mut rig, 15, false, false), (Some(DropEffect::Move), false));
}

#[test]
fn the_picture_for_an_answer_is_its_own_or_else_the_first() {
    let picture = |answer, makes_way| {
        let (size, hold) = (Size { w: 1, h: 1 }, Point::new(0, 0));
        DragPicture { answer, makes_way, size, hold, rgba: vec![200, 100, 0, 128] }
    };
    let (copy, none) = (Some(DropEffect::Copy), Some(DropEffect::None));
    let all = [picture(None, false), picture(copy, false), picture(copy, true)];
    assert_eq!(fitting(&all, copy, false), 1);
    assert_eq!(fitting(&all, copy, true), 2);
    assert_eq!(fitting(&all, none, true), 0);
    assert_eq!(fitting(&all[..2], copy, true), 1);
    assert_eq!(all[0].argb(), 0x8064_3200_u32.to_ne_bytes());
}

/// Underlined words, each with its line's colour, one a row.
struct Words(Vec<(&'static str, Color)>);

impl Styled for Words {}

impl Widget<Quiet> for Words {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Quiet>, canvas: &mut Canvas<'_>) {
        for (y, &(word, line)) in (0..).zip(&self.0) {
            canvas.text(0, y, word, TextStyle::default());
            for x in 0..word.len() as i32 {
                canvas.cell(x, y).expect("inside").set_style(render::Style::UNDERLINE);
            }
            canvas.underline(0, y, word.len() as i32, line);
        }
    }
}

#[test]
fn a_lifted_item_keeps_the_colour_of_its_underline_and_takes_no_other() {
    const RED: Color = Color::rgb(255, 0, 0);
    const BLUE: Color = Color::rgb(0, 0, 255);
    const NONE: Color = Color::DEFAULT;
    let mut ui = Ui::<Quiet>::new(12, 5);
    ui.set_overlay_settings(OverlaySettings { animate: false, ..ui.overlay_settings() });
    let rows = [("red", RED), ("plain", NONE), ("a blue one", BLUE), ("another", NONE)];
    let words = ui.root(Words(rows.to_vec()));
    ui.frame(&mut Quiet, &mut Vec::new());
    let line = |ui: &Ui<Quiet>, y| [1, 2, 3].map(|x| ui.screen().underline(x, y));
    for (from, color) in [(0, RED), (1, NONE), (2, BLUE)] {
        let area = Rect::new(0, from, 3, 1);
        let lift = Some(Lift { area, grab: Point::new(0, 0) });
        let data = DragData {
            payload: Box::new(()),
            label: String::new(),
            count: 1,
            lift,
            ..DragData::default()
        };
        assert!(ui.begin_drag(words, data, Point::new(1, from)));
        // over a blue line, over one of the text's colour, over nothing, and back
        for y in [2, 3, 4, 2] {
            let (px, py, shift, ctrl, alt) = (-1, -1, false, false, false);
            let kind = MouseKind::Motion;
            let event = MouseEvent { x: 1, y, button: 0, kind, px, py, shift, ctrl, alt };
            ui.dispatch_mouse(&mut Quiet, &event);
            ui.frame(&mut Quiet, &mut Vec::new());
            let shown = [1, 2, 3].map(|x| ui.screen().get(x, y).unwrap());
            let word: String = shown.iter().map(Cell::ch).collect();
            assert_eq!(word, rows[from as usize].0[..3], "row {from} over {y}");
            assert!(shown.iter().all(|cell| cell.style() == render::Style::UNDERLINE));
            assert_eq!(line(&ui, y), [color; 3], "row {from} over {y}");
        }
        ui.cancel_drag();
        ui.frame(&mut Quiet, &mut Vec::new());
        assert_eq!(line(&ui, 2), [BLUE; 3]);
    }
}

impl Rig {
    /// Moves a held drag to the cell.
    fn hold(&mut self, x: i32, y: i32) {
        let (px, py, shift, ctrl, alt) = (-1, -1, false, false, false);
        let kind = MouseKind::Motion;
        let event = MouseEvent { x, y, button: 0, kind, px, py, shift, ctrl, alt };
        self.ui.dispatch_mouse(&mut Quiet, &event);
        self.log.borrow_mut().clear();
    }

    /// Moves the clock on and runs a frame.
    fn pass(&mut self, ms: u64) -> Vec<String> {
        self.ui.clock_mut().advance(Duration::from_millis(ms));
        self.ui.frame(&mut Quiet, &mut Vec::new());
        std::mem::take(&mut self.log.borrow_mut())
    }
}

const fn at(ms: u64) -> Option<Duration> {
    Some(Duration::from_millis(ms))
}

#[test]
fn a_drag_resting_at_an_edge_scrolls_every_beat_and_asks_again_what_lies_under_it() {
    let mut rig = Rig::new();
    rig.pick_up();
    rig.hold(14, 3);
    assert_eq!(rig.ui.drag_scroll_deadline(), at(70));
    assert_eq!(rig.pass(69), Vec::<String>::new());
    assert_eq!(rig.pass(1), ["scroll b 1", "over b 4,3"]);
    assert_eq!(rig.ui.drag_scroll_deadline(), at(140));
    // beats slept through are one
    assert_eq!(rig.pass(200), ["scroll b 1", "over b 4,3"]);
    rig.hold(14, 0);
    assert_eq!(rig.pass(10), ["scroll b -1", "over b 4,0"]);
    rig.send(MouseKind::Release, 0, 14, false);
    assert_eq!(rig.ui.drag_scroll_deadline(), None);
    assert_eq!(rig.pass(200), Vec::<String>::new());
}

#[test]
fn one_that_does_not_scroll_is_asked_and_left() {
    let mut rig = Rig::new();
    rig.pick_up();
    rig.hold(4, 3);
    assert_eq!(rig.pass(70), ["scroll a 1"]);
}

#[test]
fn one_taken_off_the_screen_under_a_resting_drag_is_not_scrolled() {
    let mut rig = Rig::new();
    rig.pick_up();
    rig.hold(14, 3);
    rig.ui.detach(rig.b);
    assert_eq!(rig.pass(70), Vec::<String>::new());
}

#[test]
fn one_collapsed_under_a_resting_drag_is_not_scrolled_before_the_next_frame() {
    for parent in [false, true] {
        let mut rig = Rig::new();
        let root = rig.ui.parent(rig.b).unwrap();
        let holder = rig.ui.add(root, Container::row());
        rig.ui.style_mut(holder).unwrap().grow = 1.0;
        let c =
            Box_ { name: 'c', log: rig.log.clone(), takes: true, from: None, says: (false, false) };
        let c = rig.ui.add(holder, c);
        rig.ui.style_mut(c).unwrap().grow = 1.0;
        rig.ui.set_collapsed(rig.b, true);
        rig.ui.frame(&mut Quiet, &mut Vec::new());
        rig.pick_up();
        rig.hold(14, 3);
        assert_eq!(rig.pass(70), ["scroll c 1", "over c 4,3"]);
        rig.ui.set_collapsed(if parent { holder.into() } else { WidgetId::from(c) }, true);
        assert_eq!(rig.pass(70), Vec::<String>::new(), "parent {parent}");
    }
}

#[test]
fn the_root_which_no_collapse_hides_is_still_scrolled() {
    let mut rig = Rig::new();
    rig.pick_up();
    rig.hold(14, 3);
    let root = rig.ui.parent(rig.b).unwrap();
    rig.ui.set_collapsed(root, true);
    rig.ui.frame(&mut Quiet, &mut Vec::new());
    rig.log.borrow_mut().clear();
    assert_eq!(rig.pass(70), ["scroll b 1", "over b 4,3"]);
}

#[test]
fn a_drag_off_every_edge_wakes_nothing_and_the_beats_it_slept_through_are_over() {
    let mut rig = Rig::new();
    rig.pick_up();
    rig.hold(14, 1);
    assert_eq!(rig.ui.drag_scroll_deadline(), None);
    // the loop wakes for the pointer's next move, long after
    rig.ui.clock_mut().advance(Duration::from_millis(300));
    rig.ui.pass_drag_beats();
    rig.hold(14, 3);
    assert_eq!(rig.pass(0), Vec::<String>::new());
    assert_eq!(rig.ui.drag_scroll_deadline(), at(350));
    assert_eq!(rig.pass(50), ["scroll b 1", "over b 4,3"]);
}

#[test]
fn a_new_interval_is_for_the_next_drag() {
    let mut rig = Rig::new();
    rig.pick_up();
    rig.hold(14, 3);
    assert_eq!(rig.pass(7000), ["scroll b 1", "over b 4,3"]);
    rig.ui.set_drag_scroll_interval(Duration::from_millis(700));
    assert_eq!(rig.pass(70), ["scroll b 1", "over b 4,3"]);
    rig.send(MouseKind::Release, 0, 14, false);
    rig.pick_up();
    rig.hold(14, 3);
    assert_eq!(rig.pass(699), Vec::<String>::new());
    assert_eq!(rig.pass(1), ["scroll b 1", "over b 4,3"]);
}

#[test]
fn the_loops_deadline_covers_a_drag_at_an_edge() {
    let mut rig = Rig::new();
    rig.pick_up();
    rig.hold(14, 3);
    assert_eq!(rig.ui.next_deadline(), at(70));
}

#[test]
fn the_longest_interval_never_comes_due() {
    let mut rig = Rig::new();
    rig.ui.set_drag_scroll_interval(Duration::MAX);
    rig.pick_up();
    rig.hold(14, 3);
    assert_eq!(rig.ui.next_deadline(), Some(Duration::MAX));
    assert_eq!(rig.pass(500), Vec::<String>::new());
}

#[test]
fn a_zero_interval_scrolls_nothing() {
    let mut rig = Rig::new();
    rig.ui.set_drag_scroll_interval(Duration::ZERO);
    rig.pick_up();
    rig.hold(14, 3);
    assert_eq!(rig.ui.drag_scroll_deadline(), None);
    assert_eq!(rig.pass(500), Vec::<String>::new());
}

#[test]
fn a_hosted_drag_put_back_on_an_edge_waits_for_the_next_beat() {
    let Rig { mut ui, log, .. } = Rig::new();
    ui.set_clock(Clock::Virtual(Duration::ZERO));
    let terminal = HeadlessTerminal::new(Size { w: 20, h: 4 }).unwrap();
    let handle = terminal.handle();
    let mut host = AppHost::new().unwrap();
    host.set_clock(Clock::Virtual(Duration::ZERO));
    let id = host.add(ui, Quiet, terminal).unwrap();
    host.run_once();
    let advance = |host: &mut AppHost<Quiet>, ms| {
        host.clock_mut().advance(Duration::from_millis(ms));
        host.view_mut(id).unwrap().0.clock_mut().advance(Duration::from_millis(ms));
    };
    // picked up on `a` and left off every edge
    handle.input(b"\x1b[<0;3;2M\x1b[<32;4;2M\x1b[<32;15;2M");
    host.run_once();
    log.borrow_mut().clear();
    advance(&mut host, 300);
    handle.input(b"\x1b[<32;15;4M");
    host.run_once();
    assert_eq!(*log.borrow(), ["over b 4,3"]);
    log.borrow_mut().clear();
    advance(&mut host, 50);
    host.run_once();
    assert_eq!(*log.borrow(), ["scroll b 1", "over b 4,3"]);
}

#[test]
fn a_drag_brings_the_window_it_enters_to_the_front_where_it_stays() {
    use crate::geom::Point;
    use crate::widgets::{Backdrop, Modal};
    let mut rig = Rig::new();
    let mut window = |x| {
        let mut modal = Modal::new("w").backdrop(Backdrop::None);
        (modal.body_rows, modal.offset) = (1, Point::new(x, 0));
        (modal.force_width, modal.force_height) = (Some(8), Some(4));
        rig.ui.open(modal)
    };
    let (back, front) = (window(-6), window(6));
    rig.ui.frame(&mut Quiet, &mut Vec::new());
    let top = |rig: &Rig| rig.ui.overlay_at(1);
    // between the two windows, so that the press raises neither
    rig.send(MouseKind::Press, 0, 9, false);
    rig.send(MouseKind::Motion, 0, 10, false);
    assert_eq!(top(&rig), Some(front.into()));
    rig.send(MouseKind::Motion, 0, 3, false);
    assert_eq!(top(&rig), Some(back.into()));
    rig.send(MouseKind::Release, 0, 3, false);
    assert_eq!(top(&rig), Some(back.into()));
}

#[test]
fn a_held_drag_reaches_nothing_under_a_modal_before_its_first_frame() {
    use crate::widgets::Modal;
    let mut rig = Rig::new();
    rig.pick_up();
    rig.hold(14, 3);
    rig.ui.open(Modal::new("m"));
    // the beat that is due scrolls what the drag was over, which is under the modal from here on
    assert_eq!(rig.pass(70), ["scroll b 1", "leave b"]);
    assert_eq!(rig.pass(70), Vec::<String>::new());

    let mut rig = Rig::new();
    rig.pick_up();
    rig.hold(14, 1);
    rig.ui.open(Modal::new("m"));
    assert_eq!(rig.send(MouseKind::Release, 0, 14, false), ["leave b", "ended None"]);
}

#[test]
fn a_held_drag_raises_no_older_window_over_one_that_just_opened() {
    use crate::widgets::{Backdrop, Modal};
    let mut rig = Rig::new();
    rig.pick_up();
    rig.hold(14, 3);
    let mut window = Modal::new("w").backdrop(Backdrop::None);
    (window.force_width, window.force_height) = (Some(20), Some(4));
    rig.ui.open(window);
    rig.pass(0);
    let new = rig.ui.open(Modal::new("m"));
    assert_eq!(rig.pass(70), ["scroll b 1", "leave b"]);
    assert_eq!(rig.ui.overlay_at(1), Some(new.into()));
}
