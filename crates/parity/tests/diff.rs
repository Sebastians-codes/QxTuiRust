use std::fmt::Write;

use parity::{Line, Oracle, Reply, Rng, Script, assert_same};
use qxtui::text::diff::{MAX_COST, diff};

fn port(script: &Script) -> Reply {
    script
        .lines()
        .iter()
        .map(|l| {
            let mut l = Line::new(l);
            l.verb();
            let max_cost = l.int() as usize;
            let mut lines = || (0..l.int()).map(|_| l.int()).collect::<Vec<i32>>();
            let (a, b) = (lines(), lines());
            let mut out = String::new();
            for h in diff(&a, &b, max_cost) {
                _ = write!(out, "{},{},{},{} ", h.old_start, h.old_count, h.new_start, h.new_count);
            }
            out.into_bytes()
        })
        .collect()
}

fn list(lines: &[i32]) -> String {
    lines.iter().fold(lines.len().to_string(), |out, n| out + " " + &n.to_string())
}

/// Few distinct lines, so there are many ways to match them up; edits in blocks and alone.
#[test]
fn texts_diff_as_in_csharp() {
    let mut rng = Rng::new(9);
    let mut script = Script::new("diff");
    for _ in 0..6_000 {
        let kinds = *rng.pick(&[2, 3, 5, 100]);
        let most = *rng.pick(&[0, 3, 12, 40, 40, 200]);
        let a: Vec<i32> = (0..rng.below(most + 1)).map(|_| rng.below(kinds)).collect();
        let mut b = a.clone();
        if rng.one_in(8) {
            b = (0..rng.below(most + 1)).map(|_| rng.below(kinds)).collect();
        }
        for _ in 0..rng.below(6) {
            let at = rng.below(b.len() as i32 + 1) as usize;
            let out = (rng.below(4) as usize).min(b.len() - at);
            let new: Vec<i32> = (0..rng.below(4)).map(|_| rng.below(kinds)).collect();
            b.splice(at..at + out, new);
        }
        let cost = *rng.pick(&[0, 1, 2, 3, 8, 40, MAX_COST, MAX_COST, MAX_COST]);
        script.push(format!("diff {cost} {} {}", list(&a), list(&b)));
    }
    assert_same(&mut Oracle::start(), &script, port);
}

/// Rounds past sixty-four edits, and the cost ran out just before and after the last of them.
#[test]
fn long_texts_diff_as_in_csharp() {
    let mut rng = Rng::new(10);
    let mut script = Script::new("diff");
    for _ in 0..40 {
        let kinds = *rng.pick(&[3, 40, 5000]);
        let a: Vec<i32> = (0..rng.below(700)).map(|_| rng.below(kinds)).collect();
        let mut b = a.clone();
        for _ in 0..rng.range(30, 200) {
            let at = rng.below(b.len() as i32 + 1) as usize;
            let out = (rng.below(4) as usize).min(b.len() - at);
            let new: Vec<i32> = (0..rng.below(4)).map(|_| rng.below(kinds)).collect();
            b.splice(at..at + out, new);
        }
        let edits: usize = diff(&a, &b, MAX_COST).iter().map(|h| h.old_count + h.new_count).sum();
        for cost in [edits.saturating_sub(1), edits, MAX_COST] {
            script.push(format!("diff {cost} {} {}", list(&a), list(&b)));
        }
    }
    assert_same(&mut Oracle::start(), &script, port);
}
