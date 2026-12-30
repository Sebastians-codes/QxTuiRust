//! Taking over the button the user holds in the terminal, and dragging with it.
//!
//! Only the program that got a button's press may start a drag with it, and that is the
//! terminal. So the helper lays a surface of its own under the pointer, has the compositor end
//! the terminal's hold on the button, presses it on that surface with a virtual pointer, and
//! starts the drag from there. The user's finger never lifted: letting go is the drop.
//!
//! Hyprland ends the terminal's hold when a surface that asks for the keyboard is mapped, and a
//! small one under the pointer does. niri doesn't, and doesn't say where the pointer is, but all
//! pointers there share one set of held buttons: a virtual release ends the hold, and the surface
//! covers the whole screen.
//!
//! xic needs none of that: it lets a program that runs inside the window with the press ask for
//! the drag to be its own.
//!
//! Everything made here (surfaces, the virtual pointer and its press) is the connection's, and
//! goes with it however the helper ends.

use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::{MemfdFlags, OFlags, fcntl_getfl, fcntl_setfl, memfd_create};
use rustix::io::Errno;

use crate::wayland::{Arg, DISPLAY, Event, Wayland};
use crate::{Pictures, icon};
use qxdrag::hyprland::Hyprland;

const LEFT: u32 = 0x110;
/// The side of the surface laid under the pointer on Hyprland.
const BOX: i32 = 96;
const TYPE: &str = "text/uri-list";

/// The surface under the pointer and what it shows.
#[derive(Default)]
struct Icon {
    surface: u32,
    viewport: u32,
    pictures: Pictures,
    files: usize,
    /// The buffers made for what is shown and for what is refused.
    buffers: [u32; 2],
    /// Where the pointer is on the surface as it is now.
    hot: (i32, i32),
}
/// xic's protocol for a drag with the press held on the window a program runs inside.
const PRESS_DRAG: &str = "xic_press_drag_v1";

/// Whether this desktop has xic's way.
pub fn xic_offered() -> bool {
    Wayland::connect()
        .and_then(|mut wayland| wayland.globals())
        .is_ok_and(|(_, globals)| globals.iter().any(|g| g.1 == PRESS_DRAG))
}

pub enum Compositor<'a> {
    Xic,
    Hyprland(&'a Hyprland),
    Niri,
}

/// The objects of a connection, and what has come of them so far.
struct Session {
    wayland: Wayland,
    compositor: u32,
    shm: u32,
    devices: u32,
    pointers: u32,
    layers: u32,
    seat: u32,
    /// xic's object that starts drags, and whether it started the one asked for.
    presses: u32,
    answer: Option<bool>,
    /// Scales a picture to the size it is shown in, where the desktop can.
    viewporter: u32,
    icon: Icon,
    under: Under,
    device: u32,
    surface: u32,
    layer: u32,
    pointer: u32,
    /// The virtual pointer, once made.
    hand: u32,
    started: Instant,

    synced: u32,
    size: Option<(i32, i32)>,
    closed: bool,
    entered: bool,
    serial: Option<u32>,
    /// The button came up on our surface: the user's own letting go, before there was a drag.
    let_go: bool,

    source: u32,
    addresses: String,
    dropped: bool,
    finished: Option<bool>,
    /// When the files were last read after the drop: a read before it, while hovering, says
    /// nothing about whether the drop's has come.
    read_after_drop: Option<Instant>,
}

/// What was last heard of what is under the pointer. A compositor says nothing of
/// an action that stayed as it was, so each is kept until it is told otherwise.
#[derive(Clone, Copy)]
struct Under {
    target: bool,
    action: bool,
}

impl Default for Under {
    /// Until told otherwise the files are taken.
    fn default() -> Self {
        Self { target: true, action: true }
    }
}

impl Under {
    fn takes(self) -> bool {
        self.target && self.action
    }
}

fn timed_out(what: &str) -> io::Error {
    io::Error::other(what.to_owned())
}

impl Session {
    /// Binds what a drag needs: xic's way, or what taking the button over takes.
    fn open(xic: bool) -> io::Result<Self> {
        let mut wayland = Wayland::connect()?;
        let (registry, globals) = wayland.globals()?;
        let mut bind = |interface: &str, most: u32| {
            let Some((name, _, version)) = globals.iter().find(|g| g.1 == interface) else {
                return Err(timed_out(&format!("the compositor has no {interface}")));
            };
            let id = wayland.id();
            let args = [
                Arg::Uint(*name),
                Arg::Str(interface),
                Arg::Uint(most.min(*version)),
                Arg::Uint(id),
            ];
            wayland.send(registry, 0, &args)?;
            Ok(id)
        };
        let compositor = bind("wl_compositor", 4)?;
        let shm = bind("wl_shm", 1)?;
        let seat = bind("wl_seat", 5)?;
        let devices = bind("wl_data_device_manager", 3)?;
        let presses = if xic { bind(PRESS_DRAG, 1)? } else { 0 };
        let layers = if xic { 0 } else { bind("zwlr_layer_shell_v1", 4)? };
        let pointers = if xic { 0 } else { bind("zwlr_virtual_pointer_manager_v1", 1)? };
        let viewporter = bind("wp_viewporter", 1).unwrap_or(0);
        Ok(Self {
            viewporter,
            icon: Icon::default(),
            under: Under::default(),
            wayland,
            compositor,
            shm,
            devices,
            pointers,
            layers,
            seat,
            presses,
            answer: None,
            device: 0,
            surface: 0,
            layer: 0,
            pointer: 0,
            hand: 0,
            started: Instant::now(),
            synced: 0,
            size: None,
            closed: false,
            entered: false,
            serial: None,
            let_go: false,
            source: 0,
            addresses: String::new(),
            dropped: false,
            finished: None,
            read_after_drop: None,
        })
    }

    fn send(&mut self, object: u32, opcode: u16, args: &[Arg<'_>]) -> io::Result<()> {
        self.wayland.send(object, opcode, args)
    }

    /// Creates an object by `object`'s request `opcode`, whose first argument is its number.
    fn make(&mut self, object: u32, opcode: u16, rest: &[Arg<'_>]) -> io::Result<u32> {
        let id = self.wayland.id();
        let mut args = vec![Arg::Uint(id)];
        args.extend(rest.iter().map(|arg| match *arg {
            Arg::Uint(v) => Arg::Uint(v),
            Arg::Int(v) => Arg::Int(v),
            Arg::Fixed(v) => Arg::Fixed(v),
            Arg::Str(v) => Arg::Str(v),
        }));
        self.send(object, opcode, &args)?;
        Ok(id)
    }

    /// Takes in what arrives within `wait`: one event at most.
    fn pump(&mut self, wait: Duration) -> io::Result<()> {
        if let Some(event) = self.wayland.next(wait)? {
            self.take(event)?;
        }
        Ok(())
    }

    /// Pumps until `done` or `limit` has passed; whether it was done.
    fn wait(&mut self, limit: Duration, done: impl Fn(&Self) -> bool) -> io::Result<bool> {
        let end = Instant::now() + limit;
        while !done(self) {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(false);
            }
            self.pump(left)?;
        }
        Ok(true)
    }

    fn take(&mut self, mut event: Event) -> io::Result<()> {
        let opcode = event.opcode;
        if event.object == self.synced {
            self.synced = 0;
        } else if event.object == self.presses {
            self.answer = Some(opcode == 0);
        } else if event.object == self.layer && opcode == 0 {
            let serial = event.uint();
            self.size = Some((event.uint() as i32, event.uint() as i32));
            self.send(self.layer, 6, &[Arg::Uint(serial)])?;
        } else if event.object == self.layer && opcode == 1 {
            self.closed = true;
        } else if event.object == self.pointer {
            match opcode {
                0 => {
                    event.uint();
                    self.entered = event.uint() == self.surface;
                }
                1 => {
                    event.uint();
                    self.entered &= event.uint() != self.surface || self.serial.is_some();
                }
                3 => {
                    let serial = event.uint();
                    event.uint();
                    let (button, state) = (event.uint(), event.uint());
                    log(&format!(
                        "button {button} {state} entered {} at {}",
                        self.entered,
                        self.now()
                    ));
                    if (button, state) == (LEFT, 1) && self.entered {
                        self.serial.get_or_insert(serial);
                    }
                    self.let_go |= (button, state) == (LEFT, 0);
                }
                _ => {}
            }
        } else if event.object == self.source {
            log(&format!("source event {opcode}"));
            match opcode {
                // asked for what is dragged, on hovering as well as after the drop
                1 => {
                    let kind = event.string();
                    if let Some(fd) = self.wayland.take_fd()
                        && kind == TYPE
                    {
                        // a reader that went away or stuck is no concern of the drag's
                        let _ = write_within(&fd, self.addresses.as_bytes(), PATIENCE);
                        if self.dropped {
                            self.read_after_drop = Some(Instant::now());
                        }
                    }
                }
                2 => self.finished = Some(false),
                // over nothing there is no target, and over one that refuses no action
                0 => {
                    let target = !event.string().is_empty();
                    self.hear(Under { target, ..self.under })?;
                }
                5 => {
                    let action = event.uint() != 0;
                    self.hear(Under { action, ..self.under })?;
                }
                3 => self.dropped = true,
                4 => self.finished = Some(true),
                _ => {}
            }
        }
        Ok(())
    }

    fn hear(&mut self, under: Under) -> io::Result<()> {
        let was = std::mem::replace(&mut self.under, under).takes();
        if was != under.takes() && self.icon.surface != 0 && self.icon.pictures.refused.is_some() {
            self.paint()?;
        }
        Ok(())
    }

    /// Waits until the compositor has seen all that was sent.
    fn sync(&mut self) -> io::Result<()> {
        self.synced = self.wayland.id();
        self.send(DISPLAY, 0, &[Arg::Uint(self.synced)])?;
        match self.wait(Duration::from_secs(2), |s| s.synced == 0)? {
            true => Ok(()),
            false => Err(timed_out("the compositor doesn't answer")),
        }
    }

    /// A buffer of these premultiplied ARGB pixels; with none, a clear one.
    fn buffer(&mut self, width: i32, height: i32, pixels: &[u8]) -> io::Result<u32> {
        let size = width * height * 4;
        let file = File::from(memfd_create("qxdrag", MemfdFlags::CLOEXEC)?);
        file.set_len(size as u64)?;
        (&file).write_all(pixels)?;
        let pool = self.wayland.id();
        let args = [Arg::Uint(pool), Arg::Int(size)];
        self.wayland.send_with(self.shm, 0, &args, Some(file.as_fd()))?;
        let rest =
            [Arg::Int(0), Arg::Int(width), Arg::Int(height), Arg::Int(width * 4), Arg::Uint(0)];
        let buffer = self.make(pool, 0, &rest)?;
        self.send(pool, 1, &[])?;
        Ok(buffer)
    }

    fn attach(
        &mut self,
        surface: u32,
        buffer: u32,
        by: (i32, i32),
        (w, h): (i32, i32),
    ) -> io::Result<()> {
        self.send(surface, 1, &[Arg::Uint(buffer), Arg::Int(by.0), Arg::Int(by.1)])?;
        self.send(surface, 2, &[Arg::Int(0), Arg::Int(0), Arg::Int(w), Arg::Int(h)])?;
        self.send(surface, 6, &[])
    }

    fn move_box(&mut self, at: (f64, f64), origin: (f64, f64)) -> io::Result<()> {
        let left = (at.0 - origin.0) as i32 - BOX / 2;
        let top = (at.1 - origin.1) as i32 - BOX / 2;
        self.send(self.layer, 3, &[Arg::Int(top), Arg::Int(0), Arg::Int(0), Arg::Int(left)])
    }

    /// Makes the surface and waits to hear its size; it isn't shown yet.
    fn lay(&mut self, hyprland: Option<((f64, f64), (f64, f64))>) -> io::Result<()> {
        self.pointer = self.make(self.seat, 0, &[])?;
        self.surface = self.make(self.compositor, 0, &[])?;
        let id = self.wayland.id();
        self.device = id;
        self.send(self.devices, 1, &[Arg::Uint(id), Arg::Uint(self.seat)])?;
        let rest = [Arg::Uint(self.surface), Arg::Uint(0), Arg::Uint(3), Arg::Str("qxdrag")];
        self.layer = self.make(self.layers, 0, &rest)?;
        let (side, anchor, keyboard) = match hyprland {
            // top left, placed by its margins; asking for the keyboard is what ends the hold
            Some(_) => (BOX, 1 | 4, 2),
            None => (0, 1 | 2 | 4 | 8, 0),
        };
        self.send(self.layer, 0, &[Arg::Uint(side as u32), Arg::Uint(side as u32)])?;
        self.send(self.layer, 1, &[Arg::Uint(anchor)])?;
        self.send(self.layer, 2, &[Arg::Int(-1)])?;
        if let Some((at, origin)) = hyprland {
            self.move_box(at, origin)?;
        }
        self.send(self.layer, 4, &[Arg::Uint(keyboard)])?;
        self.send(self.surface, 6, &[])?;
        self.wait(Duration::from_secs(2), |s| s.size.is_some() || s.closed)?;
        match self.size {
            Some((w, h)) if w > 0 && h > 0 && !self.closed => Ok(()),
            _ => Err(timed_out("the compositor gave the drag no surface")),
        }
    }

    /// Maps the surface, clear, and makes the virtual pointer.
    fn map(&mut self) -> io::Result<()> {
        let (w, h) = self.size.unwrap_or_default();
        let clear = self.buffer(w, h, &[])?;
        self.attach(self.surface, clear, (0, 0), (w, h))?;
        self.sync()?;
        self.hand = self.wayland.id();
        self.send(self.pointers, 0, &[Arg::Uint(0), Arg::Uint(self.hand)])
    }

    fn now(&self) -> u32 {
        self.started.elapsed().as_millis() as u32
    }

    fn button(&mut self, down: bool) -> io::Result<()> {
        let args = [Arg::Uint(self.now()), Arg::Uint(LEFT), Arg::Uint(u32::from(down))];
        self.send(self.hand, 2, &args)?;
        self.send(self.hand, 4, &[])
    }

    /// Moves a pixel and back, so the compositor looks again at what is under the pointer.
    fn nudge(&mut self) -> io::Result<()> {
        for by in [1, -1] {
            let args = [Arg::Uint(self.now()), Arg::Fixed(by), Arg::Fixed(0)];
            self.send(self.hand, 0, &args)?;
            self.send(self.hand, 4, &[])?;
        }
        Ok(())
    }

    /// Has the pointer come to the surface and presses on it, for the serial a drag starts with.
    fn take_over(&mut self, compositor: &Compositor<'_>) -> io::Result<()> {
        match compositor {
            Compositor::Hyprland(hyprland) => {
                // the hand moves on while this starts: the box follows until the pointer is on it
                let origin = hyprland.monitor(hyprland.cursor()?)?;
                let end = Instant::now() + Duration::from_millis(600);
                let mut last = None;
                while !self.entered && Instant::now() < end {
                    self.pump(Duration::from_millis(4))?;
                    // every moment between entering and the press is one a release is lost in
                    if self.entered {
                        break;
                    }
                    let at = hyprland.cursor()?;
                    if last.replace(at) != Some(at) {
                        self.move_box(at, (origin.x, origin.y))?;
                        self.send(self.surface, 6, &[])?;
                    }
                }
                if !self.entered {
                    self.nudge()?;
                    self.wait(Duration::from_millis(300), |s| s.entered)?;
                }
            }
            Compositor::Xic => unreachable!("xic's drags take no button over"),
            Compositor::Niri => {
                self.button(false)?;
                let end = Instant::now() + Duration::from_millis(600);
                while !self.entered && Instant::now() < end {
                    self.nudge()?;
                    self.wait(Duration::from_millis(30), |s| s.entered)?;
                }
            }
        }
        if !self.entered {
            return Err(timed_out("the pointer didn't come to the drag's surface"));
        }
        self.button(true)?;
        if !self.wait(Duration::from_millis(500), |s| s.serial.is_some())? {
            self.button(false)?;
            return Err(timed_out("the press didn't reach the drag's surface"));
        }
        Ok(())
    }

    /// A source of the files, for copying, and the surface that is to show them.
    fn offer(&mut self) -> io::Result<u32> {
        self.source = self.make(self.devices, 0, &[])?;
        self.send(self.source, 0, &[Arg::Str(TYPE)])?;
        self.send(self.source, 2, &[Arg::Uint(1)])?;
        self.make(self.compositor, 0, &[])
    }

    fn show(&mut self, surface: u32) -> io::Result<()> {
        self.icon.surface = surface;
        if self.viewporter != 0 {
            let id = self.wayland.id();
            self.send(self.viewporter, 1, &[Arg::Uint(id), Arg::Uint(surface)])?;
            self.icon.viewport = id;
        }
        self.paint()
    }

    /// Puts the picture that goes with what is under the pointer on the surface.
    fn paint(&mut self) -> io::Result<()> {
        let refused = !self.under.takes() && self.icon.pictures.refused.is_some();
        let picture = icon::chosen(&self.icon.pictures, self.under.takes(), self.icon.files);
        let (w, h) = (i32::from(picture.size.0), i32::from(picture.size.1));
        log(if refused { "shows refused" } else { "shows" });
        let mut buffer = self.icon.buffers[usize::from(refused)];
        if buffer == 0 {
            buffer = self.buffer(w, h, &picture.pixels)?;
            self.icon.buffers[usize::from(refused)] = buffer;
        }
        let mut shown = (i32::from(picture.shown.0), i32::from(picture.shown.1));
        let mut hot = (i32::from(picture.hot.0), i32::from(picture.hot.1));
        if self.icon.viewport == 0 {
            hot = (hot.0 * w / shown.0, hot.1 * h / shown.1);
            shown = (w, h);
        } else {
            self.send(self.icon.viewport, 2, &[Arg::Int(shown.0), Arg::Int(shown.1)])?;
        }
        // a surface is moved by how its hot spot differs from the one before
        let by = (self.icon.hot.0 - hot.0, self.icon.hot.1 - hot.1);
        self.icon.hot = hot;
        self.attach(self.icon.surface, buffer, by, shown)
    }

    /// Has xic start the drag with the button held now; whether it did.
    fn ask(&mut self) -> io::Result<bool> {
        let icon = self.offer()?;
        self.send(self.presses, 1, &[Arg::Uint(self.source), Arg::Uint(icon)])?;
        if !self.wait(Duration::from_secs(2), |s| s.answer.is_some())? {
            return Err(timed_out("the compositor doesn't answer"));
        }
        let started = self.answer == Some(true);
        if started {
            self.show(icon)?;
            self.sync()?;
        }
        Ok(started)
    }

    /// Ends a drag nothing came of, and the press made for it.
    fn give_up(&mut self) -> io::Result<()> {
        self.send(self.source, 1, &[])?;
        if self.hand != 0 {
            self.button(false)?;
        }
        self.sync()
    }

    fn start(&mut self, serial: u32) -> io::Result<()> {
        let icon = self.offer()?;
        let args =
            [Arg::Uint(self.source), Arg::Uint(self.surface), Arg::Uint(icon), Arg::Uint(serial)];
        self.send(self.device, 0, &args)?;
        self.show(icon)?;
        // the surface has done its work: a drop must reach what is under it
        let nothing = self.make(self.compositor, 1, &[])?;
        self.send(self.surface, 5, &[Arg::Uint(nothing)])?;
        self.send(self.surface, 6, &[])?;
        // a pointer that rests since before the drag is looked under only once it moves
        self.nudge()?;
        self.sync()
    }
}

pub fn log(text: &str) {
    if std::env::var_os("QXDRAG_LOG").is_some() {
        eprintln!("qxdrag: {text}");
    }
}

/// How long a target may take to read the files.
const PATIENCE: Duration = Duration::from_secs(5);

/// Writes to a target's pipe, which it may never read: what doesn't go within `limit` is left.
fn write_within(fd: &OwnedFd, mut bytes: &[u8], limit: Duration) -> io::Result<()> {
    fcntl_setfl(fd, fcntl_getfl(fd)? | OFlags::NONBLOCK)?;
    let end = Instant::now() + limit;
    while !bytes.is_empty() {
        match rustix::io::write(fd, bytes) {
            Ok(written) => bytes = &bytes[written..],
            Err(Errno::AGAIN | Errno::INTR) => {
                let left = end.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(timed_out("the files weren't read"));
                }
                let left = Timespec::try_from(left).map_err(io::Error::other)?;
                poll(&mut [PollFd::new(fd, PollFlags::OUT)], Some(&left))?;
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

const NOT_INSIDE: &str = "xic gave no drag: this program doesn't run inside the window the button \
                          is held on (under tmux or ssh it doesn't)";

/// Takes over the held button and drags `files` until it is let go. `taken` is called once the
/// drag is under way. Whether something took the files, or `None` where `still` said that the
/// app's drag is over before the button was taken from it.
pub fn drag(
    compositor: &Compositor<'_>,
    files: &[PathBuf],
    pictures: Pictures,
    still: impl FnOnce() -> bool,
    taken: impl FnOnce(),
) -> io::Result<Option<bool>> {
    let mut session = Session::open(matches!(compositor, Compositor::Xic))?;
    session.icon.pictures = pictures;
    session.icon.files = files.len();
    session.addresses = files.iter().map(|file| qxdrag::uri(file) + "\r\n").collect();
    if let Compositor::Xic = compositor {
        // a release that came first is xic's to refuse, so there is nothing to wait for before
        if !session.ask()? {
            return match still() {
                false => Ok(None),
                true => Err(timed_out(NOT_INSIDE)),
            };
        }
        log("drag started");
        taken();
        return see_through(session);
    }
    let hyprland = match compositor {
        Compositor::Hyprland(hyprland) => {
            let at = hyprland.cursor()?;
            let origin = hyprland.monitor(at)?;
            Some((at, (origin.x, origin.y)))
        }
        Compositor::Niri | Compositor::Xic => None,
    };
    session.lay(hyprland)?;
    // until the terminal's hold ends, an end of the drag that the app tells of is the user's
    // letting go: Hyprland ends the hold when the surface is mapped, niri by the virtual release
    // that taking over begins with
    if hyprland.is_none() {
        session.map()?;
    }
    if !still() {
        return Ok(None);
    }
    if hyprland.is_some() {
        session.map()?;
    }
    session.take_over(compositor)?;
    let serial = session.serial.unwrap_or_default();
    session.start(serial)?;
    // once the drag runs the pointer is the compositor's, so a release that still came to the
    // surface was before it: there is no button left that would end this drag
    if session.let_go {
        session.give_up()?;
        return Ok(None);
    }
    log("drag started");
    taken();
    see_through(session)
}

/// Waits for the drop and for its target to have the files.
fn see_through(mut session: Session) -> io::Result<Option<bool>> {
    let done = |s: &Session| s.finished.is_some() || s.dropped;
    if !session.wait(Duration::from_secs(60), done)? {
        // never let go: what is under the pointer now must not get the files
        session.give_up()?;
        return Ok(Some(false));
    }
    // the target reads the files now; not every one says when it is done
    let end = Instant::now() + Duration::from_secs(5);
    while session.finished.is_none()
        && Instant::now() < end
        && !session.read_after_drop.is_some_and(|at| at.elapsed() > Duration::from_millis(500))
    {
        session.pump(Duration::from_millis(50))?;
    }
    Ok(Some(session.finished.unwrap_or(session.dropped)))
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    #[test]
    fn a_target_heard_of_again_takes_the_files_with_the_action_it_had() {
        let under = Under::default();
        // out of every window, then over one, with no word of the action
        let gone = Under { target: false, ..under };
        assert!(!gone.takes());
        assert!(Under { target: true, ..gone }.takes());
        // one that refuses every action takes nothing, target or not
        let refusing = Under { action: false, ..under };
        assert!(!Under { target: true, ..refusing }.takes());
    }

    #[test]
    fn a_target_that_never_reads_is_left_and_a_slow_one_gets_it_all() {
        let bytes = vec![b'x'; 1 << 20];
        let (_unread, writer) = rustix::pipe::pipe().unwrap();
        let started = Instant::now();
        assert!(write_within(&writer, &bytes, Duration::from_millis(30)).is_err());
        assert!(started.elapsed() < Duration::from_secs(2));

        let (reader, writer) = rustix::pipe::pipe().unwrap();
        let read = std::thread::spawn(move || {
            let mut got = Vec::new();
            File::from(reader).read_to_end(&mut got).unwrap();
            got.len()
        });
        write_within(&writer, &bytes, Duration::from_secs(10)).unwrap();
        drop(writer);
        assert_eq!(read.join().unwrap(), bytes.len());
    }
}
