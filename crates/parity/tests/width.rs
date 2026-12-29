use std::fmt::Write;

use parity::{Line, Oracle, Reply, Rng, Script, agreeing, assert_same};
use qxtui::render::width;

fn port(script: &Script) -> Reply {
    script
        .lines()
        .iter()
        .map(|l| {
            let mut l = Line::new(l);
            match l.verb() {
                "text" => width::of_text(l.text()).to_string().into_bytes(),
                "range" => {
                    let (from, to) = (l.int(), l.int());
                    let mut digits = String::new();
                    for cp in from..=to {
                        match char::from_u32(cp as u32) {
                            // DIVERGENCES.md: C# gives each tag a column, the port none
                            Some(c @ '\u{E0020}'..='\u{E007F}') => {
                                assert_eq!(width::of(c), 0);
                                digits.push('1');
                            }
                            Some(c) => _ = write!(digits, "{}", width::of(c)),
                            None => digits.push('-'),
                        }
                    }
                    digits.into_bytes()
                }
                verb => panic!("no verb {verb}"),
            }
        })
        .collect()
}

/// What changes how its neighbours measure, among ordinary characters.
const SPECIAL: &[char] = &[
    'a',
    ' ',
    '\t',
    '\u{301}',
    '\u{592}',
    '\u{200B}',
    '\u{200C}',
    '\u{200D}',
    '\u{FE0E}',
    '\u{FE0F}',
    '\u{FEFF}',
    '\u{1F3FD}',
    '\u{E0101}',
    '\u{1D185}',
    '你',
    '✅',
    '☀',
    '❤',
    '👨',
    '😀',
    '🖥',
    '𝓣',
    '🇸',
    '\u{20000}',
];

#[test]
fn every_character_and_many_texts_are_as_wide_as_in_csharp() {
    let mut script = Script::new("width");
    // every code point, in pieces so that a difference is easy to place
    for from in (0..0x11_0000).step_by(0x1000) {
        script.push(format!("range {from} {}", from + 0xFFF));
    }
    let mut rng = Rng::new(1);
    for _ in 0..20_000 {
        let text: String = (0..rng.below(10))
            .map(|_| match rng.below(8) {
                0 => char::from_u32(rng.below(0x3_0000) as u32).unwrap_or('?'),
                _ => *rng.pick(SPECIAL),
            })
            .collect();
        script.push(format!("text {}", Script::quote(&agreeing(&text))));
    }
    assert_same(&mut Oracle::start(), &script, port);
}
