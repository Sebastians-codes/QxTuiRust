use std::fmt::Write;

use parity::{Line, Oracle, Reply, Rng, Script, assert_same, keys_differ_from_csharp};
use qxtui::terminal::keys::{ESC_SETTLE_MS, KeyParser};

fn bool_(b: bool) -> &'static str {
    if b { "True" } else { "False" }
}

/// An absent value prints as nothing, as C# prints null.
fn some<T: std::fmt::Display>(v: Option<T>) -> String {
    v.map_or_else(String::new, |v| v.to_string())
}

fn keys(p: &mut KeyParser) -> String {
    let mut out = format!("{} {}:", bool_(p.has_keys()), bool_(p.has_pending()));
    while let Some(k) = p.read_key() {
        _ = write!(
            out,
            " {},{},{},{},{},{},{}",
            k.key as i32,
            u32::from(k.ch),
            bool_(k.shift),
            bool_(k.ctrl),
            bool_(k.alt),
            k.kind as i32,
            u32::from(k.base),
        );
    }
    out
}

fn mouse(p: &mut KeyParser, most: i32) -> String {
    let mut out = String::new();
    for _ in 0..most {
        let Some(m) = p.read_mouse() else { break };
        _ = write!(
            out,
            " {},{},{},{},{},{},{},{},{}",
            m.x,
            m.y,
            m.button,
            m.kind as i32,
            m.px,
            m.py,
            bool_(m.shift),
            bool_(m.ctrl),
            bool_(m.alt),
        );
    }
    out
}

fn state(p: &KeyParser) -> String {
    let palette: Vec<_> = p.palette().iter().map(|c| some(c.map(|c| c.raw()))).collect();
    format!(
        "fg {} bg {} palette {} version {} flags {} name {} da {} graphics {} \
         cell {}x{} window {}x{} pixel {} focus {} pending {}",
        some(p.foreground().map(|c| c.raw())),
        some(p.background().map(|c| c.raw())),
        palette.join(","),
        p.color_version(),
        some(p.keyboard_flags()),
        p.terminal_name().unwrap_or_default(),
        bool_(p.device_attributes_seen()),
        p.kitty_graphics_reply().map_or("", bool_),
        p.cell_pixels().0,
        p.cell_pixels().1,
        p.window_pixels().0,
        p.window_pixels().1,
        p.pixel_mouse_supported().map_or("", bool_),
        p.focus_reports_supported().map_or("", bool_),
        bool_(p.has_pending()),
    )
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex")).collect()
}

fn port(script: &Script) -> Reply {
    let mut p = KeyParser::new();
    let mut reply = Reply::new();
    for l in script.lines() {
        let mut l = Line::new(l);
        let part = match l.verb() {
            "new" => {
                p = KeyParser::new();
                p.esc_as_alt = l.bool();
                continue;
            }
            "feed" => {
                let bytes = unhex(l.text());
                p.feed(&bytes, l.int() as u64);
                continue;
            }
            "flush" => {
                p.flush(l.int() as u64);
                continue;
            }
            "askeys" => {
                p.feed_as_keys(l.text());
                continue;
            }
            "forget" => {
                p.forget_probes();
                continue;
            }
            "keys" => keys(&mut p),
            "mouse" => mouse(&mut p, l.int()),
            "paste" => p.read_paste().map_or_else(|| "-".to_owned(), |t| format!("+{t}")),
            "focus" => {
                let change = p.take_focus_change();
                format!(
                    "{} {} {}",
                    bool_(change.is_some()),
                    bool_(change == Some(true)),
                    bool_(p.take_focus_lost())
                )
            }
            "state" => state(&p),
            verb => panic!("no verb {verb}"),
        };
        reply.push(part.into_bytes());
    }
    reply
}

// ---- scripts

fn num(rng: &mut Rng) -> String {
    match rng.below(12) {
        0 => String::new(),
        1 => "0".into(),
        2 => "1".into(),
        3 => (*rng.pick(&["2147483647", "2147483648", "99999999999", "007", "65535", "65536"]))
            .into(),
        4 => rng.below(100_000).to_string(),
        _ => rng.below(40).to_string(),
    }
}

/// A code point as the kitty protocol sends it: its own keys, letters, the surrogate and BMP
/// edges, emoji.
fn code(rng: &mut Rng) -> String {
    match rng.below(8) {
        0 => (*rng.pick(&[
            8, 9, 13, 27, 31, 32, 127, 128, 57398, 57427, 57441, 57442, 57443, 57447, 57448, 57449,
        ]))
        .to_string(),
        1 => rng.range(i32::from(b'a') - 2, i32::from(b'z') + 3).to_string(),
        2 => (*rng.pick(&[
            0xD7FF, 0xD800, 0xDBFF, 0xDC00, 0xDFFF, 0xE000, 0xFFFF, 0x1_0000, 0x1F600, 0x10_FFFF,
            0x11_0000,
        ]))
        .to_string(),
        3 => rng.range(0x20, 0x300).to_string(),
        4 => rng.range(0x1F300, 0x1F700).to_string(),
        _ => num(rng),
    }
}

fn mods(rng: &mut Rng) -> String {
    let m = if rng.one_in(8) { num(rng) } else { rng.below(10).to_string() };
    if rng.one_in(2) { m } else { format!("{m}:{}", rng.below(5)) }
}

fn params(rng: &mut Rng) -> String {
    let mut s = String::new();
    if rng.one_in(6) {
        s.push(*rng.pick(&['?', '<', '=', '>']));
    }
    let fields = if rng.one_in(20) { rng.range(10, 30) } else { rng.below(5) };
    for i in 0..fields {
        if i > 0 {
            s.push(if rng.one_in(6) { ':' } else { ';' });
        }
        s += &num(rng);
    }
    s
}

fn color_spec(rng: &mut Rng) -> String {
    if rng.one_in(10) {
        return (*rng.pick(&["?", "rgb:", "rgb://", "rgba:0/0/0", "RGB:0/0/0", "#fff"])).into();
    }
    let channel = |rng: &mut Rng| {
        let mut s: String = (0..*rng.pick(&[1, 2, 2, 4, 4, 3, 0, 5]))
            .map(|_| *rng.pick(&['0', '1', '7', '8', '9', 'a', 'f', 'F', 'e']))
            .collect();
        if rng.one_in(15) {
            let pad = *rng.pick(&[" ", "\t", "\0", "+", "-", "g", "\n"]);
            if rng.one_in(2) { s.insert_str(0, pad) } else { s += pad }
        }
        s
    };
    let n = if rng.one_in(12) { *rng.pick(&[2, 4]) } else { 3 };
    let parts: Vec<_> = (0..n).map(|_| channel(rng)).collect();
    format!("rgb:{}", parts.join("/"))
}

/// One thing a terminal or a keyboard might send, or a part of it gone wrong.
fn fragment(rng: &mut Rng, out: &mut Vec<u8>) {
    let st = |rng: &mut Rng| *rng.pick(&["\x1b\\", "\x1b\\", "\x07", "\x18", "\x1a", "\x1b", ""]);
    let s: String = match rng.below(20) {
        0 => {
            out.push(rng.below(128) as u8);
            return;
        }
        1 => {
            out.push(rng.below(256) as u8);
            return;
        }
        2 => (*rng
            .pick(&["a", "q", " ", "\r", "\n", "\t", "\x7f", "\x08", "\x03", "\x1b", "~", "["]))
        .into(),
        3 => (*rng.pick(&["å", "€", "😀", "👨\u{200d}👩", "\u{FFFD}", "\u{10FFFF}", "é"])).into(),
        4 => {
            // UTF-8 cut short, overlong, surrogate and past the last code point
            const BAD: &[&[u8]] = &[
                b"\xC3",
                b"\xE2\x82",
                b"\xF0\x9F\x98",
                b"\xC0\xAF",
                b"\xE0\x80\x80",
                b"\xED\xA0\x80",
                b"\xF4\x90\x80\x80",
                b"\xF8\x88",
                b"\x80",
                b"\xBF\xBF",
                b"\xF0\x80\x80\x80",
                b"\xC1\x81",
                b"\xE2\x41\x41",
            ];
            out.extend_from_slice(rng.pick(BAD));
            return;
        }
        5 => format!(
            "\x1b{}",
            *rng.pick(&["\t", "\r", "\x7f", "h", "~", "!", " ", "å", "\n", "\x1b"])
        ),
        6 => format!(
            "\x1bO{}",
            *rng.pick(&["A", "B", "C", "D", "H", "F", "P", "Q", "R", "S", "Z", "x", "1", "\x1b"])
        ),
        7 => format!(
            "\x1b[{}{}",
            params(rng),
            *rng.pick(&[
                "A", "B", "C", "D", "H", "F", "Z", "P", "Q", "R", "S", "~", "~", "u", "t", "c",
                "I", "O", "M", "y", "\x1b", "\x07"
            ])
        ),
        8 => format!(
            "\x1b[{}{}~",
            *rng.pick(&[
                0, 1, 2, 3, 4, 5, 6, 7, 8, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 23, 24, 25,
                27
            ]),
            if rng.one_in(2) { format!(";{}", mods(rng)) } else { String::new() }
        ),
        9 => {
            let mut s = format!("\x1b[{}", code(rng));
            if rng.one_in(3) {
                _ = write!(s, ":{}", code(rng));
                if rng.one_in(3) {
                    _ = write!(s, ":{}", code(rng));
                }
            }
            if rng.one_in(2) {
                _ = write!(s, ";{}", mods(rng));
                if rng.one_in(3) {
                    _ = write!(s, ";{}", code(rng));
                    if rng.one_in(5) {
                        _ = write!(s, ":{}", code(rng));
                    }
                }
            }
            s + "u"
        }
        10 => {
            // one field too few or too many as well: only three make a key
            let mut s = format!("\x1b[27;{}", mods(rng));
            for _ in 0..*rng.pick(&[1, 1, 1, 1, 0, 2, 2, 3]) {
                _ = write!(s, ";{}", code(rng));
            }
            s + "~"
        }
        11 => {
            let btn = match rng.below(4) {
                0 => num(rng),
                _ => rng.below(256).to_string(),
            };
            let end = *rng.pick(&["M", "M", "m"]);
            match rng.below(10) {
                0 => format!("\x1b[<{}{end}", params(rng)),
                1 => format!("\x1b[<{btn};{}{end}", num(rng)),
                _ => format!("\x1b[<{btn};{};{}{end}", num(rng), num(rng)),
            }
        }
        12 => {
            let body = *rng.pick(&["hi", "", "a\x1b[Ab", "😀\nx", "\x1b[201", "~", "\x03\x7f"]);
            let end = *rng.pick(&["\x1b[201~", "\x1b[201~", "\x1b[201~", ""]);
            format!("\x1b[200~{body}{end}")
        }
        13 => {
            let mode = *rng.pick(&["1016", "1004", "2004", "", "10161016101610161016"]);
            format!("\x1b[{}{mode};{}$y", *rng.pick(&["?", "?", "?", ""]), num(rng))
        }
        14 => format!("\x1b[{};{};{}t", *rng.pick(&[4, 6, 16, 8]), num(rng), num(rng)),
        15 => {
            let body = match rng.below(5) {
                0 => "x".repeat(rng.range(90, 100) as usize),
                1 => "å 1.0".into(),
                2 => String::new(),
                _ => (*rng.pick(&["foot(1.14.0)", "kitty 0.3", "a\x1bb"])).into(),
            };
            let head = *rng.pick(&[">|", ">|", ">|", "|", "1$r", ">"]);
            format!("\x1bP{head}{body}{}", st(rng))
        }
        16 => {
            let keys =
                *rng.pick(&["i=31", "i=31", "i=3", "i=311", "a=q,i=31", "i=31,p=1", "I=31", ""]);
            let answer = *rng.pick(&["OK", "OK", "ENOENT:x", "O", "", "OKAY"]);
            let head = *rng.pick(&["G", "G", "G", "g", ""]);
            let semi = *rng.pick(&[";", ";", ";", ""]);
            format!("\x1b_{head}{keys}{semi}{answer}{}", st(rng))
        }
        17 => {
            let what = *rng.pick(&["10", "11", "4", "4", "12", "010", ""]);
            let index = if what == "4" {
                let i = *rng.pick(&[
                    "0",
                    "1",
                    "15",
                    "16",
                    "-1",
                    "-0",
                    "+7",
                    " 3 ",
                    "3\0",
                    "x",
                    "",
                    "99999999999",
                ]);
                format!("{i};")
            } else {
                String::new()
            };
            let long = if rng.one_in(30) { "0".repeat(130) } else { String::new() };
            format!("\x1b]{what};{index}{}{long}{}", color_spec(rng), st(rng))
        }
        18 => format!("\x1b[?{}{}", num(rng), *rng.pick(&["u", "c", "h"])),
        _ => format!(
            "\x1b[{}{}{}",
            params(rng),
            *rng.pick(&[" ", "$", "\"", "/"]),
            *rng.pick(&["q", "y", "p", "~"])
        ),
    };
    out.extend_from_slice(s.as_bytes());
}

fn stream(rng: &mut Rng, most: i32) -> Vec<u8> {
    let mut out = Vec::new();
    for _ in 0..rng.range(1, most + 1) {
        let start = out.len();
        fragment(rng, &mut out);
        // left out alone, so the rest of a long session is still compared
        if keys_differ_from_csharp(&out[start..]) {
            out.truncate(start);
        }
    }
    if rng.one_in(8) {
        // cut anywhere, or with a byte knocked over
        let at = rng.below(out.len().max(1) as i32) as usize;
        if rng.one_in(2) {
            out.truncate(at);
        } else if at < out.len() {
            out[at] = rng.below(256) as u8;
        }
    }
    out
}

fn feed(script: &mut Script, bytes: &[u8], now: u64) {
    if bytes.is_empty() {
        return;
    }
    let hex = bytes.iter().fold(String::new(), |mut s, b| {
        _ = write!(s, "{b:02x}");
        s
    });
    script.push(format!("feed {hex} {now}"));
}

fn read_all(script: &mut Script) {
    for line in ["keys", "mouse 1000", "paste", "paste", "focus", "state"] {
        script.push(line);
    }
}

#[test]
fn short_streams_whole_and_cut_at_every_place() {
    let mut rng = Rng::new(3);
    let mut script = Script::new("keys");
    for _ in 0..2_000 {
        let data = stream(&mut rng, 3);
        if keys_differ_from_csharp(&data) {
            continue;
        }
        let alt = i32::from(rng.one_in(3));
        // a cut of 0 is the stream whole
        let step = if data.len() > 60 { 7 } else { 1 };
        for cut in (0..data.len().max(1)).step_by(step) {
            script.push(format!("new {alt}"));
            let gap = *rng.pick(&[0, 0, ESC_SETTLE_MS - 1, ESC_SETTLE_MS, ESC_SETTLE_MS + 1]);
            if cut > 0 {
                feed(&mut script, &data[..cut], 1000);
                script.push(format!("flush {}", 1000 + gap));
                script.push("keys");
                script.push("mouse 1000");
                script.push("paste");
            }
            feed(&mut script, &data[cut..], 1000 + gap);
            script.push(format!("flush {}", 1000 + gap));
            read_all(&mut script);
            script.push(format!("flush {}", 2000));
            script.push("keys");
        }
    }
    assert_same(&mut Oracle::start(), &script, port);
}

#[test]
fn long_sessions_read_in_pieces() {
    let mut rng = Rng::new(4);
    let mut script = Script::new("keys");
    for _ in 0..3_000 {
        let alt = i32::from(rng.one_in(3));
        let data = stream(&mut rng, 25);
        if keys_differ_from_csharp(&data) {
            continue;
        }
        script.push(format!("new {alt}"));
        let mut rest = &data[..];
        let mut now = 0;
        while !rest.is_empty() {
            let n = (rng.range(1, 12) as usize).min(rest.len());
            now += *rng.pick(&[0, 0, 1, 16, 33, 49, 50, 51, 200]) as u64;
            feed(&mut script, &rest[..n], now);
            rest = &rest[n..];
            if rng.one_in(3) {
                now += *rng.pick(&[0, 16, 49, 50, 51]) as u64;
                script.push(format!("flush {now}"));
            }
            match rng.below(14) {
                0 => script.push("keys"),
                1 => script.push(format!("mouse {}", rng.below(3))),
                2 => script.push("paste"),
                3 => script.push("focus"),
                4 => script.push("state"),
                5 => script.push("forget"),
                6 => {
                    let text = *rng.pick(&["ab", "å😀", "\x1b[A", "\r\n\t\x7f", "\u{FFFD}"]);
                    script.push(format!("askeys {}", Script::quote(text)));
                }
                _ => {}
            }
        }
        script.push(format!("flush {}", now + 100));
        read_all(&mut script);
    }
    assert_same(&mut Oracle::start(), &script, port);
}

#[test]
fn emoji_cut_between_reads_and_with_modifiers() {
    let mut script = Script::new("keys");
    let mut streams: Vec<String> =
        vec!["😀".into(), "\x1b😀".into(), "a😀😁b".into(), "\x1b[200~😀\x1b[201~".into()];
    for mods in ["", ";1", ";2", ";3", ";5", ";2:2", ";2:3", ";6"] {
        streams.push(format!("\x1b[128512{mods}u"));
        streams.push(format!("\x1b[97:128512{mods}u"));
        streams.push(format!("\x1b[97{};128512u", if mods.is_empty() { ";1" } else { mods }));
    }
    for seq in &streams {
        for alt in [0, 1] {
            for cut in 0..seq.len() {
                script.push(format!("new {alt}"));
                feed(&mut script, &seq.as_bytes()[..cut], 0);
                script.push("flush 0");
                script.push("keys");
                feed(&mut script, &seq.as_bytes()[cut..], 0);
                read_all(&mut script);
            }
        }
    }
    assert_same(&mut Oracle::start(), &script, port);
}
