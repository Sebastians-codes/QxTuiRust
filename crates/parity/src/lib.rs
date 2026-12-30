//! Parity with the C# QxTui. A test makes a script, runs it through the port and through the
//! oracle (the original code, parity/oracle), and compares the replies part by part.

mod agreeing;
pub mod bench;
mod differs;
mod dump;
mod ground;
mod oracle;
mod rng;
mod script;

pub use agreeing::agreeing;
pub use differs::{cursor_report_wraps_in_csharp, keys_differ_from_csharp};
pub use dump::dump;
pub use ground::Ground;
pub use oracle::Oracle;
pub use rng::Rng;
pub use script::{Line, Script};

/// What a script answered: parts, each compared on its own.
pub type Reply = Vec<Vec<u8>>;

/// Runs `script` through the port and the oracle, and fails at the first part that differs,
/// showing the script's end up to there. `line_of` says which script line made a part.
///
/// # Panics
/// When the replies differ.
#[track_caller]
pub fn assert_same(oracle: &mut Oracle, script: &Script, port: impl Fn(&Script) -> Reply) {
    let want = oracle.ask(script);
    assert_replies(script, &want, &port(script));
}

/// Fails at the first part of the two replies that differs.
///
/// # Panics
/// When the replies differ.
#[track_caller]
pub fn assert_replies(script: &Script, want: &Reply, got: &Reply) {
    for (i, (w, g)) in want.iter().zip(got).enumerate() {
        if w != g {
            let at = w.iter().zip(g).position(|(a, b)| a != b).unwrap_or(w.len().min(g.len()));
            panic!(
                "part {i} differs at byte {at}\n  C#:   {}\n  Rust: {}\nscript ({} lines):\n{}",
                shown(w, at),
                shown(g, at),
                script.lines().len(),
                script.tail(40),
            );
        }
    }
    assert_eq!(want.len(), got.len(), "one side answered more parts\n{}", script.tail(40));
}

/// The bytes around `at`, escapes readable.
fn shown(bytes: &[u8], at: usize) -> String {
    let from = at.saturating_sub(60);
    let to = (at + 60).min(bytes.len());
    let text = |b: &[u8]| String::from_utf8_lossy(b).replace('\x1b', "\\e");
    format!(
        "…{}⟦{}⟧ ({} bytes)",
        text(&bytes[from..at.min(to)]),
        text(&bytes[at.min(to)..to]),
        bytes.len()
    )
}
