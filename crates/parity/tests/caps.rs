use std::fmt::Write;

use parity::{Line, Oracle, Reply, Rng, Script, assert_same, cursor_report_wraps_in_csharp};
use qxtui::terminal::{CprSniffer, caps, sequences};

fn opt(l: &mut Line) -> Option<String> {
    l.bool().then(|| l.text().to_owned())
}

fn bool_(b: bool) -> &'static str {
    if b { "True" } else { "False" }
}

fn port(script: &Script) -> Reply {
    let mut sniffer = CprSniffer::new();
    let mut pass = Vec::new();
    let mut reply = Reply::new();
    for l in script.lines() {
        let mut l = Line::new(l);
        match l.verb() {
            "safe" => {
                let name = opt(&mut l);
                let name = name.as_deref();
                let part = format!(
                    "{} {} {}",
                    bool_(caps::background_erase_safe(name)),
                    bool_(caps::rep_safe(name)),
                    bool_(caps::hardware_scroll_safe(name)),
                );
                reply.push(part.into_bytes());
            }
            "graphics" => {
                let (a, b, c) = (opt(&mut l), opt(&mut l), opt(&mut l));
                let yes = caps::kitty_graphics(a.as_deref(), b.as_deref(), c.as_deref());
                reply.push(bool_(yes).into());
            }
            "band" => {
                let (a, b, c) = (opt(&mut l), opt(&mut l), opt(&mut l));
                let kind = caps::inline_band_overflow(a.as_deref(), b.as_deref(), c.as_deref());
                reply.push((kind as i32).to_string().into_bytes());
            }
            "sequences" => {
                for s in [sequences::ENTER, sequences::EXIT, sequences::EXIT_MODES] {
                    reply.push(s.to_vec());
                }
            }
            "sniffer" => {
                sniffer = CprSniffer::new();
                sniffer.pass_key_shapes = l.bool();
                pass.clear();
            }
            verb @ ("sniff" | "giveup") => {
                if verb == "sniff" {
                    let hex = l.text();
                    for i in (0..hex.len()).step_by(2) {
                        let b = u8::from_str_radix(&hex[i..i + 2], 16).expect("hex");
                        sniffer.feed(b, &mut pass);
                    }
                } else {
                    sniffer.flush_pending(&mut pass);
                }
                let (row, col) = sniffer
                    .result()
                    .map_or_else(Default::default, |(r, c)| (r.to_string(), c.to_string()));
                let mut part = format!("{row},{col} ");
                for b in pass.drain(..) {
                    _ = write!(part, "{b:02X}");
                }
                reply.push(part.into_bytes());
            }
            verb => panic!("no verb {verb}"),
        }
    }
    reply
}

/// A terminal's name, or something close to one.
fn name(rng: &mut Rng) -> String {
    const PIECES: &[&str] = &[
        "xterm",
        "kitty",
        "wezterm",
        "ghostty",
        "foot",
        "alacritty",
        "contour",
        "hyq",
        "hyqx",
        "hyq ",
        "tmux",
        "Konsole",
        "screen",
        "-",
        " ",
        "(",
        "1.28",
        "x",
        "ſ",
        "ı",
        "\u{212a}",
        "å",
        "fo",
        "ot",
        "term",
    ];
    let mut out = String::new();
    for _ in 0..rng.below(4) {
        for c in rng.pick(PIECES).chars() {
            out.push(if rng.one_in(3) { c.to_ascii_uppercase() } else { c });
        }
    }
    out
}

fn maybe(rng: &mut Rng, common: &[&str]) -> String {
    let text = match rng.below(4) {
        0 => return "0".into(),
        1 => name(rng),
        _ => (*rng.pick(common)).to_owned(),
    };
    format!("1 {}", Script::quote(&text))
}

#[test]
fn terminals_are_judged_as_in_csharp() {
    let mut rng = Rng::new(5);
    let mut script = Script::new("caps");
    script.push("sequences");
    let programs = ["ghostty", "kitty", "Ghostty", "tmux", ""];
    let terms =
        ["xterm-ghostty", "xterm-kitty", "foot", "foot-extra", "Foot", "alacritty", "xterm", ""];
    let windows = ["", "94371"];
    for _ in 0..4_000 {
        script.push(format!(
            "safe {}",
            maybe(&mut rng, &["foot 1.14.0", "hyq 0.1.0 (hyqx-compatible)"])
        ));
        script.push(format!(
            "graphics {} {} {}",
            maybe(&mut rng, &["kitty(0.40)", ""]),
            maybe(&mut rng, &programs),
            maybe(&mut rng, &terms)
        ));
        script.push(format!(
            "band {} {} {}",
            maybe(&mut rng, &["foot(1.28.0)", "FOOT", ""]),
            maybe(&mut rng, &terms),
            maybe(&mut rng, &windows)
        ));
    }
    assert_same(&mut Oracle::start(), &script, port);
}

#[test]
fn cursor_reports_are_found_as_in_csharp() {
    let mut rng = Rng::new(6);
    let mut script = Script::new("caps");
    for _ in 0..5_000 {
        let shapes = i32::from(rng.one_in(2));
        let mut reads = Vec::new();
        for _ in 0..rng.range(1, 8) {
            let mut bytes = String::new();
            for _ in 0..rng.range(1, 6) {
                let n = |rng: &mut Rng| {
                    (*rng.pick(&[0, 1, 2, 5, 16, 17, 40, 999_999_999, 2_147_483_647])).to_string()
                };
                bytes += &match rng.below(8) {
                    0 => char::from(rng.below(128) as u8).to_string(),
                    1 => (*rng.pick(&["\x1b", "[", ";", "?", ":", " ", "$", "\x07", "å", "R"]))
                        .into(),
                    2 => "\x1b[".into(),
                    3 => format!("\x1b[1;{}R", rng.below(20)),
                    _ => format!(
                        "\x1b[{}{}{};{}{}{}",
                        *rng.pick(&["", "", "", "?"]),
                        n(&mut rng),
                        *rng.pick(&["", "", "", ";3"]),
                        n(&mut rng),
                        *rng.pick(&["", "", "", " "]),
                        *rng.pick(&["R", "R", "R", "A", "~"])
                    ),
                };
            }
            reads.push(bytes);
        }
        if cursor_report_wraps_in_csharp(reads.concat().as_bytes()) {
            continue;
        }
        script.push(format!("sniffer {shapes}"));
        for bytes in reads {
            let hex = bytes.bytes().fold(String::new(), |mut s, b| {
                _ = write!(s, "{b:02x}");
                s
            });
            script.push(format!("sniff {hex}"));
        }
        script.push("giveup");
    }
    assert_same(&mut Oracle::start(), &script, port);
}
