//! The stream terminal, the writer thread and the frame pacer against the C# ones.

use std::io::{self, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use parity::{Line, Oracle, Reply, Rng, Script, assert_same};
use qxtui::geom::Size;
use qxtui::render::FramePacer;
use qxtui::terminal::{Identity, Presenter, StreamTerminal, Terminal};

#[derive(Clone, Default)]
struct Output {
    bytes: Arc<Mutex<Vec<u8>>>,
    fails: Arc<Mutex<bool>>,
}

impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if *self.fails.lock().unwrap() {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        self.bytes.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn flag(on: bool) -> &'static str {
    if on { "True" } else { "False" }
}

fn stream(script: &Script) -> Reply {
    let mut reply = Reply::new();
    let mut state: Option<(StreamTerminal, UnixStream, Output, Arc<AtomicU32>)> = None;
    for line in script.lines() {
        let mut l = Line::new(line);
        if l.verb() == "new" {
            let (ours, far) = UnixStream::pair().unwrap();
            let output = Output::default();
            let size = Size { w: l.int(), h: l.int() };
            let terminal = StreamTerminal::new(ours.into(), output.clone(), size).unwrap();
            let closed = Arc::new(AtomicU32::new(0));
            let count = closed.clone();
            terminal.handle().on_closed(move || {
                count.fetch_add(1, Ordering::SeqCst);
            });
            state = Some((terminal, far, output, closed));
            continue;
        }
        let (terminal, _, output, closed) = state.as_mut().unwrap();
        let handle = terminal.handle();
        match l.verb() {
            "enter" => terminal.enter().unwrap(),
            "exit" => terminal.exit(l.bool()).unwrap(),
            "write" => terminal.writer().write_all(l.text().as_bytes()).unwrap(),
            "resize" => handle.resize(Size { w: l.int(), h: l.int() }),
            "identity" => handle.set_identity(Identity {
                term: Some(l.text().into()),
                term_program: Some(l.text().into()),
                color_term: Some(l.text().into()),
                cell: Size { w: l.int(), h: l.int() },
            }),
            "fail" => *output.fails.lock().unwrap() = true,
            "consume" => reply.push(flag(terminal.take_resize()).into()),
            "state" => {
                let size = terminal.size();
                reply.push(
                    format!(
                        "{} {} {} {} {} {}",
                        size.w,
                        size.h,
                        flag(terminal.resize_pending()),
                        flag(handle.input_closed()),
                        flag(handle.output_closed()),
                        closed.load(Ordering::SeqCst),
                    )
                    .into_bytes(),
                );
                let is = terminal.identity().unwrap();
                let text = |t: Option<String>| t.unwrap_or_default();
                reply.push(
                    format!(
                        "{}|{}|{}|{}|{}",
                        text(is.term),
                        text(is.term_program),
                        text(is.color_term),
                        is.cell.w,
                        is.cell.h
                    )
                    .into_bytes(),
                );
                reply.push(output.bytes.lock().unwrap().clone());
            }
            verb => panic!("no verb {verb}"),
        }
    }
    reply
}

#[test]
fn a_stream_terminal_writes_and_reports_as_in_csharp() {
    let mut rng = Rng::new(3);
    let mut script = Script::new("stream");
    let side = |rng: &mut Rng| match rng.below(4) {
        0 => rng.range(-3, 2),
        _ => rng.range(1, 300),
    };
    let words = ["", "xterm-256color", "ghostty", "truecolor", "a b", "é"];
    for _ in 0..600 {
        script.push(format!("new {} {}", side(&mut rng), side(&mut rng)));
        for _ in 0..rng.below(25) {
            script.push(match rng.below(12) {
                0 => "enter".into(),
                1 => format!("exit {}", rng.below(2)),
                // Not the empty word: `write_all` of nothing never reaches the output, so it
                // cannot find it gone, where the C# one does.
                2 => format!("write {}", Script::quote(words[rng.range(1, 6) as usize])),
                3 => format!("resize {} {}", side(&mut rng), side(&mut rng)),
                4 => {
                    let mut word = || Script::quote(words[rng.below(6) as usize]).to_string();
                    let (a, b, c) = (word(), word(), word());
                    format!("identity {a} {b} {c} {} {}", side(&mut rng), side(&mut rng))
                }
                5 if rng.below(3) == 0 => "fail".into(),
                6 => "consume".into(),
                _ => "state".into(),
            });
        }
        script.push("state");
    }
    assert_same(&mut Oracle::start(), &script, stream);
}

/// A terminal that takes nothing while the gate is shut.
#[derive(Clone, Default)]
struct Gate(Arc<(Mutex<Gated>, Condvar)>);

#[derive(Default)]
struct Gated {
    shut: bool,
    entered: bool,
    bytes: Vec<u8>,
}

impl Gate {
    fn set(&self, shut: bool) {
        let mut state = self.0.0.lock().unwrap();
        state.shut = shut;
        state.entered = false;
        self.0.1.notify_all();
    }

    fn wait_until_entered(&self) {
        let limit = Duration::from_secs(10);
        let state = self.0.0.lock().unwrap();
        let waited = self.0.1.wait_timeout_while(state, limit, |s| !s.entered).unwrap().1;
        assert!(!waited.timed_out(), "never written");
    }
}

impl Write for Gate {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut state = self.0.0.lock().unwrap();
        state.entered = true;
        self.0.1.notify_all();
        let limit = Duration::from_secs(10);
        let (mut state, timeout) = self.0.1.wait_timeout_while(state, limit, |s| s.shut).unwrap();
        assert!(!timeout.timed_out(), "the gate stayed shut");
        state.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn runs(bytes: &[u8]) -> Vec<u8> {
    let mut text = String::new();
    for run in bytes.chunk_by(|a, b| a == b) {
        text += &format!("{}x{} ", run[0], run.len());
    }
    text.into_bytes()
}

fn frame(l: &mut Line) -> Vec<u8> {
    let length = l.int() as usize;
    vec![l.int() as u8; length]
}

fn presenter(script: &Script) -> Reply {
    let mut reply = Reply::new();
    let mut state: Option<(Presenter, Gate)> = None;
    for line in script.lines() {
        let mut l = Line::new(line);
        if l.verb() == "new" {
            let gate = Gate::default();
            state = Some((Presenter::new(Box::new(gate.clone()), None).unwrap(), gate));
            continue;
        }
        let (presenter, gate) = state.as_mut().unwrap();
        match l.verb() {
            "shut" => {
                gate.set(true);
                if l.bool() {
                    let mut bytes = frame(&mut l);
                    presenter.submit(&mut bytes, l.int() as u64);
                } else {
                    presenter.submit_control(l.text().as_bytes());
                }
                gate.wait_until_entered();
            }
            "submit" => {
                let mut bytes = frame(&mut l);
                presenter.submit(&mut bytes, l.int() as u64);
            }
            "control" => {
                presenter.submit_control(l.text().as_bytes());
            }
            "graphics" => {
                let key = l.int();
                presenter.submit_graphics(key, l.text().as_bytes().to_vec());
            }
            "forget" => presenter.cancel_graphics(l.int()),
            "pause" => presenter.pause_graphics(l.bool()),
            "cancel" => reply.push(flag(presenter.cancel_pending()).into()),
            "abort" => presenter.abort_in_flight(),
            "ids" => reply.push(
                format!(
                    "{} {} {}",
                    presenter.claimed_id(),
                    presenter.written_id(),
                    presenter.dropped()
                )
                .into_bytes(),
            ),
            "release" => {
                gate.set(false);
                presenter.drain(Duration::from_secs(10));
                reply.push(runs(&std::mem::take(&mut gate.0.0.lock().unwrap().bytes)));
                reply.push(
                    format!(
                        "{} {} {} {}",
                        presenter.claimed_id(),
                        presenter.written_id(),
                        presenter.presented(),
                        presenter.dropped()
                    )
                    .into_bytes(),
                );
            }
            verb => panic!("no verb {verb}"),
        }
    }
    reply
}

#[test]
fn the_writer_thread_orders_drops_and_cuts_as_in_csharp() {
    let mut rng = Rng::new(5);
    let mut script = Script::new("presenter");
    for _ in 0..1500 {
        script.push("new");
        let mut id = 0;
        let mut frame = |rng: &mut Rng| {
            id += 1;
            let length = match rng.below(20) {
                0 => 0,
                1 => 65_536 * rng.range(1, 4),
                2 => 65_536 * rng.range(1, 3) + rng.range(-2, 3),
                _ => rng.range(1, 40),
            };
            format!("{length} {} {id}", rng.range(97, 123))
        };
        for _ in 0..rng.range(1, 5) {
            // the writer is held in its first write while the rest piles up
            script.push(if rng.below(3) == 0 {
                format!("shut 0 c{}", rng.below(10))
            } else {
                // an empty frame is never written, so it cannot hold the writer
                let mut held = frame(&mut rng);
                while held.starts_with("0 ") {
                    held = frame(&mut rng);
                }
                format!("shut 1 {held}")
            });
            for _ in 0..rng.below(8) {
                script.push(match rng.below(9) {
                    0 | 1 => format!("submit {}", frame(&mut rng)),
                    2 => format!("control C{}", rng.below(10)),
                    3 => format!("graphics {} G{}", rng.below(4), rng.below(100)),
                    4 => format!("forget {}", rng.below(4)),
                    5 => format!("pause {}", rng.below(2)),
                    6 => "cancel".into(),
                    7 => "abort".into(),
                    _ => "ids".into(),
                });
            }
            script.push("release");
        }
    }
    assert_same(&mut Oracle::start(), &script, presenter);
}

fn pacer(script: &Script) -> Reply {
    let mut reply = Reply::new();
    let mut pacer = None;
    for line in script.lines() {
        let mut l = Line::new(line);
        if l.verb() == "new" {
            pacer = FramePacer::new(1e12);
            continue;
        }
        let pacer = pacer.as_mut().unwrap();
        let number = |l: &mut Line| f64::from_bits(l.text().parse::<i64>().unwrap() as u64);
        let bits = |x: f64| x.to_bits() as i64;
        match l.verb() {
            "rate" => {
                let taken = pacer.set_target(number(&mut l));
                reply.push(
                    format!("{} {} {}", flag(taken), pacer.target_fps(), bits(pacer.target_rate()))
                        .into_bytes(),
                );
                pacer.set_target(1e12);
            }
            "work" => {
                while l.more() {
                    pacer.pace(number(&mut l), || false);
                }
                reply.push(
                    format!(
                        "{} {} {}",
                        pacer.frames(),
                        bits(pacer.frame_time_p50_ms()),
                        bits(pacer.frame_time_p99_ms())
                    )
                    .into_bytes(),
                );
            }
            verb => panic!("no verb {verb}"),
        }
    }
    reply
}

#[test]
fn the_pacer_rounds_rates_and_ranks_frame_times_as_in_csharp() {
    let mut rng = Rng::new(7);
    let mut script = Script::new("pacer");
    for _ in 0..1000 {
        script.push("new");
        for _ in 0..rng.range(1, 12) {
            if rng.below(2) == 0 {
                let rate = match rng.below(8) {
                    0 => [0.0, -0.0, -1.0, f64::NAN, f64::INFINITY, -f64::INFINITY]
                        [rng.below(6) as usize],
                    1 => f64::from(rng.below(300)) + 0.5,
                    2 => [1e-12, 0.2, 1e10, 3e9, 1e300][rng.below(5) as usize],
                    _ => f64::from(rng.range(1, 100_000)) / 256.0,
                };
                script.push(format!("rate {}", rate.to_bits() as i64));
            } else {
                let n = if rng.below(10) == 0 { rng.range(200, 600) } else { rng.below(12) };
                let mut line = String::from("work");
                for _ in 0..n {
                    let ms = f64::from(rng.below(64)) / 4.0;
                    line += &format!(" {}", ms.to_bits() as i64);
                }
                script.push(line);
            }
        }
    }
    assert_same(&mut Oracle::start(), &script, pacer);
}
