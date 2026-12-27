//! From a key's bytes arriving to its frame's bytes handed to `write`: a frame loop on its own
//! thread, asleep when the key comes. parity/oracle/BenchLatency.cs.

use std::io::{self, PipeWriter, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use qxtui::geom::Size;
use qxtui::render::{CellBuffer, Renderer, TextStyle};
use qxtui::terminal::{KeyParser, Presenter, StreamTerminal, Terminal};

use super::{Build, Scene};

/// Where the frames end up.
#[derive(Default)]
struct Written {
    bytes: Mutex<Vec<u8>>,
    frames: AtomicUsize,
}

struct Sink(Arc<Written>);

impl Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.bytes.lock().expect("unpoisoned").extend_from_slice(bytes);
        self.0.frames.fetch_add(1, Ordering::Release);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

type Paint = fn(&mut CellBuffer, &[String], usize, char);

fn typed(back: &mut CellBuffer, _: &[String], n: usize, ch: char) {
    let (w, h) = (back.width() as usize, back.height() as usize);
    let at = n % (w * h);
    let mut utf8 = [0; 4];
    let text = ch.encode_utf8(&mut utf8);
    back.write_text((at % w) as i32, (at / w) as i32, text, TextStyle::default());
}

fn page(back: &mut CellBuffer, lines: &[String], n: usize, _: char) {
    for y in 0..back.height() {
        back.write_text(0, y, &lines[(n + y as usize) % lines.len()], TextStyle::default());
    }
}

fn run(mut terminal: StreamTerminal, size: Size, paint: Paint) {
    let waker = terminal.waker();
    let presenter = Presenter::new(terminal.writer(), Some(waker))
        .expect("a writer thread")
        .with_direct(terminal.direct_writer());
    let mut parser = KeyParser::new();
    let mut back = CellBuffer::new(size.w, size.h);
    let mut renderer = Renderer::new(size.w, size.h);
    let mut out = Vec::with_capacity(1 << 16);
    let lines: Vec<String> = (0..64)
        .map(|y| (0..size.w).map(|x| char::from(b'a' + ((x * 7 + y * 3) % 26) as u8)).collect())
        .collect();
    let mut input = [0; 4096];
    let started = Instant::now();
    let mut keys = 0;
    while !terminal.closed() {
        terminal.wait(None);
        let n = terminal.read(&mut input);
        parser.feed(&input[..n], started.elapsed().as_millis() as u64);
        while let Some(key) = parser.read_key() {
            paint(&mut back, &lines, keys, key.ch);
            keys += 1;
            out.clear();
            renderer.render(&mut back, &mut out, false);
            presenter.submit(&mut out, keys as u64);
        }
    }
}

struct Latency {
    typist: PipeWriter,
    written: Arc<Written>,
    frame: Vec<u8>,
}

impl Latency {
    fn new(size: Size, paint: Paint) -> Self {
        let (input, typist) = io::pipe().expect("a pipe");
        let written = Arc::new(Written::default());
        written.bytes.lock().expect("unpoisoned").reserve(1 << 16);
        let mut terminal = StreamTerminal::new(input.into(), Sink(written.clone()), size)
            .expect("a stream terminal");
        // a sink in memory never waits
        terminal.set_direct(Sink(written.clone()));
        // ends when the typist is dropped
        std::thread::spawn(move || run(terminal, size, paint));
        Self { typist, written, frame: Vec::with_capacity(1 << 16) }
    }
}

impl Scene for Latency {
    fn step(&mut self, frame: i32) -> &[u8] {
        let want = self.written.frames.load(Ordering::Relaxed) + 1;
        self.typist.write_all(&[b'a' + (frame % 26) as u8]).expect("typing");
        // spinning, so that hearing of the frame adds no time of its own
        while self.written.frames.load(Ordering::Acquire) < want {
            std::hint::spin_loop();
        }
        self.frame.clear();
        std::mem::swap(&mut self.frame, &mut self.written.bytes.lock().expect("unpoisoned"));
        &self.frame
    }

    /// Nothing to show: the pause lets every thread fall asleep before the next key.
    fn shown(&mut self) -> &[u8] {
        std::thread::sleep(Duration::from_millis(1));
        &[]
    }
}

pub(super) fn scenes() -> Vec<(String, Build)> {
    let small = Size { w: 80, h: 24 };
    let big = Size { w: 200, h: 50 };
    let mut scenes = Vec::new();
    // the two C# loops are compared with the one the port has
    for how in ["stream", "tty"] {
        let kinds: [(&str, Size, Paint); 2] = [("type", small, typed), ("page", big, page)];
        for (kind, size, paint) in kinds {
            let build: Build = Box::new(move || Box::new(Latency::new(size, paint)));
            scenes.push((format!("latency-{how}-{kind}"), build));
        }
    }
    scenes
}
