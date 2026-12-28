use std::cell::RefCell;
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

use super::*;
use crate::anim::Transition;
use crate::geom::Size;
use crate::terminal::{
    HeadlessHandle, HeadlessTerminal, KeyEvent, StreamTerminal, Terminal, Waker,
};
use crate::widgets::{Label, LiveLabel};

mod beat;

const MS: Duration = Duration::from_millis(1);

#[derive(Default)]
struct Plain {
    keys: String,
    got: Vec<i32>,
    fails: bool,
    shared: Option<Vec<char>>,
}

impl App for Plain {
    type Msg = i32;

    fn update(&mut self, _: &mut Ui<Self>, msg: i32) {
        self.got.push(msg);
    }

    fn on_key(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) {
        assert!(!self.fails, "bad key handler");
        self.keys.push(key.ch);
        if key.ch == 'q' {
            ui.quit();
        }
        if let Some(shared) = &mut self.shared {
            shared.push(key.ch);
        }
    }
}

type Ends = Rc<RefCell<Vec<(ViewId, Ended)>>>;

fn label(text: &str) -> Ui<Plain> {
    let mut ui = Ui::new(20, 2);
    ui.set_clock(Clock::Virtual(Duration::ZERO));
    ui.root(Label::new(text).inset(0));
    ui
}

/// A host on a virtual clock that writes down what ends.
fn host() -> (AppHost<Plain>, Ends) {
    let mut host = AppHost::new().unwrap();
    host.set_clock(Clock::Virtual(Duration::ZERO));
    let ends = Ends::default();
    let theirs = ends.clone();
    host.on_end(move |_, id, _, why| theirs.borrow_mut().push((id, why)));
    (host, ends)
}

fn headless(host: &mut AppHost<Plain>, text: &str) -> (ViewId, HeadlessHandle) {
    let terminal = HeadlessTerminal::new(Size { w: 20, h: 2 }).unwrap();
    let handle = terminal.handle();
    let id = host.add(label(text), Plain::default(), terminal).unwrap();
    (id, handle)
}

fn app(host: &mut AppHost<Plain>, id: ViewId) -> &mut Plain {
    host.view_mut(id).expect("the view is there").1
}

fn keys(host: &mut AppHost<Plain>, id: ViewId) -> String {
    app(host, id).keys.clone()
}

/// What `handle` was sent and not yet read, once the writer is through.
fn output(host: &mut AppHost<Plain>, id: ViewId, handle: &HeadlessHandle) -> String {
    host.view_mut(id).unwrap().0.drain();
    String::from_utf8_lossy(&handle.take_output()).into_owned()
}

/// Passes until `done`, at most five seconds.
fn until<A: App, S: 'static>(
    host: &mut AppHost<A, S>,
    mut done: impl FnMut(&mut AppHost<A, S>) -> bool,
) {
    let limit = Instant::now() + Duration::from_secs(5);
    loop {
        host.run_once();
        if done(host) {
            return;
        }
        assert!(Instant::now() < limit, "it did not happen");
        thread::yield_now();
    }
}

/// A terminal that does not tell what to sleep on.
struct Blind(HeadlessTerminal);

impl Terminal for Blind {
    fn size(&self) -> Size {
        self.0.size()
    }

    fn enter(&mut self) -> io::Result<()> {
        self.0.enter()
    }

    fn exit(&mut self, keep_screen: bool) -> io::Result<()> {
        self.0.exit(keep_screen)
    }

    fn writer(&self) -> Box<dyn Write + Send> {
        self.0.writer()
    }

    fn read(&mut self, into: &mut [u8]) -> usize {
        self.0.read(into)
    }

    fn wait(&mut self, limit: Option<Duration>) {
        self.0.wait(limit);
    }

    fn waker(&self) -> Waker {
        self.0.waker()
    }

    fn take_resize(&mut self) -> bool {
        self.0.take_resize()
    }

    fn resize_pending(&self) -> bool {
        self.0.resize_pending()
    }
}

#[test]
fn a_terminal_without_fds_is_looked_at_every_few_milliseconds() {
    let (mut host, _ends) = host();
    let terminal = HeadlessTerminal::new(Size { w: 20, h: 2 }).unwrap();
    let handle = terminal.handle();
    let id = host.add(label("v"), Plain::default(), Blind(terminal)).unwrap();
    host.run_once();
    handle.input(b"a");
    host.clock_mut().advance(BLIND);
    assert!(host.run_once());
    assert_eq!(keys(&mut host, id), "a");
}

#[test]
fn a_running_host_wakes_by_itself_for_a_terminal_without_fds() {
    let mut host: AppHost<Plain> = AppHost::new().unwrap();
    let terminal = HeadlessTerminal::new(Size { w: 20, h: 2 }).unwrap();
    let handle = terminal.handle();
    host.add(label("v"), Plain::default(), Blind(terminal)).unwrap();
    let ends = Ends::default();
    let theirs = ends.clone();
    host.on_end(move |host, id, _, why| {
        theirs.borrow_mut().push((id, why));
        host.stop();
    });
    // the end of the wait, should the key go unread: a timer's pass would read it
    let begun = Instant::now();
    host.after(Duration::from_secs(5), AppHost::stop);
    let typing = thread::spawn(move || {
        thread::sleep(100 * MS);
        handle.input(b"q");
    });
    host.run();
    typing.join().unwrap();
    assert!(begun.elapsed() < Duration::from_secs(4), "it slept through the key");
    assert_eq!(ends.borrow()[0].1, Ended::Quit);
}

#[test]
fn a_view_ended_by_the_end_handler_is_heard_of_too() {
    let (mut host, _ends) = host();
    let (one, _first) = headless(&mut host, "one");
    let (two, _second) = headless(&mut host, "two");
    let ends = Ends::default();
    let theirs = ends.clone();
    host.on_end(move |host, id, _, why| {
        theirs.borrow_mut().push((id, why));
        if id == one {
            assert!(host.remove(two));
        }
    });
    host.run_once();
    assert!(host.remove(one));
    assert_eq!(*ends.borrow(), [(one, Ended::Removed), (two, Ended::Removed)]);
    assert!(host.is_empty());
}

#[test]
fn several_apps_share_a_thread_and_draw_their_own_terminals() {
    let (mut host, ends) = host();
    let (one, first) = headless(&mut host, "one");
    let (two, second) = headless(&mut host, "two");
    assert!(host.run_once());
    assert!(output(&mut host, one, &first).contains("one"));
    assert!(output(&mut host, two, &second).contains("two"));
    assert_eq!(host.len(), 2);
    // the views were looked at from outside, which gives each a frame more
    host.run_once();
    assert!(!host.run_once(), "idle apps: nothing is due at the same instant");

    first.input(b"a");
    assert!(host.run_once());
    assert_eq!((keys(&mut host, one), keys(&mut host, two)), ("a".into(), String::new()));
    second.input(b"b");
    assert!(host.run_once());
    assert_eq!(keys(&mut host, two), "b");

    // one app quits: only it ends
    host.view_mut(one).unwrap().0.quit();
    assert!(host.run_once());
    assert_eq!(*ends.borrow(), [(one, Ended::Quit)]);
    assert_eq!(host.views().collect::<Vec<_>>(), [two]);
    assert!(output_left(&first).contains("\x1b[?1049l"), "its terminal was given back");
    assert!(!output_left(&second).contains("\x1b[?1049l"));
    assert!(!host.remove(one), "gone already");

    assert!(host.remove(two));
    assert_eq!(ends.borrow()[1], (two, Ended::Removed));
    assert!(host.is_empty());
    assert!(output_left(&second).contains("\x1b[?1049l"));
}

fn output_left(handle: &HeadlessHandle) -> String {
    String::from_utf8_lossy(&handle.take_output()).into_owned()
}

/// A view on a socket, and the far end.
fn socket(host: &mut AppHost<Plain>, text: &str) -> (ViewId, UnixStream) {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let input = ours.try_clone().unwrap().into();
    let terminal = StreamTerminal::new(input, ours, Size { w: 20, h: 2 }).unwrap();
    let id = host.add(label(text), Plain::default(), terminal).unwrap();
    (id, theirs)
}

/// Everything sent to `far` up to and with `needle`.
fn read_until(far: &mut UnixStream, needle: &str) -> String {
    far.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut all = Vec::new();
    let mut some = [0; 4096];
    loop {
        let text = String::from_utf8_lossy(&all).into_owned();
        if text.contains(needle) {
            return text;
        }
        let n = far.read(&mut some).expect("it was not sent");
        assert!(n > 0, "closed before {needle:?}: {text:?}");
        all.extend_from_slice(&some[..n]);
    }
}

#[test]
fn input_on_a_stream_is_for_its_app_alone() {
    let (mut host, _ends) = host();
    let (one, mut first) = socket(&mut host, "one");
    let (two, mut second) = socket(&mut host, "two");
    host.run_once();
    read_until(&mut first, "one");
    read_until(&mut second, "two");
    first.write_all(b"a").unwrap();
    until(&mut host, |host| keys(host, one) == "a");
    assert_eq!(keys(&mut host, two), "");
    second.write_all(b"b").unwrap();
    until(&mut host, |host| keys(host, two) == "b");
    assert_eq!(keys(&mut host, one), "a");
}

#[test]
fn a_stream_whose_input_ends_takes_only_its_app_with_it() {
    let (mut host, ends) = host();
    let (one, first) = socket(&mut host, "one");
    let (two, mut second) = socket(&mut host, "two");
    host.run_once();
    // only its writing side: a half-closed client is ended, not kept to be read
    first.shutdown(std::net::Shutdown::Write).unwrap();
    until(&mut host, |host| host.len() == 1);
    assert_eq!(*ends.borrow(), [(one, Ended::Closed)]);
    second.write_all(b"x").unwrap();
    until(&mut host, |host| keys(host, two) == "x");
}

struct Gone;

impl Write for Gone {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_stream_that_cannot_be_written_ends_its_app_and_nothing_else() {
    let (mut host, ends) = host();
    let (two, _second) = socket(&mut host, "two");
    let (ours, _far) = UnixStream::pair().unwrap();
    let terminal = StreamTerminal::new(ours.into(), Gone, Size { w: 20, h: 2 }).unwrap();
    let one = host.add(label("one"), Plain::default(), terminal).unwrap();
    until(&mut host, |host| host.len() == 1);
    assert_eq!(*ends.borrow(), [(one, Ended::Closed)]);
    assert_eq!(host.views().collect::<Vec<_>>(), [two]);
}

#[test]
fn a_busy_app_is_paced_while_an_idle_one_sleeps() {
    let (mut host, _ends) = host();
    let (id, _handle) = headless(&mut host, "a");
    let ui = host.view_mut(id).unwrap().0;
    ui.animate(
        0.0,
        1.0,
        Transition { duration: Duration::from_secs(1), ..Transition::default() },
        |v| v as i32,
    );
    assert!(host.run_once(), "the first frame, the animation running");
    assert!(!host.run_once(), "the frame's time is not spent");
    host.clock_mut().advance(10 * MS);
    assert!(!host.run_once());
    host.clock_mut().advance(7 * MS);
    assert!(host.run_once());
}

#[test]
fn a_timer_of_a_view_wakes_it_when_due() {
    let (mut host, _ends) = host();
    let (id, _handle) = headless(&mut host, "a");
    let ui = host.view_mut(id).unwrap().0;
    ui.after(50 * MS, || 7);
    host.run_once();
    for (ui_time, got) in [(49, 0), (1, 1)] {
        // the view's clock and the host's go together
        host.views.iter_mut().for_each(|view| view.ui.clock_mut().advance(ui_time * MS));
        host.clock_mut().advance(ui_time * MS);
        assert_eq!(host.run_once(), got == 1);
        assert_eq!(host.views[0].app.got.len(), got);
    }
}

#[test]
fn a_panic_in_one_app_ends_that_one_and_the_others_go_on() {
    let (mut host, ends) = host();
    let (one, first) = headless(&mut host, "one");
    let (two, second) = headless(&mut host, "two");
    app(&mut host, two).fails = true;
    host.run_once();
    second.input(b"x");
    assert!(host.run_once());
    assert_eq!(*ends.borrow(), [(two, Ended::Fault("bad key handler".into()))]);
    assert!(output_left(&second).contains("\x1b[?1049l"), "its terminal was given back");
    first.input(b"a");
    host.run_once();
    assert_eq!(keys(&mut host, one), "a");
}

struct Bomb;

impl Drop for Bomb {
    fn drop(&mut self) {
        panic!("bad exit");
    }
}

#[test]
fn a_view_that_panics_as_it_is_ended_is_reported_and_the_others_go_on() {
    let (mut host, ends) = host();
    let faults = Rc::new(RefCell::new(Vec::new()));
    let theirs = faults.clone();
    host.on_fault(move |what| theirs.borrow_mut().push(what.to_owned()));
    let terminal = HeadlessTerminal::new(Size { w: 20, h: 2 }).unwrap();
    let handle = terminal.handle();
    let mut ui = label("one");
    let bomb = Bomb;
    ui.root(LiveLabel::new(move |_: &Plain, _| {
        let _ = &bomb;
    }));
    let one = host.add(ui, Plain::default(), terminal).unwrap();
    let (two, _second) = headless(&mut host, "two");
    host.run_once();
    assert!(host.remove(one));
    assert_eq!(*faults.borrow(), ["bad exit"]);
    assert_eq!(*ends.borrow(), [(one, Ended::Removed)]);
    assert!(output_left(&handle).contains("\x1b[?1049l"), "its terminal was given back");
    assert_eq!(host.views().collect::<Vec<_>>(), [two]);
}

#[test]
fn what_another_thread_sends_an_app_wakes_the_host_for_it() {
    let (mut host, _ends) = host();
    let (one, _first) = headless(&mut host, "one");
    let (two, _second) = headless(&mut host, "two");
    host.run_once();
    host.run_once();
    let sender = host.view_mut(two).unwrap().0.sender();
    host.run_once();
    assert!(!host.run_once());
    thread::spawn(move || sender.post(3)).join().unwrap();
    assert!(host.run_once());
    assert_eq!(app(&mut host, two).got, [3]);
    assert!(app(&mut host, one).got.is_empty());
}

#[test]
fn a_handler_of_ends_that_panics_is_reported_and_heard_of_again() {
    let (mut host, _ends) = host();
    let faults = Rc::new(RefCell::new(Vec::new()));
    let theirs = faults.clone();
    host.on_fault(move |what| theirs.borrow_mut().push(what.to_owned()));
    host.on_end(|_, _, _, _| panic!("bad end handler"));
    let (one, _first) = headless(&mut host, "one");
    let (two, _second) = headless(&mut host, "two");
    let (three, _third) = headless(&mut host, "three");
    host.run_once();
    assert!(host.remove(one));
    assert!(host.remove(two));
    assert_eq!(*faults.borrow(), ["bad end handler", "bad end handler"]);
    assert_eq!(host.views().collect::<Vec<_>>(), [three]);
}

#[test]
fn posted_work_and_timers_run_in_their_order_on_the_hosts_thread() {
    let (mut host, _ends) = host();
    let log = Rc::new(RefCell::new(Vec::new()));
    let (posted, heard) = mpsc::channel();
    let sender = host.sender();
    let here = thread::current().id();
    thread::spawn(move || {
        sender.post(move |_| posted.send(thread::current().id()).unwrap());
    })
    .join()
    .unwrap();
    assert!(heard.try_recv().is_err(), "it waits for the host's pass");
    assert!(host.run_once());
    assert_eq!(heard.try_recv(), Ok(here));

    let note = |what: &'static str| {
        let log = log.clone();
        move |_: &mut AppHost<Plain>| log.borrow_mut().push(what)
    };
    host.after(50 * MS, note("after"));
    assert_eq!(host.next_due(), Some(50 * MS));
    host.run_once();
    assert!(log.borrow().is_empty());
    host.clock_mut().advance(50 * MS);
    assert!(host.run_once());
    assert_eq!(std::mem::take(&mut *log.borrow_mut()), ["after"]);
    assert_eq!(host.next_due(), None);

    host.after(100 * MS, note("b"));
    host.after(50 * MS, note("a"));
    host.after(100 * MS, note("c"));
    host.clock_mut().advance(100 * MS);
    host.run_once();
    assert_eq!(std::mem::take(&mut *log.borrow_mut()), ["a", "b", "c"]);

    let every = host.every(100 * MS, note("tick")).unwrap();
    for (step, ticks) in [(99, 0), (1, 1), (100, 1), (350, 1), (49, 0), (1, 1)] {
        host.clock_mut().advance(step * MS);
        host.run_once();
        assert_eq!(std::mem::take(&mut *log.borrow_mut()).len(), ticks, "after {step} ms");
    }
    host.cancel(every);
    host.clock_mut().advance(100 * MS);
    assert!(!host.run_once());
    assert!(host.every(Duration::ZERO, |_| {}).is_none());
}

#[test]
fn a_timer_cancelled_by_an_earlier_one_of_the_same_pass_does_not_run() {
    let (mut host, _ends) = host();
    let ran = Rc::new(RefCell::new(0));
    let theirs = ran.clone();
    let second = Rc::new(RefCell::new(None));
    let cancel = second.clone();
    host.after(MS, move |host| host.cancel(cancel.borrow().unwrap()));
    *second.borrow_mut() = Some(host.after(MS, move |_| *theirs.borrow_mut() += 1));
    // and one that cancels itself
    let own = Rc::new(RefCell::new(None));
    let (mine, counted) = (own.clone(), ran.clone());
    *own.borrow_mut() = host.every(MS, move |host| {
        *counted.borrow_mut() += 100;
        host.cancel(mine.borrow().unwrap());
    });
    for _ in 0..3 {
        host.clock_mut().advance(MS);
        host.run_once();
    }
    assert_eq!(*ran.borrow(), 100);
}

#[test]
fn what_panics_outside_the_views_is_reported_and_the_rest_runs() {
    let (mut host, _ends) = host();
    let faults = Rc::new(RefCell::new(Vec::new()));
    let theirs = faults.clone();
    host.on_fault(move |what| theirs.borrow_mut().push(what.to_owned()));
    let done = Rc::new(RefCell::new(0));
    let sender = host.sender();
    sender.post(|_| panic!("bad post"));
    let theirs = done.clone();
    host.after(Duration::ZERO, move |_| *theirs.borrow_mut() += 1);
    host.after(10 * MS, |_| panic!("bad timer"));
    let theirs = done.clone();
    host.after(10 * MS, move |_| *theirs.borrow_mut() += 1);
    host.clock_mut().advance(10 * MS);
    assert!(host.run_once());
    assert_eq!(*faults.borrow(), ["bad post", "bad timer"]);
    assert_eq!(*done.borrow(), 2);
}

#[test]
fn a_jobs_answer_and_its_panic_arrive_on_the_hosts_thread() {
    let (mut host, _ends) = host();
    let answers = Rc::new(RefCell::new(Vec::new()));
    // what `done` is given travels through the job's thread, so it takes the answer out by
    // way of the host
    let (tell, told) = mpsc::channel();
    for fails in [false, true] {
        let tell = tell.clone();
        let here = thread::current().id();
        host.spawn(
            move |_| {
                assert!(thread::current().id() != here);
                assert!(!fails, "boom");
                42
            },
            move |_, answer| {
                assert_eq!(thread::current().id(), here);
                tell.send(answer).unwrap();
            },
        );
    }
    until(&mut host, |_| {
        answers.borrow_mut().extend(told.try_iter());
        answers.borrow().len() == 2
    });
    let mut answers = answers.take();
    answers.sort();
    assert_eq!(answers, [Ok(42), Err("boom".into())]);
}

#[test]
fn held_jobs_run_when_told_and_a_dropped_host_gives_them_up() {
    let (mut host, _ends) = host();
    host.hold_jobs();
    let (tell, told) = mpsc::channel();
    let (cancelled, seen) = mpsc::channel();
    host.spawn(
        |cancel| cancel.clone(),
        move |_, cancel| {
            cancelled.send(cancel.unwrap()).unwrap();
            tell.send(()).unwrap();
        },
    );
    host.run_once();
    assert!(told.try_recv().is_err());
    host.run_held_jobs();
    host.run_once();
    assert_eq!(told.try_recv(), Ok(()));
    let cancel = seen.try_recv().unwrap();
    assert!(!cancel.is_cancelled());
    drop(host);
    assert!(cancel.is_cancelled());
}

#[test]
fn what_the_views_share_is_lent_to_each_for_its_frame() {
    let mut host = AppHost::sharing(Vec::new(), |app: &mut Plain| &mut app.shared).unwrap();
    let add = |host: &mut AppHost<Plain, Vec<char>>| {
        let terminal = HeadlessTerminal::new(Size { w: 20, h: 2 }).unwrap();
        let handle = terminal.handle();
        let id = host.add(label("v"), Plain::default(), terminal).unwrap();
        (id, handle)
    };
    let (one, first) = add(&mut host);
    let (two, second) = add(&mut host);
    host.run_once();
    first.input(b"a");
    host.run_once();
    second.input(b"b");
    host.run_once();
    assert_eq!(host.state_mut(), Some(&mut vec!['a', 'b']));
    assert!(host.view_mut(one).unwrap().1.shared.is_none(), "not lent between frames");
    // and comes back from a frame that panicked
    host.view_mut(two).unwrap().1.fails = true;
    second.input(b"c");
    host.run_once();
    assert_eq!(host.len(), 1);
    assert_eq!(host.state_mut(), Some(&mut vec!['a', 'b']));
}

#[test]
fn run_returns_on_stop_and_ends_the_views_left() {
    let (mut host, ends) = host();
    let (id, handle) = headless(&mut host, "bye");
    host.sender().post(AppHost::stop);
    host.run();
    assert_eq!(*ends.borrow(), [(id, Ended::Stopped)]);
    assert!(host.is_empty());
    assert!(output_left(&handle).contains("\x1b[?1049l"));
    assert!(!host.run_once(), "still usable");
}

/// A host running on a thread of its own, as far as other threads can reach it.
fn running() -> (HostSender<Plain>, thread::JoinHandle<()>) {
    let (made, ready) = mpsc::channel();
    let thread = thread::spawn(move || {
        let mut host: AppHost<Plain> = AppHost::new().unwrap();
        made.send(host.sender()).unwrap();
        host.run();
    });
    (ready.recv().unwrap(), thread)
}

fn ask<R: Send + 'static>(
    sender: &HostSender<Plain>,
    call: impl FnOnce(&mut AppHost<Plain>) -> R + Send + 'static,
) -> R {
    let (tell, told) = mpsc::channel();
    sender.post(move |host| tell.send(call(host)).unwrap());
    told.recv_timeout(Duration::from_secs(5)).expect("the host did not answer")
}

/// Adds a view from outside; the far end of its socket comes back.
fn attach(sender: &HostSender<Plain>, text: &'static str) -> (ViewId, UnixStream) {
    ask(sender, move |host| {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let input = ours.try_clone().unwrap().into();
        let terminal = StreamTerminal::new(input, ours, Size { w: 20, h: 2 }).unwrap();
        let mut ui = Ui::new(20, 2);
        ui.root(Label::new(text).inset(0));
        (host.add(ui, Plain::default(), terminal).unwrap(), theirs)
    })
}

#[test]
fn a_running_host_takes_views_from_outside_and_an_idle_one_sleeps() {
    let (sender, thread) = running();
    let (one, mut first) = attach(&sender, "one");
    let (two, mut second) = attach(&sender, "two");
    read_until(&mut first, "one");
    read_until(&mut second, "two");
    // let what the adding left to do be done
    thread::sleep(50 * MS);
    let before = ask(&sender, |host| host.passes());
    thread::sleep(300 * MS);
    let passes = ask(&sender, |host| host.passes()) - before;
    assert!(passes <= 4, "an idle host made {passes} passes in 300 ms");

    first.write_all(b"a").unwrap();
    let limit = Instant::now() + Duration::from_secs(5);
    while ask(&sender, move |host| keys(host, one)) != "a" {
        assert!(Instant::now() < limit, "it never heard the key");
    }
    assert_eq!(ask(&sender, move |host| keys(host, two)), "");

    assert!(ask(&sender, move |host| host.remove(one)));
    assert_eq!(ask(&sender, |host| host.len()), 1);
    sender.post(AppHost::stop);
    thread.join().unwrap();
}

/// Takes nothing while its gate is shut.
struct Gate {
    shut: std::sync::Arc<std::sync::Mutex<()>>,
    entered: mpsc::Sender<()>,
}

impl Write for Gate {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.shut.try_lock().is_err() {
            let _ = self.entered.send(());
        }
        drop(self.shut.lock());
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_slow_terminal_holds_up_no_other_apps_frames() {
    let (mut host, _ends) = host();
    let shut = std::sync::Arc::new(std::sync::Mutex::new(()));
    let (entered, stuck) = mpsc::channel();
    let (ours, _far) = UnixStream::pair().unwrap();
    let gate = Gate { shut: shut.clone(), entered };
    let terminal = StreamTerminal::new(ours.into(), gate, Size { w: 20, h: 2 }).unwrap();
    let mut ui = label("slow");
    let slow_label = ui.root(Label::new("slow").inset(0));
    let slow = host.add(ui, Plain::default(), terminal).unwrap();
    let (quick, mut far) = socket(&mut host, "quick");
    host.run_once();
    read_until(&mut far, "quick");
    host.view_mut(slow).unwrap().0.drain();

    let held = shut.lock().unwrap();
    for id in [slow, quick] {
        let ui = host.view_mut(id).unwrap().0;
        match ui.get_mut(slow_label).filter(|_| id == slow) {
            Some(label) => label.set_text("changed"),
            None => _ = ui.root(Label::new("changed").inset(0)),
        }
    }
    host.run_once();
    stuck.recv_timeout(Duration::from_secs(5)).expect("its writer never got there");
    // the other one's change arrives while that one is stuck
    read_until(&mut far, "changed");
    drop(held);
}
