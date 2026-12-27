//! The clipboard's choice of tools and its sequence, against the original: `Clipboards.cs`.

use parity::{Line, Oracle, Reply, Rng, Script, assert_replies};
use qxtui::core::clipboard::{Platform, Tool, copy_tool, osc52, read_tool};

const PROGRAMS: [&str; 6] = ["pbcopy", "pbpaste", "wl-copy", "wl-paste", "xclip", "xsel"];

fn chosen(tool: Option<Tool>) -> String {
    tool.map_or("-".into(), |(name, args)| format!("{name} {}", args.join(" ")))
}

fn port(script: &Script) -> Reply {
    let mut reply = Reply::new();
    for line in script.lines() {
        let mut l = Line::new(line);
        match l.verb() {
            "tool" => {
                let platform = if l.int() != 0 { Platform::MacOs } else { Platform::Linux };
                let (wayland, display, has) = (l.int() == 2, l.int() == 2, l.int());
                let has = |name: &str| {
                    PROGRAMS.iter().position(|&p| p == name).is_some_and(|at| has & 1 << at != 0)
                };
                reply.push(chosen(copy_tool(platform, wayland, display, has)).into_bytes());
                reply.push(chosen(read_tool(platform, wayland, display, has)).into_bytes());
            }
            "osc" => {
                let mut bytes = Vec::new();
                osc52(&mut bytes, l.text().as_bytes());
                reply.push(bytes);
            }
            verb => panic!("unknown verb {verb}"),
        }
    }
    reply
}

fn text(rng: &mut Rng, most: i32) -> String {
    const PIECES: &[&str] = &["a", "y", " ", "é", "世", "🙂", "Z", "9", "+", "/"];
    (0..rng.below(most + 1)).map(|_| *rng.pick(PIECES)).collect()
}

#[test]
fn tools_and_sequences_are_the_csharp_ones() {
    let mut script = Script::new("clipboard");
    for platform in 0..2 {
        for wayland in 0..3 {
            for display in 0..3 {
                for has in 0..64 {
                    script.push(format!("tool {platform} {wayland} {display} {has}"));
                }
            }
        }
    }
    let mut rng = Rng::new(0x0520);
    for _ in 0..3000 {
        let text = text(&mut rng, 12);
        script.push(format!("osc {}", Script::quote(&text)));
    }
    let want = Oracle::start().ask(&script);
    assert_replies(&script, &want, &port(&script));
}
