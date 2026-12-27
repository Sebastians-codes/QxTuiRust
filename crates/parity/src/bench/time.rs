//! Animations and signals: thousands of running values, timers none of which is due, and
//! values set: parity/oracle/BenchTime.cs.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use qxtui::anim::{Clock, Easing, Repeat, Scheduler, Step, Transition};
use qxtui::signal::Signal;

use super::{Build, kept, named, put};

const FRAME: Duration = Duration::from_millis(16);

struct Anims {
    scheduler: Scheduler<usize>,
    values: Vec<f32>,
    said: [i64; 2],
}

fn running() -> Anims {
    const EASINGS: [Easing; 7] = [
        Easing::Linear,
        Easing::InQuad,
        Easing::OutQuad,
        Easing::InOutQuad,
        Easing::OutCubic,
        Easing::InOutCubic,
        Easing::OutBack,
    ];
    let mut scheduler = Scheduler::new(Clock::Virtual(Duration::ZERO));
    for i in 0..5000u64 {
        let transition = Transition {
            duration: Duration::from_millis(200 + i * 7 % 1000),
            easing: EASINGS[i as usize % EASINGS.len()],
            repeat: if i % 2 == 0 { Repeat::Loop } else { Repeat::Reverse },
            delay: Duration::from_millis(i % 50),
        };
        scheduler.animate((i % 100) as f32, 1000.0, transition, i as usize);
    }
    Anims { scheduler, values: vec![0.0; 5000], said: [0; 2] }
}

fn quiet() -> Anims {
    let mut scheduler = Scheduler::new(Clock::Virtual(Duration::ZERO));
    for i in 0..5000u64 {
        scheduler.every(Duration::from_secs(3600 + i), i as usize);
    }
    Anims { scheduler, values: Vec::new(), said: [0; 2] }
}

/// A frame as the app runs it: move the clock, tick, then ask when to wake next.
fn tick(a: &mut Anims, _: i32) {
    a.scheduler.clock.advance(FRAME);
    let values = &mut a.values;
    let writes = a.scheduler.tick(|_, i, step| {
        if let Step::Value(v) = step {
            values[i] = v;
        }
    });
    let next = if a.scheduler.has_continuous() {
        -1
    } else {
        a.scheduler.next_deadline().map_or(-2, |d| d.as_millis() as i64)
    };
    a.said = [writes as i64, next];
}

fn show(a: &mut Anims, out: &mut Vec<u8>) {
    for v in a.said {
        put(out, v as i32);
    }
    for v in &a.values {
        put(out, v.to_bits() as i32);
    }
}

struct Signals {
    signals: Vec<Signal<i32>>,
    told: Rc<Cell<i64>>,
}

fn signals() -> Signals {
    let told = Rc::new(Cell::new(0i64));
    let signals = (0..2000)
        .map(|_| {
            let mut signal = Signal::new(0);
            let told = Rc::clone(&told);
            signal.subscribe(move |&v| told.set(told.get() + i64::from(v)));
            signal
        })
        .collect();
    Signals { signals, told }
}

/// Every other signal gets the value it has.
fn set(s: &mut Signals, frame: i32) {
    for (i, signal) in s.signals.iter_mut().enumerate() {
        signal.set(if i % 2 == 0 { frame % 1000 + i as i32 } else { i as i32 });
    }
}

fn told(s: &mut Signals, out: &mut Vec<u8>) {
    put(out, s.told.get() as i32);
    for signal in &s.signals {
        put(out, *signal.get());
        put(out, signal.version() as i32);
    }
}

pub(super) fn scenes() -> Vec<(String, Build)> {
    named(&[
        ("anim-running", || kept(running(), tick, show)),
        ("anim-quiet", || kept(quiet(), tick, show)),
        ("signals", || kept(signals(), set, told)),
    ])
}
