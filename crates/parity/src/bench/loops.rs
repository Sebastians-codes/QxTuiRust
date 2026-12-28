//! The frame loop with something coming in: 200 timers of different intervals, and fifty
//! messages a frame as a busy job sends them, each changing one of 1,000 labels:
//! parity/oracle/BenchLoop.cs.

use std::time::Duration;

use qxtui::anim::Clock;
use qxtui::core::theme::Theme;
use qxtui::core::{App, Sender, Styled, Ui};
use qxtui::widgets::{Container, LabelText, LiveLabel};

use super::{Build, Scene};

const WORDS: [&str; 7] = ["alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta"];
const LABELS: usize = 1000;
const STEP: Duration = Duration::from_millis(16);

struct State {
    /// Which of the words each label shows.
    words: Vec<usize>,
}

enum Msg {
    Next(usize),
    Show(usize, usize),
}

impl App for State {
    type Msg = Msg;

    fn update(&mut self, _ui: &mut Ui<Self>, msg: Msg) {
        match msg {
            Msg::Next(at) => self.words[at] = (self.words[at] + 1) % WORDS.len(),
            Msg::Show(at, word) => self.words[at] = word,
        }
    }
}

struct Loop {
    app: State,
    ui: Ui<State>,
    sender: Sender<State>,
    out: Vec<u8>,
    /// Messages posted before each frame.
    posted: usize,
}

impl Scene for Loop {
    fn step(&mut self, frame: i32) -> &[u8] {
        self.out.clear();
        for k in 0..self.posted {
            let n = frame as usize + k;
            self.sender.post(Msg::Show((frame as usize * 7 + k * 37) % LABELS, n % WORDS.len()));
        }
        self.ui.clock_mut().advance(STEP);
        self.ui.frame(&mut self.app, &mut self.out);
        &self.out
    }
}

fn build((width, height): (i32, i32), timers: usize, posted: usize) -> Box<dyn Scene> {
    let mut ui: Ui<State> = Ui::new(width, height);
    ui.set_theme(Theme::NIGHT);
    ui.set_clock(Clock::Virtual(Duration::ZERO));
    let root = ui.root(Container::column());
    for r in 0..50 {
        let row = ui.add(root, Container::row().height(height / 50));
        for c in 0..20 {
            let at = r * 20 + c;
            let label = LiveLabel::new(move |app: &State, out: &mut LabelText<'_>| {
                out.push_str(WORDS[app.words[at]]);
            });
            ui.add(row, label.grow(1.0));
        }
    }
    for i in 0..timers {
        let at = i * 5;
        ui.every(STEP * (1 + i as u32 * 7 % 30), move || Msg::Next(at));
    }
    let mut app = State { words: (0..LABELS).map(|i| i % WORDS.len()).collect() };
    let sender = ui.sender();
    let mut out = Vec::with_capacity(1 << 20);
    // past the repaint that follows a first frame
    ui.frame(&mut app, &mut out);
    ui.clock_mut().advance(Duration::from_millis(200));
    ui.frame(&mut app, &mut out);
    Box::new(Loop { app, ui, sender, out, posted })
}

pub fn scenes() -> Vec<(String, Build)> {
    let mut scenes = Vec::new();
    for (name, timers, posted) in [("timers", 200, 0), ("messages", 0, 50)] {
        for (size, suffix) in
            [((200, 60), ""), ((600, 180), "-600x180"), ((1920, 540), "-1920x540")]
        {
            if size.0 == 1920 && timers > 0 {
                continue;
            }
            let build: Build = Box::new(move || build(size, timers, posted));
            scenes.push((format!("app-loop-{name}{suffix}"), build));
        }
    }
    scenes
}
