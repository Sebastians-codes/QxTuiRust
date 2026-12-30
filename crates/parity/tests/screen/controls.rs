//! A widget that says what it hears, for the input steps: `Controls.cs`.

use qxtui::core::canvas::Canvas;
use qxtui::core::{Cx, Drag, DragData, DropEffect, Flags, View, Widget, WidgetId};
use qxtui::render::TextStyle;
use qxtui::terminal::{KeyEvent, MouseEvent, MouseKind};
use qxtui::{Color, Point};

use super::Texts;

const FOCUS: i32 = 1;
const CLICK: i32 = 2;
const CAPTURES: i32 = 4;
const RIGHT_BUTTON: i32 = 8;
const KEYS: i32 = 16;
const MOUSE: i32 = 32;
const SOURCE: i32 = 64;
const TAKES: i32 = 128;
const SELECTS: i32 = 256;
const SCROLLS: i32 = 512;

pub fn told_key(k: &KeyEvent) -> String {
    format!(
        "{},{},{},{},{},{}",
        k.key as i32,
        u32::from(k.ch),
        u8::from(k.shift),
        u8::from(k.ctrl),
        u8::from(k.alt),
        k.kind as i32
    )
}

pub fn told_mouse(m: &MouseEvent) -> String {
    format!(
        "{},{},{},{},{},{},{}",
        m.x,
        m.y,
        m.button,
        m.kind as i32,
        u8::from(m.shift),
        u8::from(m.ctrl),
        u8::from(m.alt)
    )
}

pub struct Control {
    number: usize,
    bits: i32,
    used: u32,
    from: Option<Point>,
}

impl Control {
    pub fn new(number: usize) -> Self {
        Self { number, bits: 0, used: 0, from: None }
    }

    pub fn set(&mut self, bits: i32) {
        self.bits = bits;
    }

    fn take(&mut self, bit: i32) -> bool {
        let takes = self.bits & bit != 0;
        self.used += u32::from(takes);
        takes
    }
}

type Heard<'a> = Cx<'a, Texts, ()>;

impl Widget<Texts> for Control {
    type Event = ();

    fn paint(&mut self, cx: &View<'_, Texts>, canvas: &mut Canvas<'_>) {
        canvas.fill(Color::DEFAULT);
        let mark = |on: bool, c: char| if on { c } else { '-' };
        let state = format!(
            "{}{}{}{}{}",
            self.number,
            mark(cx.hovered(), 'h'),
            mark(cx.pressed(), 'p'),
            mark(cx.focused(), 'f'),
            self.used % 10
        );
        canvas.text(0, 0, &state, TextStyle::default());
    }

    fn flags(&self) -> Flags {
        Flags {
            focusable: self.bits & FOCUS != 0,
            clickable: self.bits & CLICK != 0,
            captures_mouse: self.bits & CAPTURES != 0,
            takes_right_button: self.bits & RIGHT_BUTTON != 0,
            rests: false,
            keeps_size: false,
            paints_by_children: false,
            fits_children: false,
            as_painted: false,
        }
    }

    fn key(&mut self, cx: &mut Heard<'_>, key: &KeyEvent) -> bool {
        cx.app.say(format_args!("key {} {}", self.number, told_key(key)));
        self.take(KEYS)
    }

    fn key_release(&mut self, cx: &mut Heard<'_>, key: &KeyEvent) -> bool {
        cx.app.say(format_args!("release {} {}", self.number, told_key(key)));
        self.take(KEYS)
    }

    fn select_all(&mut self, cx: &mut Heard<'_>) -> bool {
        cx.app.say(format_args!("select {}", self.number));
        let takes = self.take(SELECTS);
        if takes {
            cx.ui.repaint();
        }
        takes
    }

    fn descendant_focused(&mut self, cx: &mut Heard<'_>, focused: WidgetId) {
        let focused = cx.app.numbers[&focused];
        cx.app.say(format_args!("within {} {focused}", self.number));
    }

    fn mouse(&mut self, cx: &mut Heard<'_>, event: &MouseEvent) -> bool {
        cx.app.say(format_args!("mouse {} {}", self.number, told_mouse(event)));
        let at = Point::new(event.x, event.y);
        match event.kind {
            MouseKind::Press => self.from = Some(at),
            MouseKind::Release => self.from = None,
            MouseKind::Motion
                if self.bits & SOURCE != 0 && self.from.is_some_and(|from| from != at) =>
            {
                self.from = None;
                let data = DragData {
                    payload: Box::new(self.number),
                    label: "d".into(),
                    count: 1,
                    lift: None,
                };
                let me = cx.ui.me();
                cx.ui.begin_drag(me, data, at);
                return true;
            }
            _ => {}
        }
        self.take(MOUSE)
    }

    fn click(&mut self, cx: &mut Heard<'_>, at: Point) {
        cx.app.say(format_args!("click {} {},{}", self.number, at.x, at.y));
    }

    fn double_click(&mut self, cx: &mut Heard<'_>, at: Point) {
        cx.app.say(format_args!("double {} {},{}", self.number, at.x, at.y));
    }

    fn drag_over(&mut self, cx: &mut Heard<'_>, drag: &mut Drag, at: Point) -> DropEffect {
        let ctrl = u8::from(drag.ctrl());
        cx.app.say(format_args!("over {} {},{} {ctrl}", self.number, at.x, at.y));
        match (self.bits & TAKES != 0, drag.ctrl()) {
            (false, _) => DropEffect::None,
            (true, false) => DropEffect::Move,
            (true, true) => DropEffect::Copy,
        }
    }

    fn drag_auto_scroll(&mut self, cx: &mut Heard<'_>, dir: i32) -> bool {
        cx.app.say(format_args!("scroll {} {dir}", self.number));
        self.take(SCROLLS)
    }

    fn drag_leave(&mut self, cx: &mut Heard<'_>, _drag: &Drag) {
        cx.app.say(format_args!("leave {}", self.number));
    }

    fn dropped(&mut self, cx: &mut Heard<'_>, drag: &Drag, at: Point, effect: DropEffect) {
        let from = drag.payload().downcast_ref::<usize>().copied().unwrap_or(0);
        cx.app.say(format_args!("drop {} {from} {},{} {}", self.number, at.x, at.y, effect as i32));
    }

    fn drag_moved(&mut self, cx: &mut Heard<'_>, drag: &Drag) {
        let at = drag.at();
        cx.app.say(format_args!("moved {} {},{}", self.number, at.x, at.y));
    }

    fn drag_ended(&mut self, cx: &mut Heard<'_>, _drag: &Drag, effect: DropEffect) {
        cx.app.say(format_args!("ended {} {}", self.number, effect as i32));
    }
}
