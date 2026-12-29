//! A sign that something is going on.

use std::time::Duration;

use crate::anim::AnimId;
use crate::core::canvas::{Canvas, Part, PartState};
use crate::core::theme::ThemeRole;
use crate::core::{App, Cx, Flags, Node, Styled, View, Widget};
use crate::render::TextStyle;
use crate::{Color, Rect, Size};

const ONE: Rect = Rect::new(0, 0, 1, 1);

/// The dots going round, one step a frame.
pub(super) const FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

/// The dots in the ring of the graphical look, at a step of [`FRAMES`].
pub(super) fn ring(frame: usize, ink: Color, ground: Color) -> Part {
    let turn = (frame % FRAMES.len() * 256 / FRAMES.len()) as u8;
    Part::Spin { turn, ink, ground }
}

/// One cell that turns by itself, for work whose progress is unknown.
///
/// Its timer rests while it is off the screen, folded away, detached, or on the page under an
/// overlay that blocks it: it wakes nobody then, and goes on where it was when it shows again.
/// Inside a pop-up that another one covers it keeps its timer.
#[derive(Debug)]
pub struct Spinner {
    pub role: ThemeRole,
    every: Duration,
    frame: usize,
    timer: Option<AnimId>,
    /// Painted where it shows since the last step.
    drawn: bool,
}

impl Spinner {
    /// Takes `hz` steps a second; 12 looks well.
    pub fn new(hz: u32) -> Node<Self> {
        let spinner = Spinner {
            role: ThemeRole::Accent,
            every: Duration::from_secs(1) / hz.max(1),
            frame: 0,
            timer: None,
            drawn: false,
        };
        spinner.styled(|s| {
            s.width = Some(1);
            s.height = Some(1);
        })
    }

    fn run<A: App>(&mut self, cx: &mut Cx<'_, A, ()>, run: bool) {
        match self.timer {
            None if run => self.timer = Some(cx.ui.every(0, self.every)),
            Some(timer) if !run => {
                cx.ui.cancel(timer);
                self.timer = None;
            }
            _ => {}
        }
    }
}

impl Styled for Spinner {}

impl<A: App> Widget<A> for Spinner {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { as_painted: true, ..Flags::default() }
    }

    fn detached(&mut self, cx: &mut Cx<'_, A, ()>) {
        self.run(cx, false);
    }

    fn prepare(&mut self, cx: &mut Cx<'_, A, ()>) {
        let me = cx.ui.me();
        self.drawn = cx.ui.on_screen(me);
        self.run(cx, self.drawn);
    }

    fn measure(&mut self, _cx: &View<'_, A>, _room: Size) -> Size {
        Size::new(1, 1)
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let style = TextStyle { fg: cx.theme().get(self.role), ..TextStyle::default() };
        canvas.part(ring(self.frame, style.fg, style.bg), ONE, PartState::default());
        canvas.fill(style.bg);
        canvas.text(0, 0, FRAMES[self.frame], style);
    }

    fn tick(&mut self, cx: &mut Cx<'_, A, ()>, _key: u32, _cycle: i64) {
        // not painted since the last step: hidden by something that repaints nothing
        if std::mem::take(&mut self.drawn) {
            self.frame = (self.frame + 1) % FRAMES.len();
        } else {
            self.run(cx, false);
        }
    }
}

#[cfg(test)]
mod tests;
