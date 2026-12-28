//! The host's timers and posted work against C#'s `CoreScheduler`, on a virtual clock.
//!
//! No script cancels another timer from inside a callback: there the two differ on purpose
//! (parity/DIVERGENCES.md).

use std::panic::resume_unwind;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use parity::{Line, Oracle, Reply, Rng, Script, assert_same};
use qxtui::anim::Clock;
use qxtui::core::{App, AppHost, TimerId, Ui};

struct Nothing;

impl App for Nothing {
    type Msg = ();

    fn update(&mut self, _: &mut Ui<Self>, (): ()) {}
}

type Host = AppHost<Nothing>;

#[derive(Default)]
struct Seen {
    log: String,
    timers: Vec<TimerId>,
}

type Shared = Arc<Mutex<Seen>>;

/// What a piece of work does after writing its tag down.
#[derive(Clone)]
struct Work {
    tag: String,
    act: String,
    arg: u64,
}

impl Work {
    fn read(l: &mut Line) -> Self {
        let (tag, act) = (l.text().to_owned(), l.text().to_owned());
        Self { tag, act, arg: l.int() as u64 }
    }

    fn then(&self, mark: char) -> Self {
        Self { tag: format!("{}{mark}", self.tag), act: "none".into(), arg: 0 }
    }

    fn run(&self, host: &mut Host, seen: &Shared, own: Option<usize>) {
        {
            let mut seen = seen.lock().unwrap();
            seen.log.push_str(&self.tag);
            seen.log.push(' ');
        }
        let span = Duration::from_millis(self.arg);
        match self.act.as_str() {
            "post" => post(host, seen, self.then('p')),
            "after" => timer(host, seen, false, span, self.then('a')),
            "every" => timer(host, seen, true, span, self.then('e')),
            "stop" => {
                if let Some(own) = own {
                    let id = seen.lock().unwrap().timers[own];
                    host.cancel(id);
                }
            }
            // unwinds without the hook's report
            "throw" => resume_unwind(Box::new("thrown")),
            _ => {}
        }
    }
}

fn post(host: &mut Host, seen: &Shared, work: Work) {
    let seen = seen.clone();
    host.sender().post(move |host| work.run(host, &seen, None));
}

fn timer(host: &mut Host, seen: &Shared, every: bool, span: Duration, work: Work) {
    let own = seen.lock().unwrap().timers.len();
    let theirs = seen.clone();
    let call = move |host: &mut Host| work.run(host, &theirs, Some(own));
    let id =
        if every { host.every(span, call).expect("an interval") } else { host.after(span, call) };
    seen.lock().unwrap().timers.push(id);
}

fn port(script: &Script) -> Reply {
    let mut reply = Reply::new();
    let mut host: Option<Host> = None;
    let mut seen = Shared::default();
    for line in script.lines() {
        let mut l = Line::new(line);
        if l.verb() == "new" {
            seen = Shared::default();
            let mut made = Host::new().unwrap();
            made.set_clock(Clock::Virtual(Duration::ZERO));
            let theirs = seen.clone();
            made.on_fault(move |_| theirs.lock().unwrap().log.push_str("fault "));
            host = Some(made);
            continue;
        }
        let host = host.as_mut().expect("a script starts with new");
        match l.verb() {
            verb @ ("after" | "every") => {
                let every = verb == "every";
                let span = Duration::from_millis(l.int() as u64);
                timer(host, &seen, every, span, Work::read(&mut l));
            }
            "post" => post(host, &seen, Work::read(&mut l)),
            "cancel" => {
                let id = seen.lock().unwrap().timers[l.int() as usize];
                host.cancel(id);
            }
            "advance" => host.clock_mut().advance(Duration::from_millis(l.int() as u64)),
            "run" => {
                let ran = i32::from(host.run_once());
                let next = host.next_due().map_or("-".into(), |due| due.as_millis().to_string());
                let log = std::mem::take(&mut seen.lock().unwrap().log);
                reply.push(format!("{ran} {log}next {next}").into_bytes());
            }
            verb => panic!("no verb {verb}"),
        }
    }
    reply
}

#[test]
fn timers_and_posted_work_run_as_in_csharp() {
    let mut rng = Rng::new(7);
    let mut script = Script::new("scheduler");
    for _ in 0..3000 {
        script.push("new");
        // the timers surely there, for cancelling
        let mut made = 0;
        let mut tag = 0;
        for _ in 0..rng.range(3, 30) {
            let work = |rng: &mut Rng, tag: &mut i32| {
                *tag += 1;
                let act =
                    *rng.pick(&["none", "none", "none", "post", "after", "every", "stop", "throw"]);
                // a timer made by a timer: never an interval of nothing
                let arg =
                    if act == "every" { rng.range(1, 40) } else { *rng.pick(&[0, 1, 10, 25]) };
                format!("t{tag} {act} {arg}")
            };
            // few and round, so that timers fall due together
            let span = |rng: &mut Rng| match rng.below(3) {
                0 => *rng.pick(&[1, 10, 20, 50]),
                1 => rng.range(1, 100),
                _ => *rng.pick(&[10, 30]),
            };
            match rng.below(12) {
                0..=2 => {
                    let ms = if rng.one_in(8) { 0 } else { span(&mut rng) };
                    let work = work(&mut rng, &mut tag);
                    script.push(format!("after {ms} {work}"));
                    made += 1;
                }
                3..=4 => {
                    let ms = span(&mut rng);
                    let work = work(&mut rng, &mut tag);
                    script.push(format!("every {ms} {work}"));
                    made += 1;
                }
                5 => {
                    let work = work(&mut rng, &mut tag);
                    script.push(format!("post {work}"));
                }
                6 if made > 0 => script.push(format!("cancel {}", rng.below(made))),
                7..=8 => {
                    let ms = match rng.below(4) {
                        0 => 0,
                        1 => rng.range(100, 400),
                        _ => span(&mut rng),
                    };
                    script.push(format!("advance {ms}"));
                }
                _ => script.push("run"),
            }
        }
        script.push("run");
    }
    assert_same(&mut Oracle::start(), &script, port);
}
