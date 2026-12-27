use std::fmt::Write;

use parity::{Line, Oracle, Reply, Rng, Script};
use qxtui::text::fuzzy::{MAX_POSITIONS, score_into};

fn answer(text: &str, query: &str, room: usize) -> Vec<u8> {
    let mut at = vec![0; room];
    let (score, n) = score_into(text, query, &mut at).unwrap_or((-1, 0));
    let mut out = format!("{score}:");
    for p in &at[..n] {
        _ = write!(out, " {p}");
    }
    out.into_bytes()
}

fn port(script: &Script) -> Reply {
    script
        .lines()
        .iter()
        .map(|l| {
            let mut l = Line::new(l);
            let long = l.verb() == "long";
            let room = l.int() as usize;
            let mut text = l.text().to_owned();
            if long {
                let fill = l.text().to_owned();
                text += &fill.repeat(l.int() as usize);
                text += l.text();
            }
            answer(&text, l.text(), room)
        })
        .collect()
}

/// As `assert_same`, but where the C# lost a match for its score being negative ("lost"), the
/// port must find it.
fn check(script: &Script) {
    let want = Oracle::start().ask(script);
    let got = port(script);
    assert_eq!(want.len(), got.len());
    for ((want, got), line) in want.iter().zip(&got).zip(script.lines()) {
        let (want, got) = (String::from_utf8_lossy(want), String::from_utf8_lossy(got));
        if want == "lost" {
            assert!(!got.starts_with("-1:"), "no match for: {line}");
        } else {
            assert_eq!(got, want, "{line}");
        }
    }
}

// ---- scripts

/// Letters of each class, the ones whose case is odd, and emoji: 😁 shares its first half
/// with 😀, 🈀 its second.
const LETTERS: &[&str] = &[
    "a", "a", "b", "c", "d", "e", "p", "s", "A", "B", "C", "P", "0", "1", "9", " ", " ", "/", "\\",
    "_", "-", ".", ":", ";", ",", "|", "\t", "å", "Å", "é", "ß", "İ", "ı", "Σ", "σ", "ǅ", "ǆ", "Ⓐ",
    "ⓐ", "Ⅻ", "٣", "①", "中", "ʰ", "\u{301}", "\u{a0}", "\u{2028}", "\u{3000}", "\u{85}", "K",
    "😀", "😁", "🈀", "𝐀",
];

fn word(rng: &mut Rng, most: i32) -> String {
    let plain = rng.one_in(2); // ASCII only, the other path
    (0..rng.below(most + 1))
        .map(|_| *rng.pick(if plain { &LETTERS[..27] } else { LETTERS }))
        .collect()
}

/// Mostly letters out of the text, in order, some with their case changed.
fn query(rng: &mut Rng, text: &str) -> String {
    if rng.one_in(4) {
        return word(rng, 6);
    }
    let mut out = String::new();
    let keep = rng.range(2, 8);
    for c in text.chars() {
        if rng.one_in(keep) {
            match rng.below(8) {
                0 => out.extend(c.to_uppercase()),
                1 | 2 => out.extend(c.to_lowercase()),
                _ => out.push(c),
            }
        }
        if rng.one_in(20) {
            out.push(' ');
        }
    }
    out
}

/// Where the C# can match half an emoji of the query in another emoji, and the port doesn't
/// (parity/DIVERGENCES.md).
fn halves_shared(text: &str, query: &str) -> bool {
    let halves = |c: char| {
        let mut units = [0; 2];
        (c.len_utf16() == 2).then(|| {
            c.encode_utf16(&mut units);
            units
        })
    };
    query.chars().filter_map(|q| Some((q, halves(q)?))).any(|(q, [high, low])| {
        text.chars().any(|t| t != q && halves(t).is_some_and(|[h, l]| h == high || l == low))
    })
}

#[test]
fn texts_and_queries_score_as_in_csharp() {
    let mut rng = Rng::new(7);
    let mut script = Script::new("fuzzy");
    for _ in 0..20_000 {
        let text = word(&mut rng, 40);
        let query = query(&mut rng, &text);
        if halves_shared(&text, &query) {
            continue;
        }
        let room = *rng.pick(&[0, 1, 3, MAX_POSITIONS, MAX_POSITIONS]);
        script.push(format!("score {room} {} {}", Script::quote(&text), Script::quote(&query)));
    }
    check(&script);
}

#[test]
fn long_texts_score_as_in_csharp() {
    let mut rng = Rng::new(8);
    let mut script = Script::new("fuzzy");
    for _ in 0..300 {
        let (head, fill, tail) = (word(&mut rng, 20), word(&mut rng, 8), word(&mut rng, 20));
        let times = *rng.pick(&[100, 1_000, 3_000, 9_000]);
        let all = format!("{head}{}{tail}", fill.repeat(3));
        let query = query(&mut rng, &all);
        if halves_shared(&all, &query) {
            continue;
        }
        let room = *rng.pick(&[1, 5, MAX_POSITIONS]);
        script.push(format!(
            "long {room} {} {} {times} {} {}",
            Script::quote(&head),
            Script::quote(&fill),
            Script::quote(&tail),
            Script::quote(&query)
        ));
    }
    // more letters than positions reported, on both sides of the full table's size
    for times in [200, 300, 400] {
        let query = Script::quote(&"ab".repeat(times / 2)).to_string();
        script.push(format!("long {MAX_POSITIONS} \"\" \"ab.\" {times} \"\" {query}"));
    }
    check(&script);
}

/// Few letters, so that each stands in many places and the alignments tie and cross.
#[test]
fn many_alignments_of_a_term_score_as_in_csharp() {
    const FEW: &[&str] = &["a", "a", "b", "b", "A", "B", "c", "/", "_", " ", "1", "å", "😀"];
    let mut rng = Rng::new(9);
    let mut script = Script::new("fuzzy");
    for _ in 0..20_000 {
        let most = if rng.one_in(2) { 11 } else { FEW.len() };
        let text: String = (0..rng.below(60)).map(|_| *rng.pick(&FEW[..most])).collect();
        let query: String = (0..rng.range(1, 8)).map(|_| *rng.pick(&FEW[..most])).collect();
        if halves_shared(&text, &query) {
            continue;
        }
        script.push(format!(
            "score {MAX_POSITIONS} {} {}",
            Script::quote(&text),
            Script::quote(&query)
        ));
    }
    check(&script);
}
