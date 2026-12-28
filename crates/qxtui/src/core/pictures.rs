//! Pictures in a [`Ui`]: who paints which, and what the terminal can show.

use std::cell::Cell;
use std::time::Duration;

use crate::Size;
use crate::core::ui::WidgetId;
use crate::core::{App, Ui};
use crate::terminal::pictures::{Can, Colors, Format, Frames, GRACE, Pictures, Still, Ways};
use crate::terminal::{KeyParser, Presenter, Terminal, Waker};

/// Names a picture of one [`Ui`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PictureId(pub(super) u32);

/// A picture an app has made: it goes when this is dropped.
pub struct Picture {
    pictures: Pictures,
    id: PictureId,
}

impl Picture {
    /// What a canvas paints it by.
    pub fn id(&self) -> PictureId {
        self.id
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        self.pictures.remove(self.id.0);
    }
}

/// What a widget has to know of the terminal before it paints a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Graphics {
    pub colors: Colors,
    /// The size of a cell in pixels; 0 by 0 where the terminal doesn't say.
    pub cell: Size,
}

/// A [`Ui`]'s pictures. The terminal is asked nothing about them before an app wants one.
#[derive(Default)]
pub(super) struct Gallery {
    pictures: Option<Pictures>,
    ways: Ways,
    /// When the terminal has had its time to answer.
    until: Option<Duration>,
    /// Which widgets have which pictures on the screen.
    shown: Vec<(u32, WidgetId)>,
    /// What the widget being painted has painted so far.
    painted: Vec<u32>,
    news: Vec<u32>,
}

/// What a [`Canvas`](super::canvas::Canvas) paints pictures with.
pub(super) struct Brush<'a> {
    pub pictures: &'a Pictures,
    pub painted: &'a mut Vec<u32>,
}

impl Brush<'_> {
    /// The same for a canvas within the canvas.
    pub fn again(&mut self) -> Brush<'_> {
        Brush { pictures: self.pictures, painted: self.painted }
    }
}

impl Gallery {
    pub fn brush(&mut self) -> Option<Brush<'_>> {
        let painted = &mut self.painted;
        painted.clear();
        self.pictures.as_ref().map(|pictures| Brush { pictures, painted })
    }

    /// The widget has painted: all of itself, or only what `changed`.
    pub fn painted_by(&mut self, id: WidgetId, changed: bool) {
        if !changed && !self.shown.is_empty() {
            self.shown.retain(|&(_, by)| by != id);
        }
        for picture in self.painted.drain(..) {
            if !self.shown.contains(&(picture, id)) {
                self.shown.push((picture, id));
            }
        }
    }

    /// Asks the terminal behind `presenter`, if there are pictures to show in it.
    pub fn connect(
        &mut self,
        presenter: &Presenter,
        waker: Waker,
        now: Duration,
    ) -> Option<Pictures> {
        let pictures = self.pictures.as_ref()?;
        pictures.connect(presenter.graphics(), waker);
        self.until = Some(now + GRACE);
        Some(pictures.clone())
    }

    pub fn suspend(&self) {
        if let Some(pictures) = &self.pictures {
            pictures.suspend();
        }
    }

    pub fn entered(&mut self, same: bool, now: Duration) {
        if let Some(pictures) = &self.pictures {
            pictures.entered(same);
            if !same {
                self.until = Some(now + GRACE);
            }
        }
    }

    /// Takes in what the terminal answered.
    pub fn hear(&self, parser: &mut KeyParser, terminal: &dyn Terminal) {
        if !parser.has_replies() {
            return;
        }
        let Some(pictures) = &self.pictures else {
            while parser.take_reply().is_some() {}
            return;
        };
        let (program, term) = match terminal.identity() {
            Some(its) => (its.term_program, its.term),
            None => (std::env::var("TERM_PROGRAM").ok(), std::env::var("TERM").ok()),
        };
        pictures.hear(parser, program.as_deref(), term.as_deref());
    }

    /// When to look at the terminal's answers again.
    pub fn deadline(&self) -> Option<Duration> {
        self.until
    }

    /// Stops waiting for the terminal when its time is up.
    fn tick(&mut self, now: Duration) {
        let Some(pictures) = self.pictures.as_ref().filter(|_| self.until.is_some()) else {
            return;
        };
        let over = self.until.is_some_and(|until| until <= now);
        if over {
            pictures.give_up_waiting();
        }
        if over || !pictures.waiting() {
            self.until = None;
        }
    }

    fn colors(&self) -> Colors {
        self.pictures.as_ref().map_or(Colors::Blocks, |pictures| pictures.can().colors)
    }
}

/// What widgets read of it, and whether one has asked.
pub(crate) struct Looks {
    pub graphics: Graphics,
    pub asked: Cell<bool>,
}

impl Default for Looks {
    fn default() -> Self {
        let graphics = Graphics { colors: Colors::Blocks, cell: Size::new(0, 0) };
        Self { graphics, asked: Cell::new(false) }
    }
}

impl<A: App> Ui<A> {
    /// Adds a picture that stays as it is. It is on screen where a widget paints it with
    /// [`Canvas::picture`](super::canvas::Canvas::picture).
    pub fn picture(&mut self, still: Still) -> Picture {
        let pictures = self.pictures().clone();
        let id = PictureId(pictures.still(still));
        Picture { pictures, id }
    }

    /// Adds a picture that moves, and where its frames go in: from any thread, without a word
    /// to the frame loop.
    pub fn video(&mut self, size: Size, format: Format) -> (Picture, Frames) {
        let pictures = self.pictures().clone();
        let (id, frames) = pictures.video(size, format);
        (Picture { pictures, id: PictureId(id) }, frames)
    }

    /// How pictures look here and what video goes well. The terminal answers a moment after
    /// it was first asked: until then this is what every terminal can.
    pub fn pictures_can(&mut self) -> Can {
        self.pictures().can()
    }

    /// Which ways pictures may go to the terminal, to rule one out.
    pub fn allow_pictures(&mut self, ways: Ways) {
        self.gallery.ways = ways;
        if let Some(pictures) = &self.gallery.pictures {
            pictures.allow(ways);
        }
    }

    fn pictures(&mut self) -> &Pictures {
        if self.gallery.pictures.is_none() {
            let pictures = Pictures::default();
            pictures.allow(self.gallery.ways);
            self.gallery.pictures = Some(pictures);
            self.connect_pictures();
        }
        self.gallery.pictures.as_ref().expect("made above")
    }

    /// Once the widgets have run: asks the terminal what it can if one of them wants to know.
    /// Its answer brings the next frame, which nothing else may.
    pub(super) fn ask_for_pictures(&mut self) {
        if self.store.looks.asked.take() {
            self.pictures();
        }
    }

    /// Before a frame: marks the widgets whose pictures look different now.
    pub(super) fn follow_pictures(&mut self) {
        if self.gallery.pictures.is_none() {
            return;
        }
        self.gallery.tick(self.now());
        let colors = self.gallery.colors();
        self.store.looks.graphics = Graphics { colors, cell: self.cell_pixels() };
        let mut news = std::mem::take(&mut self.gallery.news);
        if let Some(pictures) = &self.gallery.pictures {
            pictures.take_news(&mut news);
        }
        for at in 0..self.gallery.shown.len() {
            let (picture, by) = self.gallery.shown[at];
            if news.contains(&picture) {
                self.repaint_whole(by);
            }
        }
        news.clear();
        self.gallery.news = news;
        if !self.gallery.shown.is_empty() {
            let store = &self.store;
            self.gallery.shown.retain(|&(_, by)| store.find(by).is_some());
        }
    }
}

#[cfg(test)]
mod tests;
