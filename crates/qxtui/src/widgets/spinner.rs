//! A sign that something is going on.

use std::time::Duration;

use crate::Size;
use crate::anim::AnimId;
use crate::core::canvas::Canvas;
use crate::core::theme::ThemeRole;
use crate::core::{App, Cx, Node, Styled, View, Widget};
use crate::render::TextStyle;

/// The dots going round, one step a frame.
pub(super) const FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

/// One cell that turns by itself, for work whose progress is unknown.
///
/// It runs a timer only while it is seen: off the screen, folded away, detached or under an
/// overlay that hides it, it wakes nobody and goes on where it was when it shows again.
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

    // the clock starts here, not at the first frame, which may come a while later
    fn mounted(&mut self, cx: &mut Cx<'_, A, ()>) {
        self.drawn = true;
        self.run(cx, true);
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
