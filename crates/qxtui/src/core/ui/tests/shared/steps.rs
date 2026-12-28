//! What can happen between two words of the exchange with the terminal: nothing at all, or a
//! size that changes and changes back.

use super::*;
use crate::terminal::pictures::Step;

const SIZES: [Size; 5] =
    [SCREEN, Size::new(40, 20), Size::new(40, 7), Size::new(30, 12), Size::new(52, 12)];

impl Play {
    fn step(&self) -> Step {
        self.ui.gallery.link().step()
    }

    /// Lets the terminal answer, and what it says reach the app.
    fn answered(&self) {
        self.far.looked();
        self.woken(Duration::from_millis(1));
    }
}

/// Answers how often the size changed at each step.
fn sizes(seed: u64) -> Result<[usize; Step::COUNT], String> {
    let mut rng = Rng(seed);
    let zemes = [Zemes::Here, Zemes::Elsewhere, Zemes::Moving][rng.below(3) as usize];
    let mut play = Play::new(zemes, rng.one_in(2));
    let (mut size, mut before) = (SCREEN, SIZES[1]);
    let mut struck = [0; Step::COUNT];
    for at in 0..40 {
        let failed = |what| format!("seed {seed}, {zemes:?}, change {at}: {what}");
        if !play.allowed && rng.one_in(3) {
            play.allow(true);
        }
        match rng.below(12) {
            0 | 1 => play.far.fail(Fault::Refuse),
            2 => play.trouble(&mut rng),
            3 | 4 => _ = play.act(Act::Say(0, rng.below(1000))).map_err(failed)?,
            5 => _ = play.act(Act::Rest).map_err(failed)?,
            6 => _ = play.act(Act::Reattach).map_err(failed)?,
            _ => {}
        }
        for _ in 0..rng.below(4) {
            if rng.one_in(2) {
                play.answered();
            }
            play.turn().map_err(failed)?;
        }
        match rng.below(8) {
            0 | 1 => {
                // long enough for the size to change before there is an answer
                play.far.fail(Fault::Stall(2));
                play.draw();
            }
            2 => {
                play.far.fail(Fault::Keep);
                for _ in 0..2 {
                    play.act(Act::Say(1, rng.below(1000))).map_err(failed)?;
                    play.turn().map_err(failed)?;
                }
            }
            3..=5 => play.answered(),
            _ => {}
        }
        struck[play.step() as usize] += 1;
        let next = if rng.one_in(2) { before } else { SIZES[rng.below(5) as usize] };
        if next != size {
            (before, size) = (size, next);
        }
        play.act(Act::Resize(size)).map_err(failed)?;
        play.arrive().map_err(failed)?;
        // under the cells that are still shown its own screen has the new size and no frame of it
        play.loose = true;
    }
    let failed = |what| format!("seed {seed}, {zemes:?}, the end: {what}");
    play.act(Act::Rest).map_err(failed)?;
    play.end().map_err(failed)?;
    Ok(struck)
}

#[test]
fn a_size_may_change_and_change_back_at_every_step() {
    const SEEDS: u64 = 400;
    const THREADS: u64 = 8;
    let run = |first: u64| {
        let mut all = [0; Step::COUNT];
        for seed in (first..SEEDS).step_by(THREADS as usize) {
            let struck = sizes(seed).unwrap_or_else(|what| panic!("{what}"));
            all.iter_mut().zip(struck).for_each(|(all, struck)| *all += struck);
        }
        all
    };
    let mut all = [0; Step::COUNT];
    std::thread::scope(|scope| {
        let threads: Vec<_> = (0..THREADS).map(|first| scope.spawn(move || run(first))).collect();
        for thread in threads {
            all.iter_mut().zip(thread.join().unwrap()).for_each(|(all, some)| *all += some);
        }
    });
    println!("{all:?}");
    assert!(all.iter().all(|&struck| struck > 100), "{all:?}");
}

#[test]
fn no_frame_waits_for_the_connection() {
    let mut play = Play::new(Zemes::Mute, true);
    let frame = |play: &mut Play, text: &str| {
        play.ui.get_mut(play.labels[0]).unwrap().set_text(text);
        play.ui.turn(&mut Plain);
        play.ui.drain();
        String::from_utf8(play.handle.take_output()).unwrap()
    };
    // the terminal has not even read the question
    let out = frame(&mut play, "first");
    assert!(out.contains("+q7a656d6573") && out.contains("first"), "{out:?}");
    // then there is a connection, over which it never says hello
    let answers = play.far.take(out.as_bytes());
    play.handle.input(answers.as_bytes());
    let end = Instant::now() + LONG;
    while play.ui.gallery.link().looks() == 0 {
        assert!(Instant::now() < end, "no connection");
        frame(&mut play, "second");
    }
    for sign in 'α'..='κ' {
        let out = frame(&mut play, &sign.to_string());
        assert!(play.step() == Step::Unsaid && out.contains(sign), "{sign}: {out:?}");
    }
}

#[test]
fn the_connections_thread_sleeps_while_nothing_comes() {
    let ways = [(Zemes::Here, true), (Zemes::Here, false), (Zemes::Elsewhere, true)];
    let plays = ways.map(|(zemes, cells)| {
        let mut play = Play::new(zemes, true);
        play.far = Far::new(Manner { cells, ..manner(zemes) });
        play.far.own = Some(TerminalScreen::new(SCREEN.w, SCREEN.h));
        play.shares = cells;
        play.rest().unwrap();
        play
    });
    let looks = || plays.each_ref().map(|play| play.ui.gallery.link().looks());
    // longer than it waits for any answer; the last words of the terminal may still come first
    let calm = (0..5).any(|_| {
        let before = looks();
        std::thread::sleep(Duration::from_millis(1300));
        before == looks()
    });
    assert!(calm && looks().iter().all(|&looks| looks > 0), "{:?}", looks());
}
