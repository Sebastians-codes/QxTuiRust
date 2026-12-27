//! Animations, timers, gliding sizes, signals and the sampler, on a clock moved by the script.

use std::time::Duration;

use parity::{Line, Oracle, Reply, Rng, Script, assert_same};
use qxtui::anim::{
    AnimId, Clock, Eased, Easing, Repeat, Scheduler, SmoothedSampler, Step, Transition,
};
use qxtui::signal::{Signal, Subscription};

const CURVES: [Easing; 7] = [
    Easing::Linear,
    Easing::InQuad,
    Easing::OutQuad,
    Easing::InOutQuad,
    Easing::OutCubic,
    Easing::InOutCubic,
    Easing::OutBack,
];

/// The tag of the gliding size.
const EASED: i32 = -1;

fn bits(v: f32) -> String {
    if v.is_nan() { "nan".to_owned() } else { (v.to_bits() as i32).to_string() }
}

fn wide_bits(v: f64) -> String {
    if v.is_nan() { "nan".to_owned() } else { (v.to_bits() as i64).to_string() }
}

/// The script's times are in steps of 100 ns.
fn time(l: &mut Line) -> Duration {
    Duration::from_nanos(l.text().parse::<u64>().expect("a time") * 100)
}

#[derive(Clone, Copy)]
enum Reaction {
    Cancel(usize),
    Animate(i32, f32, f32, Transition),
}

#[derive(Default)]
struct Shared {
    handles: Vec<AnimId>,
    reactions: std::collections::HashMap<i32, Reaction>,
    log: String,
    eased: Eased,
}

impl Shared {
    fn write(&mut self, scheduler: &mut Scheduler<i32>, tag: i32, step: Step) {
        match step {
            Step::Value(v) if tag == EASED => {
                self.eased.write(v);
                self.log += "e ";
                return;
            }
            Step::Value(v) => self.log += &format!("{tag}:v{} ", bits(v)),
            // the C# passes the count through a float, rounding it past 2^24
            // (parity/DIVERGENCES.md)
            Step::Cycle(c) => self.log += &format!("{tag}:c{} ", c as f32 as i64),
        }
        match self.reactions.remove(&tag) {
            Some(Reaction::Cancel(which)) => scheduler.cancel(self.handles[which]),
            Some(Reaction::Animate(next, from, to, t)) => {
                self.handles.push(scheduler.animate(from, to, t, next));
            }
            None => {}
        }
    }
}

fn transition(l: &mut Line) -> Transition {
    let duration = time(l);
    let easing = CURVES[l.int() as usize];
    let repeat = [Repeat::None, Repeat::Loop, Repeat::Reverse][l.int() as usize];
    Transition { duration, easing, repeat, delay: time(l) }
}

fn port(script: &Script) -> Reply {
    let mut reply = Reply::new();
    let mut scheduler: Scheduler<i32> = Scheduler::new(Clock::Virtual(Duration::ZERO));
    let mut shared = Shared::default();
    let mut signal = Signal::new(0.0_f32);
    let mut subs: Vec<Subscription> = Vec::new();
    let told = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
    let mut sampler = None;
    let mut samples = 0;
    for line in script.lines() {
        let mut l = Line::new(line);
        let verb = l.verb().to_owned();
        let answer = match verb.as_str() {
            "adv" => {
                scheduler.clock.advance(time(&mut l));
                continue;
            }
            "anim" => {
                let (tag, from, to) = (l.int(), l.float(), l.float());
                let t = transition(&mut l);
                shared.handles.push(scheduler.animate(from, to, t, tag));
                continue;
            }
            "every" => {
                let tag = l.int();
                shared.handles.push(scheduler.every(time(&mut l), tag));
                continue;
            }
            "cancel" => {
                scheduler.cancel(shared.handles[l.int() as usize]);
                continue;
            }
            "on-cancel" => {
                let (tag, which) = (l.int(), l.int() as usize);
                shared.reactions.insert(tag, Reaction::Cancel(which));
                continue;
            }
            "on-anim" => {
                let (tag, next, from, to) = (l.int(), l.int(), l.float(), l.float());
                let t = transition(&mut l);
                shared.reactions.insert(tag, Reaction::Animate(next, from, to, t));
                continue;
            }
            "tick" => {
                shared.log.clear();
                let writes = scheduler.tick(|s, tag, step| shared.write(s, tag, step));
                format!("{}= {writes}", shared.log)
            }
            "state" => format!(
                "{} {} {} {}",
                scheduler.active_count(),
                if scheduler.has_continuous() { "True" } else { "False" },
                scheduler.next_deadline().map_or(-1, |d| (d.as_nanos() / 100) as i64),
                shared
                    .handles
                    .iter()
                    .map(|&h| if scheduler.is_completed(h) { '1' } else { '0' })
                    .collect::<String>(),
            ),
            "ease" => {
                let curve = CURVES[l.int() as usize];
                bits(curve.apply(l.float()))
            }
            "follow" => {
                let target = l.int();
                let now = shared.eased.follow(target, l.bool(), &mut scheduler, EASED);
                format!("{now} {}", shared.eased.target())
            }
            "reset" => {
                shared.eased.reset(&mut scheduler);
                continue;
            }
            "sub" => {
                let (k, into) = (subs.len(), told.clone());
                subs.push(signal.subscribe(move |&v| {
                    *into.borrow_mut() += &format!("{k}:{} ", bits(v));
                }));
                continue;
            }
            "unsub" => {
                signal.unsubscribe(subs[l.int() as usize]);
                continue;
            }
            "set" => {
                told.borrow_mut().clear();
                signal.set(l.float());
                format!("{}= {} {}", told.borrow(), signal.version(), bits(*signal.get()))
            }
            "sampler" => {
                let mut number = || l.text().parse::<f64>().expect("a number");
                sampler = Some(SmoothedSampler::new(number(), number()));
                continue;
            }
            "update" => {
                let now = l.text().parse().expect("milliseconds");
                let source: f64 = l.text().parse().expect("a number");
                let s: &mut SmoothedSampler = sampler.as_mut().expect("a sampler");
                let sampled = s.update(now, || {
                    samples += 1;
                    source
                });
                format!(
                    "{} {samples} {} {} {}",
                    if sampled { "True" } else { "False" },
                    wide_bits(s.current()),
                    wide_bits(s.value()),
                    bits(s.phase()),
                )
            }
            verb => panic!("no verb {verb}"),
        };
        reply.push(answer.into_bytes());
    }
    reply
}

/// A span in steps of 100 ns: none, a hair, the round ones animations use, or anything.
fn span(rng: &mut Rng) -> i64 {
    const MS: i64 = 10_000;
    match rng.below(12) {
        0 => 0,
        1 => i64::from(rng.range(1, 5)),
        2 => 100 * MS,
        3 => 1000 * MS,
        4 => i64::from(rng.range(1, 20)) * 100 * MS,
        5 => 160 * MS,
        6 => i64::from(rng.range(1, 2_000_000_000)),
        7 => 333_333,
        _ => i64::from(rng.range(1, 500)) * MS,
    }
}

fn number(rng: &mut Rng) -> f32 {
    match rng.below(20) {
        0 => 0.0,
        1 => -0.0,
        2 => f32::NAN,
        3 => rng.range(-1_000_000, 1_000_000) as f32 * 1000.0,
        4..=9 => rng.range(-5, 100) as f32,
        _ => rng.range(-1_000_000, 1_000_000) as f32 / 1024.0,
    }
}

fn some_transition(rng: &mut Rng) -> String {
    let delay = if rng.one_in(3) { span(rng) } else { 0 };
    let repeat = if rng.one_in(3) { rng.range(1, 3) } else { 0 };
    let curve = rng.below(7);
    // a repeat of no length writes NaN in the C# (parity/DIVERGENCES.md)
    let duration = match span(rng) {
        0 if repeat != 0 => 1,
        d => d,
    };
    format!("{duration} {curve} {repeat} {delay}")
}

fn animations(rng: &mut Rng) -> Script {
    let mut script = Script::new("anim");
    let (mut handles, mut last) = (0, 100 * 10_000);
    for _ in 0..rng.range(5, 60) {
        match rng.below(16) {
            0 | 1 => {
                let tag = rng.below(6);
                let (from, to) = (number(rng), number(rng));
                script.push(format!("anim {tag} {from} {to} {}", some_transition(rng)));
                handles += 1;
            }
            2 => {
                // without an interval the C# fires once, with the largest count there is
                last = span(rng).max(1);
                script.push(format!("every {} {last}", rng.below(6)));
                handles += 1;
            }
            3 if handles > 0 => script.push(format!("cancel {}", rng.below(handles))),
            4 if handles > 0 => {
                script.push(format!("on-cancel {} {}", rng.below(6), rng.below(handles)));
            }
            5 => {
                let (tag, next) = (rng.below(6), rng.below(6));
                let (from, to) = (number(rng), number(rng));
                script.push(format!("on-anim {tag} {next} {from} {to} {}", some_transition(rng)));
            }
            6 => script.push(format!("follow {} {}", rng.range(-3, 40), i32::from(!rng.one_in(5)))),
            7 if rng.one_in(4) => script.push("reset"),
            8..=11 => {
                // often exactly on, or one step off, a boundary of what runs
                let by = match rng.below(6) {
                    0 => last,
                    1 => (last - 1).max(0),
                    2 => last + 1,
                    3 => last * i64::from(rng.range(2, 40)),
                    _ => span(rng) / i64::from(rng.range(1, 8)),
                };
                script.push(format!("adv {by}"));
            }
            _ => {
                script.push("tick");
                script.push("state");
            }
        }
    }
    script.push("tick");
    script.push("state");
    script
}

#[test]
fn animations_step_as_in_csharp() {
    let mut oracle = Oracle::start();
    let mut rng = Rng::new(4);
    for _ in 0..4000 {
        assert_same(&mut oracle, &animations(&mut rng), port);
    }
}

/// Thousands running at once, which the port eases curve by curve before it writes any.
fn crowd(rng: &mut Rng) -> Script {
    let mut script = Script::new("anim");
    // now and then all of one curve, which is not gathered
    let one = rng.one_in(4).then(|| rng.below(7));
    let count = rng.range(2040, 2600);
    let mut handles = 0;
    let start = |script: &mut Script, rng: &mut Rng, handles: &mut i32| {
        let (tag, from, to) = (rng.below(3000), number(rng), number(rng));
        let repeat = if rng.one_in(2) { rng.range(1, 3) } else { 0 };
        let curve = one.unwrap_or_else(|| rng.below(7));
        let duration = span(rng).max(1);
        let delay = if rng.one_in(4) { span(rng) } else { 0 };
        script.push(format!("anim {tag} {from} {to} {duration} {curve} {repeat} {delay}"));
        *handles += 1;
    };
    for _ in 0..count {
        start(&mut script, rng, &mut handles);
    }
    for _ in 0..rng.range(2, 6) {
        for _ in 0..rng.below(30) {
            match rng.below(5) {
                0 => script.push(format!("cancel {}", rng.below(handles))),
                1 => {
                    script.push(format!("on-cancel {} {}", rng.below(3000), rng.below(handles)));
                }
                2 => {
                    let (tag, next) = (rng.below(3000), rng.below(3000));
                    let (from, to) = (number(rng), number(rng));
                    let t = some_transition(rng);
                    script.push(format!("on-anim {tag} {next} {from} {to} {t}"));
                }
                3 => {
                    script.push(format!("every {} {}", rng.below(3000), span(rng).max(1)));
                    handles += 1;
                }
                _ => start(&mut script, rng, &mut handles),
            }
        }
        // some with nothing started in between: what the last removed must be seen to
        for _ in 0..3 {
            script.push(format!("adv {}", span(rng) / i64::from(rng.range(1, 8))));
            script.push("tick");
            script.push("state");
        }
    }
    script
}

#[test]
fn a_crowd_of_animations_steps_as_in_csharp() {
    let mut oracle = Oracle::start();
    let mut rng = Rng::new(8);
    for _ in 0..40 {
        assert_same(&mut oracle, &crowd(&mut rng), port);
    }
}

#[test]
fn curves_are_the_csharp_curves() {
    let mut rng = Rng::new(5);
    let mut script = Script::new("anim");
    for _ in 0..30_000 {
        let t = match rng.below(8) {
            0 => 0.0,
            1 => 0.5,
            2 => 1.0,
            3 => rng.range(-200, 300) as f32 / 100.0,
            _ => rng.below(1 << 24) as f32 / (1 << 24) as f32,
        };
        script.push(format!("ease {} {t}", rng.below(7)));
    }
    assert_same(&mut Oracle::start(), &script, port);
}

#[test]
fn signals_tell_as_in_csharp() {
    let mut oracle = Oracle::start();
    let mut rng = Rng::new(6);
    for _ in 0..1000 {
        let mut script = Script::new("anim");
        let mut subs = 0;
        for _ in 0..rng.range(3, 40) {
            match rng.below(8) {
                0 | 1 => {
                    script.push("sub");
                    subs += 1;
                }
                2 if subs > 0 => script.push(format!("unsub {}", rng.below(subs))),
                _ => {
                    let v = *rng.pick(&[0.0, -0.0, 1.0, 2.0, f32::NAN, 0.5]);
                    script.push(format!("set {v}"));
                }
            }
        }
        assert_same(&mut oracle, &script, port);
    }
}

#[test]
fn samplers_smooth_as_in_csharp() {
    let mut oracle = Oracle::start();
    let mut rng = Rng::new(7);
    for _ in 0..1000 {
        let mut script = Script::new("anim");
        // at an interval of 0 the C# answers NaN (parity/DIVERGENCES.md)
        let interval = *rng.pick(&["1", "16.7", "100", "1000", "-5", "0.3"]);
        let alpha = *rng.pick(&["0", "0.35", "1", "0.5", "1.5"]);
        script.push(format!("sampler {interval} {alpha}"));
        let mut now = i64::from(rng.range(-1000, 100_000));
        for _ in 0..rng.range(1, 40) {
            now += i64::from(match rng.below(6) {
                0 => 0,
                1 => 100,
                2 => 99,
                3 => -rng.range(0, 200),
                _ => rng.range(0, 400),
            });
            let source = f64::from(rng.range(-100_000, 100_000)) / 7.0;
            script.push(format!("update {now} {source}"));
        }
        assert_same(&mut oracle, &script, port);
    }
}
