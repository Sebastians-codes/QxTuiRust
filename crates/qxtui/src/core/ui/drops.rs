//! Drops from other programs. A drag from outside is a [`Drag`] as any other, so
//! [`Widget::drag_over`] and [`Widget::dropped`] serve both; its payload is an [`Offer`].
//!
//! A terminal with kitty's drag protocol tells where the drag is and hands the data over
//! after the drop. Any other pastes the paths of what was dropped: a paste of nothing but
//! paths that exist is offered as a drop first, and stays a paste when no widget takes it.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;

use super::*;
use crate::Point;
use crate::terminal::MouseKind;
use crate::terminal::drops::{self, COPY, DropEvent, MOST_DATA, MOVE};

const URI_LIST: &str = "text/uri-list";

/// The most a paste can be and still be read as paths.
const MOST_PASTED: usize = 64 << 10;

/// What another program drags over the window, or has dropped on it.
pub struct Offer {
    kinds: Vec<String>,
    allowed: u8,
    wanted: usize,
    data: Vec<u8>,
    complete: bool,
    local: bool,
    pasted: bool,
    placed: bool,
}

impl Offer {
    fn new(kinds: &str, allowed: u8, local: bool) -> Self {
        let kinds: Vec<String> = kinds.split_ascii_whitespace().map(str::to_owned).collect();
        let text = |kind: &String| kind.starts_with("text/plain");
        let wanted = kinds.iter().position(|kind| kind == URI_LIST);
        let wanted = wanted.or_else(|| kinds.iter().position(text)).unwrap_or(0);
        Self {
            kinds,
            allowed,
            wanted,
            data: Vec::new(),
            complete: false,
            local,
            pasted: false,
            placed: true,
        }
    }

    /// The kinds of data on offer, as MIME types.
    pub fn kinds(&self) -> &[String] {
        &self.kinds
    }

    /// What the app that drags said of its files with [`Ui::drag_mark`].
    pub fn mark(&self) -> Option<&str> {
        self.kinds.iter().find_map(|kind| kind.strip_prefix(drops::MARK_COPY))
    }

    /// Whether the picture the other program drags says itself what a drop will do.
    pub(super) fn has_signs(&self) -> bool {
        self.kinds.iter().any(|kind| kind == drops::SIGNS)
    }

    /// The kind the drop will bring: files before text, unless [`Drag::want`] said otherwise.
    pub fn wanted(&self) -> &str {
        self.kinds.get(self.wanted).map_or("", String::as_str)
    }

    pub(super) fn want(&mut self, kind: &str) {
        if let Some(at) = self.kinds.iter().position(|offered| offered == kind) {
            self.wanted = at;
        }
    }

    /// Whether what is dragged is files. Which ones is not known before the drop.
    pub fn has_files(&self) -> bool {
        self.kinds.iter().any(|kind| kind == URI_LIST)
    }

    /// Whether whoever drags lets a drop do this.
    pub fn allows(&self, effect: DropEffect) -> bool {
        match effect {
            DropEffect::Copy => self.allowed & COPY != 0,
            // a marked drag is moved by the target itself
            DropEffect::Move => self.allowed & MOVE != 0 || self.mark().is_some(),
            DropEffect::None | DropEffect::Link => false,
        }
    }

    /// Whether it is a pasted path that stands for a drop. It may as well have been pasted
    /// with the keyboard: ask before doing what can't be taken back.
    pub fn is_pasted(&self) -> bool {
        self.pasted
    }

    /// Whether the drag's point is where the files are. It isn't for a pasted path where
    /// nobody says where it was dropped: then the focused widget is asked, and should do only
    /// what would be right wherever the files were let go.
    pub fn is_placed(&self) -> bool {
        self.placed
    }

    /// The data of [`Offer::wanted`]: only in [`Widget::dropped`].
    pub fn data(&self) -> Option<&[u8]> {
        self.complete.then_some(&*self.data)
    }

    /// The dropped files of this machine: only in [`Widget::dropped`]. None when the app
    /// runs on another machine than the terminal, where the same names are other files.
    pub fn paths(&self) -> Vec<PathBuf> {
        if !self.local || self.wanted() != URI_LIST {
            return Vec::new();
        }
        let lines = self.data().unwrap_or_default().split(|&b| b == b'\n' || b == b'\r');
        lines.filter_map(file_of).collect()
    }
}

/// Files dragged from a widget: the payload of a [`DragData`] that may leave the window.
/// A drag with a payload of its own says its files with [`Ui::drag_files`].
///
/// Where the terminal can start a drag of the window system for them
/// ([`Ui::offer_file_drags`]), it does, and they can be dropped on other programs. Over this
/// window they are still this drag, with this payload. Elsewhere the drag stays in the window.
/// [`Drag::files`] reads these and another program's.
pub struct FileDrag(pub Vec<PathBuf>);

impl Drag {
    /// Whether files are dragged.
    pub fn has_files(&self) -> bool {
        !self.out.is_empty() || self.offer().is_some_and(Offer::has_files)
    }

    /// The dragged files. Those of another program are known only in [`Widget::dropped`].
    pub fn files(&self) -> Vec<PathBuf> {
        match self.offer() {
            Some(offer) => offer.paths(),
            None => self.out.clone(),
        }
    }
}

/// The protocol's number for what a drop did or would do.
fn operation_of(effect: DropEffect) -> u8 {
    match effect {
        DropEffect::Copy => COPY,
        DropEffect::Move => MOVE,
        DropEffect::None | DropEffect::Link => 0,
    }
}

/// What the terminal is told a drop does: of a marked drag only ever a copy, as it offers
/// no more, whatever the target does with it.
fn told_of(drag: &Drag, effect: DropEffect) -> u8 {
    let marked = !drag.mark.is_empty() || drag.offer().is_some_and(|offer| offer.mark().is_some());
    match effect {
        DropEffect::Move if marked => COPY,
        _ => operation_of(effect),
    }
}

/// The path a line of a URI list names on this machine.
fn file_of(uri: &[u8]) -> Option<PathBuf> {
    let rest = uri.strip_prefix(b"file://")?;
    let slash = rest.iter().position(|&b| b == b'/')?;
    let (host, path) = rest.split_at(slash);
    if !host.is_empty() && !host.eq_ignore_ascii_case(b"localhost") {
        return None;
    }
    let mut bytes = Vec::with_capacity(path.len());
    let mut rest = path;
    while let Some((&b, tail)) = rest.split_first() {
        rest = tail;
        let hex = |b: u8| char::from(b).to_digit(16);
        match (b, tail) {
            (b'%', [high, low, after @ ..]) if hex(*high).is_some() && hex(*low).is_some() => {
                bytes.push((hex(*high)? * 16 + hex(*low)?) as u8);
                rest = after;
            }
            _ => bytes.push(b),
        }
    }
    // a name can't hold a zero byte: whoever wrote one meant another file than it names
    (!bytes.contains(&0)).then(|| PathBuf::from(OsString::from_vec(bytes)))
}

/// The words of pasted text, as a shell would read them: terminals quote dropped paths.
fn words(text: &str) -> Option<Vec<Vec<u8>>> {
    let mut words = Vec::new();
    let mut word: Option<Vec<u8>> = None;
    let mut quote = None;
    let mut bytes = text.bytes();
    while let Some(b) = bytes.next() {
        match (quote, b) {
            (None, b' ' | b'\t' | b'\r' | b'\n') => words.extend(word.take()),
            (None, b'\'' | b'"') => {
                quote = Some(b);
                word.get_or_insert_default();
            }
            (Some(open), _) if b == open => quote = None,
            (None | Some(b'"'), b'\\') => word.get_or_insert_default().push(bytes.next()?),
            _ => word.get_or_insert_default().push(b),
        }
    }
    words.extend(word);
    quote.is_none().then_some(words)
}

/// The paths of a paste that quotes none of them, as foot's on the alternate screen: each
/// is absolute, with a space before the next.
fn bare_paths(text: &str) -> Option<Vec<Vec<u8>>> {
    let paths = text.strip_prefix('/')?.split(" /");
    Some(paths.map(|path| [b"/", path.as_bytes()].concat()).collect())
}

/// The URI list of words that all name files that exist.
fn list_of(words: Vec<Vec<u8>>) -> Option<String> {
    let mut list = String::new();
    for word in words {
        let uri = match word.strip_prefix(b"/") {
            Some(_) => uri_of(&word),
            None => String::from_utf8(word).ok()?,
        };
        std::fs::symlink_metadata(file_of(uri.as_bytes())?).ok()?;
        list.push_str(&uri);
        list.push_str("\r\n");
    }
    (!list.is_empty()).then_some(list)
}

/// The URI list of a paste that is nothing but files that exist.
fn pasted_files(text: &str) -> Option<String> {
    if text.len() > MOST_PASTED {
        return None;
    }
    let text = text.trim();
    words(text).and_then(list_of).or_else(|| list_of(bare_paths(text)?))
}

fn uri_of(path: &[u8]) -> String {
    let mut uri = String::from("file://");
    for &b in path {
        match b {
            b'/' | b'-' | b'_' | b'.' | b'~' => uri.push(b.into()),
            _ if b.is_ascii_alphanumeric() => uri.push(b.into()),
            _ => _ = std::fmt::Write::write_fmt(&mut uri, format_args!("%{b:02X}")),
        }
    }
    uri
}

fn effect_of(operation: u8) -> DropEffect {
    match operation {
        COPY => DropEffect::Copy,
        MOVE => DropEffect::Move,
        _ => DropEffect::None,
    }
}

#[derive(Default)]
pub(super) struct Drops {
    on: bool,
    /// Set by a test in place of asking the terminal and the environment.
    local: Option<bool>,
    /// The drag from outside that is in [`Store::drag`], by its serial.
    over: Option<u32>,
    /// What the terminal was last told of it.
    said: Option<(u8, String)>,
    /// Let go, and waiting for its data.
    awaited: Option<Box<Drag>>,
    /// The terminal reports drags itself: what it pastes was not dropped.
    native: bool,
    /// Drags of files may be asked of the terminal.
    offering: bool,
    /// Set by a test in place of reading the machine's id.
    machine: Option<String>,
    /// The terminal took the held press for a drag, and none was asked for yet.
    gesture: bool,
    /// The serial of the drag the terminal was asked to take over.
    asked: Option<u32>,
    /// A drag the window system has: its source waits to hear how it ended.
    sent: Option<Box<Drag>>,
    /// What a drop of it would do where it is now, once somebody said.
    action: Option<u8>,
    /// Its target knows the mark and will move the files itself.
    moves: bool,
    /// Which of its pictures is under the pointer.
    shown: usize,
    /// The terminal can be told where a picture is held.
    holds: bool,
    /// The terminal said it shows no pictures: a drag that comes home is drawn here.
    no_pictures: bool,
}

impl<A: App> Ui<A> {
    /// Takes drags from other programs from here on, or no longer: see [`Offer`]. Off from
    /// the start, when the terminal pastes what is dropped on it.
    pub fn accept_drops(&mut self, on: bool) {
        if self.drops.on == on {
            return;
        }
        self.drops.on = on;
        if let Some(host) = &mut self.host {
            if !on && host.takes_drops {
                host.presenter.submit_control(drops::REFUSE_ALL);
            }
            host.takes_drops = on;
        }
        if on {
            self.ask_mode(drops::ACCEPT);
            // or a terminal without the protocol pastes paths as typed keys
            self.ask_mode(super::input::PASTE_ON);
        } else {
            self.modes.retain(|&mode| mode != drops::ACCEPT);
        }
    }

    /// Says which files the drag begun with [`Ui::begin_drag`] stands for, as a
    /// [`FileDrag`] would: they may leave the window.
    pub fn drag_files(&mut self, paths: Vec<PathBuf>) {
        let dragging = self.dragging;
        if let Some(drag) = self.store.drag.as_mut().filter(|_| dragging) {
            drag.out = paths;
        }
    }

    /// Marks the files of the drag begun with [`Ui::begin_drag`] as this app's: another app
    /// that knows the `mark` reads it with [`Offer::mark`] and may move them itself. Any other
    /// is offered a copy only. Its letters are ASCII letters, digits, `.`, `-` and `_`.
    ///
    /// [`DropEffect::Move`] at the end of a marked drag means the target did the moving:
    /// there is nothing left to delete.
    pub fn drag_mark(&mut self, mark: &str) {
        let dragging = self.dragging;
        if let Some(drag) = self.store.drag.as_mut().filter(|_| dragging) {
            let plain = |c: &char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
            drag.mark = mark.chars().filter(plain).collect();
        }
    }

    /// Lets a [`FileDrag`] leave the window from here on, or no longer. Off from the start.
    /// Terminals without kitty's drag protocol keep it inside.
    pub fn offer_file_drags(&mut self, on: bool) {
        if self.drops.offering == on {
            return;
        }
        self.drops.offering = on;
        let offer = self.file_drag_offer();
        if let Some(host) = &mut self.host {
            host.offers_drags = on;
            host.presenter.submit_control(&offer);
        }
    }

    /// What tells the terminal whether drags of files are asked for.
    pub(super) fn file_drag_offer(&self) -> Vec<u8> {
        if !self.drops.offering {
            return drops::OFFER_OFF.to_vec();
        }
        let read = || std::fs::read("/etc/machine-id").ok().map(|id| drops::machine_id(&id));
        drops::offer_on(self.drops.machine.clone().or_else(read).as_deref())
    }

    pub(super) fn offers_file_drags(&self) -> bool {
        self.drops.offering
    }

    /// Asks the terminal for the drag once it has seen the gesture and a widget drags files,
    /// whichever comes last.
    pub(super) fn ask_for_drag(&mut self) {
        let serial = self.drag_serial;
        if !self.drops.gesture
            || !self.drops.offering
            || !self.dragging
            || self.drops.asked == Some(serial)
            || !self.drop_is_local()
        {
            return;
        }
        let Some(drag) = self.store.drag.as_ref().filter(|drag| !drag.waits()) else { return };
        let mut list = String::new();
        for path in drag.out.iter().filter(|path| path.is_absolute()) {
            list.push_str(&uri_of(path.as_os_str().as_encoded_bytes()));
            list.push_str("\r\n");
        }
        if !list.is_empty() {
            // the window system shows the pictures over other windows too, unless the terminal
            // shows none: then their targets have to say it
            let signed = |effect| {
                let says = |look: &DragPicture| look.answer == Some(effect) && !look.makes_way;
                drag.pictures().iter().any(says)
            };
            let signs =
                !self.drops.no_pictures && signed(DropEffect::Copy) && signed(DropEffect::Move);
            let mut asking = drops::offer(list.as_bytes(), &drag.mark, signs);
            for (at, look) in drag.pictures().iter().enumerate() {
                let hold = self.drops.holds.then_some(look.hold);
                drops::picture(&mut asking, at, look.size, hold, &look.rgba);
            }
            asking.extend_from_slice(drops::START);
            (self.drops.gesture, self.drops.asked) = (false, Some(serial));
            // the window system draws it from here on
            self.overlays.changed = true;
            self.send_drop(&asking);
        }
    }

    /// The window system has the drag now: it leaves this one's hands.
    fn drag_was_taken(&mut self, app: &mut A) {
        let asked = self.drops.asked.take();
        let ours = self.dragging && asked == Some(self.drag_serial);
        let Some(mut drag) = self.store.drag.take_if(|drag| ours && asked == Some(drag.serial))
        else {
            // let go or called off meanwhile: what was done here is all that happens
            self.send_drop(drops::CANCEL);
            return;
        };
        self.dragging = false;
        self.overlays.changed = true;
        self.hide_drag_layer();
        self.close_drag_layer(&drag);
        self.reset_hover();
        if let Some(target) = drag.target.take() {
            self.call(target, |w, ui| w.drag_leave(app, ui, target, &drag));
        }
        (self.drops.action, self.drops.moves, self.drops.shown) = (None, false, 0);
        self.drops.sent = Some(Box::new(drag));
    }

    /// Whether the drag over the window is the one this window sent out.
    fn home(&self) -> bool {
        self.outside_drag() && self.store.drag.as_ref().is_some_and(|drag| !drag.out.is_empty())
    }

    /// Our own drag is over the window again: the widgets see it as the drag it was.
    fn come_home(&mut self) {
        let Some(mut drag) = self.drops.sent.take_if(|_| !self.dragging) else { return };
        self.drag_serial = self.drag_serial.wrapping_add(1);
        drag.serial = self.drag_serial;
        self.dragging = true;
        self.store.drag = Some(*drag);
        (self.drops.over, self.drops.said) = (Some(self.drag_serial), None);
        // the terminal's own pictures travel with the pointer here too, where it shows any
        if self.drops.no_pictures {
            self.open_drag_layer();
        }
    }

    /// A drag called off over this window, after it came back to it: the window system still
    /// runs its own, which would go on as a stranger's.
    pub(super) fn call_off_at_home(&mut self) {
        if self.home() {
            self.send_drop(drops::CANCEL);
        }
    }

    /// Our own drag left the window: the window system still has it.
    fn leave_home(&mut self, app: &mut A) {
        if !self.home() {
            return;
        }
        let Some(mut drag) = self.store.drag.take() else { return };
        self.dragging = false;
        self.overlays.changed = true;
        self.close_drag_layer(&drag);
        self.reset_hover();
        if let Some(target) = drag.target.take() {
            self.call(target, |w, ui| w.drag_leave(app, ui, target, &drag));
        }
        self.drops.sent = Some(Box::new(drag));
    }

    fn drag_was_finished(&mut self, app: &mut A, cancelled: bool) {
        self.leave_home(app);
        let Some(drag) = self.drops.sent.take() else { return };
        let effect = match cancelled {
            true => DropEffect::None,
            false => self.would_do().unwrap_or(DropEffect::None),
        };
        self.end_drag(app, *drag, effect);
    }

    /// What a drop of the drag that is away would do where it is, once somebody said.
    fn would_do(&self) -> Option<DropEffect> {
        let effect = effect_of(self.drops.action?);
        Some(match effect {
            DropEffect::Copy if self.drops.moves => DropEffect::Move,
            _ => effect,
        })
    }

    /// Calls off the drag that is away, over another window or none. `false`: none is.
    pub(super) fn call_off_away(&mut self, app: &mut A) -> bool {
        let away = self.drops.sent.is_some() && !self.dragging;
        if away {
            self.send_drop(drops::CANCEL);
            // at once: the terminal's word of it finds nothing left
            self.drag_was_finished(app, true);
        }
        away
    }

    /// Whether the terminal was asked to take `drag` over, and has not said no.
    pub(super) fn was_asked_for(&self, drag: &Drag) -> bool {
        self.drops.asked == Some(drag.serial)
    }

    /// Has the picture under the pointer say what a drop would do where the drag is now.
    pub(super) fn show_drag_picture(&mut self) {
        let (drag, answer, makes_way) = match (&self.store.drag, &self.drops.sent) {
            // over this window again, where its widgets say
            (Some(home), _) if self.home() => (home, home.answer(), home.makes_way),
            (_, Some(sent)) if !self.outside_drag() => (&**sent, self.would_do(), false),
            // inside one of its handlers
            _ => return,
        };
        let pictures = drag.pictures();
        let index = drag::fitting(pictures, answer, makes_way);
        if index != self.drops.shown && index < pictures.len() {
            self.drops.shown = index;
            self.send_drop(&drops::show(index));
        }
    }

    pub(super) fn accepts_drops(&self) -> bool {
        self.drops.on
    }

    fn send_drop(&mut self, bytes: &[u8]) {
        if let Some(host) = &mut self.host {
            host.presenter.submit_control(bytes);
        }
    }

    /// Whether the paths the terminal tells are this machine's: over ssh they are not.
    fn drop_is_local(&self) -> bool {
        let here = || std::env::var_os("SSH_CONNECTION").is_none();
        let local = || self.host.as_ref().is_some_and(|host| host.terminal.is_local()) && here();
        self.drops.local.unwrap_or_else(local)
    }

    pub(super) fn outside_drag(&self) -> bool {
        self.dragging && self.drops.over == Some(self.drag_serial)
    }

    /// Another terminal is there: what the last one was in the middle of is gone with it.
    pub(super) fn forget_drops(&mut self) {
        if self.outside_drag() {
            self.cancel_drag();
        }
        (self.drops.awaited, self.drops.said, self.drops.native) = (None, None, false);
        (self.drops.holds, self.drops.no_pictures) = (false, false);
        (self.drops.gesture, self.drops.asked, self.drops.sent) = (false, None, None);
    }

    /// The pointer is the terminal's while another program drags: a report of it means that
    /// drag ended without a word.
    pub(super) fn end_lost_drop(&mut self, app: &mut A, event: &MouseEvent) {
        let kind = event.kind;
        if matches!(kind, MouseKind::Press | MouseKind::Release) {
            self.drops.gesture = false;
        }
        // a new press, and the end of the last drag never came
        if kind == MouseKind::Press {
            self.drag_was_finished(app, true);
        }
        // a terminal may report the held pointer to say which keys are down, over its own
        // drag and over one that is marked
        let marked = || {
            let offer = self.store.drag.as_ref().and_then(Drag::offer);
            self.outside_drag() && offer.is_some_and(|offer| offer.mark().is_some())
        };
        let keys = kind == MouseKind::Motion && event.button < 3 && (self.home() || marked());
        if self.outside_drag() && !keys {
            self.end_cancelled(app);
        }
    }

    pub(super) fn dispatch_drop(&mut self, app: &mut A, event: DropEvent) {
        let heard = match event {
            DropEvent::Supported { .. } => true,
            DropEvent::Gesture
            | DropEvent::Started
            | DropEvent::Refused
            | DropEvent::Action(_)
            | DropEvent::Accepted(_)
            | DropEvent::Finished { .. } => self.drops.offering,
            _ => self.drops.on,
        };
        if !heard {
            return;
        }
        self.store.acts = self.store.acts.wrapping_add(1);
        self.drops.native = true;
        self.settle(app);
        match event {
            DropEvent::Over { x, y, allowed, kinds } => {
                self.drag_from_outside(app, Point::new(x, y), allowed, kinds);
            }
            DropEvent::Left => {
                if self.home() {
                    self.leave_home(app);
                } else if self.outside_drag() {
                    self.end_cancelled(app);
                }
                self.drops.said = None;
            }
            DropEvent::Dropped { x, y, allowed, kinds } => {
                self.drag_from_outside(app, Point::new(x, y), allowed, Some(kinds));
                self.let_go_of_drop(app);
            }
            DropEvent::Data { index, bytes } => self.take_data(app, index, &bytes),
            DropEvent::Complete { index } => self.finish_drop(app, index),
            DropEvent::Failed { index } => {
                if self.awaited(index).is_some() {
                    self.give_up_drop(app);
                }
            }
            DropEvent::Supported { holds, pictures } => {
                (self.drops.holds, self.drops.no_pictures) = (holds, !pictures);
            }
            DropEvent::Lost => {
                self.drops.awaited = None;
                if self.outside_drag() {
                    self.end_cancelled(app);
                }
                self.drops.said = None;
                // the source may be waiting to hear
                self.send_drop(&drops::finish(0));
            }
            DropEvent::Gesture => {
                self.drops.gesture = true;
                self.ask_for_drag();
            }
            DropEvent::Started => self.drag_was_taken(app),
            // it stays a drag within the window
            DropEvent::Refused => (self.drops.asked, self.overlays.changed) = (None, true),
            DropEvent::Action(operation) => {
                // no target any more: the next one says anew
                self.drops.moves &= operation != 0;
                self.drops.action = Some(operation);
            }
            // the third of what a marked drag offers is for moving
            DropEvent::Accepted(index) => self.drops.moves = index == 2,
            DropEvent::Finished { cancelled } => self.drag_was_finished(app, cancelled),
        }
        self.settle(app);
    }

    fn drag_from_outside(&mut self, app: &mut A, at: Point, allowed: u8, kinds: Option<String>) {
        self.give_up_drop(app);
        self.come_home();
        if !self.outside_drag() {
            // one of the app's own is running, or this one was called off
            let Some(kinds) = kinds.as_deref().filter(|_| !self.dragging) else {
                self.tell_drop(0, "");
                return;
            };
            self.begin_outside_drag(Offer::new(kinds, allowed, self.drop_is_local()), at);
        }
        let Some(drag) = &mut self.store.drag else { return };
        drag.at_cell(at);
        if let Some(offer) = drag.offer_mut() {
            offer.allowed = allowed;
            if let Some(kinds) = kinds
                && !kinds.split_ascii_whitespace().eq(offer.kinds.iter())
            {
                *offer = Offer::new(&kinds, allowed, offer.local);
            }
        }
        self.overlays.changed = true;
        self.resolve_drag(app);
        if self.home() {
            self.tell_source_moved(app);
        }
    }

    fn begin_outside_drag(&mut self, offer: Offer, at: Point) {
        let data = DragData { payload: Box::new(offer), ..DragData::default() };
        // no widget is its source
        let nobody = WidgetId { ui: 0, index: NONE, generation: 0 };
        self.start_drag(nobody, data, at);
        self.drops.over = Some(self.drag_serial);
        self.drops.said = None;
    }

    /// Tells the terminal what a drop here would do, when that changed.
    pub(super) fn answer_drop(&mut self) {
        if self.drops.said.is_none() && !self.outside_drag() {
            return;
        }
        let (operation, kind) = match &self.store.drag {
            Some(drag) if self.outside_drag() => {
                let operation = told_of(drag, drag.effect);
                let wanted = drag.offer().map_or(URI_LIST, Offer::wanted);
                let mark = drag.offer().and_then(Offer::mark);
                // first the kind that says to the source what will be done with its files
                let kind = match mark {
                    Some(mark) if drag.effect == DropEffect::Move => {
                        format!("{}{mark} {wanted}", drops::MARK_MOVE)
                    }
                    Some(mark) => format!("{}{mark} {wanted}", drops::MARK_COPY),
                    None => wanted.to_owned(),
                };
                (operation, kind)
            }
            // inside one of its handlers
            None if self.outside_drag() => return,
            _ => (0, String::new()),
        };
        self.tell_drop(operation, &kind);
    }

    fn tell_drop(&mut self, operation: u8, kind: &str) {
        let said = self.drops.said.as_ref();
        if said.is_some_and(|(was, what)| *was == operation && what == kind) {
            return;
        }
        self.drops.said = Some((operation, kind.to_owned()));
        self.send_drop(&drops::answer(operation, kind));
    }

    /// The drag is over its target and was let go: the target stands, and the data is asked
    /// for. The app goes on meanwhile.
    fn let_go_of_drop(&mut self, app: &mut A) {
        if !self.outside_drag() {
            self.send_drop(&drops::finish(0));
            return;
        }
        let Some(mut drag) = self.store.drag.take() else { return };
        self.dragging = false;
        self.drops.said = None;
        self.overlays.changed = true;
        self.close_drag_layer(&drag);
        self.reset_hover();
        if let Some(target) = drag.target {
            self.call(target, |w, ui| w.drag_leave(app, ui, target, &drag));
        }
        // our own needs no data from the terminal
        if !drag.out.is_empty() {
            let done = self.hand_over_drop(app, &drag);
            self.send_drop(&drops::finish(told_of(&drag, done)));
            drag.target = None;
            self.end_drag(app, drag, done);
            return;
        }
        match drag.offer().map(|offer| offer.wanted) {
            Some(wanted) if drag.target.is_some() => {
                self.send_drop(&drops::ask(wanted as u32 + 1));
                self.drops.awaited = Some(Box::new(drag));
            }
            _ => {
                drag.target = None;
                self.send_drop(&drops::finish(0));
            }
        }
    }

    fn awaited(&mut self, index: u32) -> Option<&mut Offer> {
        let offer = self.drops.awaited.as_mut()?.offer_mut()?;
        (offer.wanted as u32 + 1 == index).then_some(offer)
    }

    fn take_data(&mut self, app: &mut A, index: u32, bytes: &[u8]) {
        let Some(offer) = self.awaited(index) else { return };
        if offer.data.len() + bytes.len() > MOST_DATA {
            self.give_up_drop(app);
            return;
        }
        offer.data.extend_from_slice(bytes);
    }

    fn give_up_drop(&mut self, app: &mut A) {
        if self.drops.awaited.take().is_some() {
            self.send_drop(&drops::finish(0));
            self.settle(app);
        }
    }

    fn finish_drop(&mut self, app: &mut A, index: u32) {
        let Some(offer) = self.awaited(index) else { return };
        offer.complete = true;
        let Some(drag) = self.drops.awaited.take() else { return };
        let done = self.hand_over_drop(app, &drag);
        self.send_drop(&drops::finish(told_of(&drag, done)));
    }

    fn hand_over_drop(&mut self, app: &mut A, drag: &Drag) -> DropEffect {
        let Some(target) = drag.target.filter(|&id| self.is_mounted(id)) else {
            return DropEffect::None;
        };
        let local = self.local(target, drag.at);
        let effect = drag.effect;
        self.call(target, |w, ui| w.dropped(app, ui, target, drag, local, effect));
        self.invalidate(target);
        effect
    }

    /// Tells the terminal of a button that went down, where a paste may later stand for a drop:
    /// the desktop learns from it where the cells are.
    pub(super) fn learn_cells(&mut self, on: Point) {
        if !self.drops.on || self.drops.native || !self.drop_is_local() {
            return;
        }
        let cell = self.cell_pixels();
        let cell = u16::try_from(cell.w).ok().zip(u16::try_from(cell.h).ok());
        if let (Some(host), Some(cell)) = (self.host.as_mut(), cell) {
            host.terminal.pressed(on, cell);
        }
    }

    /// Offers a paste as a drop, where it is nothing but files. `true`: a widget took it.
    pub(super) fn drop_pasted(&mut self, app: &mut A, text: &str) -> bool {
        if !self.drops.on || self.drops.native || self.dragging || !self.drop_is_local() {
            return false;
        }
        let Some(list) = pasted_files(text) else { return false };
        let mut offer = Offer::new(URI_LIST, COPY, true);
        offer.data = list.into_bytes();
        offer.pasted = true;
        // where the desktop says the pointer is, then where the keyboard is. A pointer still
        // where the terminal last told of it hasn't been away to drag anything here: that
        // place is from before, or the paste is the keyboard's. So it may be where the
        // terminal never told of it
        let cell = self.cell_pixels();
        let told = self.pointer();
        let dropped_at = self.host.as_ref().and_then(|host| {
            let cell = (u16::try_from(cell.w).ok()?, u16::try_from(cell.h).ok()?);
            host.terminal.pointed_cell(cell).filter(|&at| told.is_some_and(|told| told != at))
        });
        let focused = self.focused().map(|id| {
            let rect = self.rect(id);
            Point::new(rect.x, rect.y)
        });
        self.begin_outside_drag(offer, Point::new(-1, -1));
        let places = [dropped_at.map(|at| (at, true)), focused.map(|at| (at, false))];
        for (at, placed) in places.into_iter().flatten() {
            let Some(drag) = &mut self.store.drag else { break };
            drag.at = at;
            if let Some(offer) = drag.offer_mut() {
                offer.placed = placed;
            }
            self.resolve_drag(app);
            if self.store.drag.as_ref().is_some_and(|drag| drag.target.is_some()) {
                break;
            }
        }
        let Some(mut drag) = self.store.drag.take() else { return false };
        self.dragging = false;
        self.overlays.changed = true;
        self.close_drag_layer(&drag);
        self.reset_hover();
        if let Some(target) = drag.target {
            self.call(target, |w, ui| w.drag_leave(app, ui, target, &drag));
        }
        if let Some(offer) = drag.offer_mut() {
            offer.complete = true;
        }
        let taken = self.hand_over_drop(app, &drag) != DropEffect::None;
        drag.target = None;
        self.settle(app);
        taken
    }
}

#[cfg(test)]
mod tests;
