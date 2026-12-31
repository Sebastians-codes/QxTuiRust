//! Pictures in a [`Ui`]: who paints which, and what the terminal can show.

use std::time::Duration;

use crate::Size;
use crate::core::ui::WidgetId;
use crate::core::{App, Ui};
use crate::render::{Cell, Style, image};
use crate::terminal::pictures::cells::Screen;
use crate::terminal::pictures::{Ask, Can, Colors, Format, Frames, GRACE, Pictures, Still, Ways};
use crate::terminal::{KeyParser, Presenter, Terminal, caps};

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

    /// Has it be among [`Gallery::take_arrived`] once painting it into `cells` shows it.
    pub(super) fn tell_when_there(&self, cells: Size) {
        self.pictures.tell_when_there(self.id.0, cells);
    }

    /// Whether painting it shows it.
    pub(super) fn is_there(&self) -> bool {
        self.pictures.is_there(self.id.0)
    }

    /// Whether the terminal has it by its number, so that a shape can name it.
    pub(super) fn is_shared(&self) -> bool {
        self.pictures.is_shared(self.id.0)
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        self.pictures.let_go(self.id.0);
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
    /// There from the start, for the screen itself may go the ways pictures do.
    pictures: Pictures,
    wanted: bool,
    /// The app wants the screen itself printed.
    printed: bool,
    /// When the terminal has had its time to answer.
    until: Option<Duration>,
    /// When images of pictures that are gone are to leave the terminal.
    clearing: Option<Duration>,
    /// Which widgets have which pictures on the screen.
    shown: Vec<(u32, WidgetId)>,
    /// What the widget being painted has painted so far.
    painted: Vec<u32>,
    news: Vec<u32>,
    /// The pictures on a screen that a layer dims, by their ids, and whether their cells are
    /// faint, as the terminal's side was last told.
    dimmed: Vec<(u32, bool)>,
    /// The same as they are looked for.
    found: Vec<(u32, bool)>,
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

/// The terminal's program and kind, by the names it gave them.
fn names(terminal: Option<&dyn Terminal>) -> (Option<String>, Option<String>) {
    match terminal.and_then(Terminal::identity) {
        Some(its) => (its.term_program, its.term),
        None => (std::env::var("TERM_PROGRAM").ok(), std::env::var("TERM").ok()),
    }
}

impl Gallery {
    pub fn brush(&mut self) -> Option<Brush<'_>> {
        let painted = &mut self.painted;
        painted.clear();
        self.wanted.then_some(Brush { pictures: &self.pictures, painted })
    }

    /// A brush for what is no widget, which keeps count of what it painted by itself.
    pub fn lent<'a>(&'a self, painted: &'a mut Vec<u32>) -> Option<Brush<'a>> {
        self.wanted.then_some(Brush { pictures: &self.pictures, painted })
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

    #[cfg(test)]
    pub fn link(&self) -> &Pictures {
        &self.pictures
    }

    /// What the screen goes over.
    pub fn screen(&self) -> Screen {
        Screen::new(self.pictures.clone())
    }

    /// Asks the terminal behind `presenter` what it can.
    pub fn connect(&mut self, presenter: &Presenter, terminal: &dyn Terminal, now: Duration) {
        let what = self.questions(Some(terminal));
        self.pictures.connect(presenter.graphics(), terminal.waker(), what);
        self.until = self.wanted.then(|| now + GRACE);
    }

    fn questions(&self, terminal: Option<&dyn Terminal>) -> Ask {
        if self.wanted {
            return Ask::All;
        }
        let (program, term) = names(terminal);
        if self.printed || caps::prints_questions(program.as_deref(), term.as_deref()) {
            Ask::Nothing
        } else {
            Ask::Link
        }
    }

    pub fn suspend(&self) {
        self.pictures.suspend();
    }

    pub fn entered(&mut self, same: bool, terminal: Option<&dyn Terminal>, now: Duration) {
        self.pictures.entered(same, self.questions(terminal));
        if !same {
            self.until = self.wanted.then(|| now + GRACE);
        }
    }

    /// Takes in what the terminal answered.
    pub fn hear(&self, parser: &mut KeyParser, terminal: &dyn Terminal) {
        if !parser.has_replies() {
            return;
        }
        let (program, term) = names(Some(terminal));
        self.pictures.hear(parser, program.as_deref(), term.as_deref());
    }

    /// The pictures that show by now, of those somebody waits for.
    pub fn take_arrived(&self) -> Vec<u32> {
        self.pictures.take_arrived()
    }

    /// When to look at the terminal's answers again, or to tidy up there.
    pub fn deadline(&self) -> Option<Duration> {
        self.until.into_iter().chain(self.clearing).min()
    }

    /// Takes images off the terminal that no cell shows any more, and sees when to do so again.
    /// Goes after whatever lets go of pictures in a frame, for that may be the last frame for long.
    pub fn tidy(&mut self, now: Duration) {
        if self.wanted {
            self.clearing = self.pictures.look_after(now);
        }
    }

    /// Looks which pictures are faint among the `cells` of a screen that a layer dims; without
    /// any there is none. One that is on it bright as well, above that layer, is not.
    pub fn dim(&mut self, cells: Option<&[Cell]>) {
        if !self.wanted || cells.is_none() && self.dimmed.is_empty() {
            return;
        }
        self.found.clear();
        for cell in cells.unwrap_or_default().iter().filter(|cell| cell.place().is_some()) {
            let one = (image::id(cell), cell.style().has(Style::FAINT));
            if self.found.last() != Some(&one) {
                self.found.push(one);
            }
        }
        self.found.sort_unstable();
        self.found.dedup_by_key(|&mut (id, _)| id);
        if self.found != self.dimmed {
            std::mem::swap(&mut self.found, &mut self.dimmed);
            self.pictures.dim(&self.dimmed);
        }
    }

    /// Stops waiting for the terminal when its time is up.
    fn tick(&mut self, now: Duration) {
        let Some(until) = self.until else { return };
        let over = until <= now;
        if over {
            self.pictures.give_up_waiting();
        }
        if over || !self.pictures.waiting() {
            self.until = None;
        }
    }

    fn colors(&self) -> Colors {
        self.pictures.can().colors
    }
}

/// What widgets read of it, and whether one has asked.
pub(crate) struct Looks {
    pub graphics: Graphics,
    pub asked: std::cell::Cell<bool>,
}

impl Default for Looks {
    fn default() -> Self {
        let graphics = Graphics { colors: Colors::Blocks, cell: Size::new(0, 0) };
        Self { graphics, asked: false.into() }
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
        self.gallery.pictures.allow(ways);
    }

    /// Whether the screen may go to the terminal as cells in memory both have, which it does
    /// where the terminal knows how unless this says no. It looks the same either way; as
    /// escape codes it can be recorded.
    pub fn allow_shared_cells(&mut self, allowed: bool) {
        self.gallery.pictures.allow_cells(allowed);
        if std::mem::replace(&mut self.gallery.printed, !allowed) && allowed {
            // it may not have been asked for them yet
            self.connect_pictures();
        }
    }

    pub(super) fn pictures(&mut self) -> &Pictures {
        if !std::mem::replace(&mut self.gallery.wanted, true) {
            self.connect_pictures();
        }
        &self.gallery.pictures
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
        if !self.gallery.wanted {
            return;
        }
        self.gallery.tick(self.now());
        let colors = self.gallery.colors();
        self.store.looks.graphics = Graphics { colors, cell: self.cell_pixels() };
        let mut news = std::mem::take(&mut self.gallery.news);
        self.gallery.pictures.take_news(&mut news);
        for at in 0..self.gallery.shown.len() {
            let (picture, by) = self.gallery.shown[at];
            if news.contains(&picture) {
                self.repaint_whole(by);
            }
        }
        self.drag_layer_follows(&news);
        self.follow_drag_pictures();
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
