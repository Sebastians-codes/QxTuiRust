use parity::{Line, Oracle, Reply, Rng, Script, assert_same};
use qxtui::Color;

fn port(script: &Script) -> Reply {
    script
        .lines()
        .iter()
        .map(|l| {
            let mut l = Line::new(l);
            let answer = match l.verb() {
                "mix" => {
                    let (a, b) = (Color::from_raw(l.int()), Color::from_raw(l.int()));
                    a.mix(b, l.float()).raw()
                }
                "luma" => Color::from_raw(l.int()).luma(),
                verb => panic!("no verb {verb}"),
            };
            answer.to_string().into_bytes()
        })
        .collect()
}

#[test]
fn colours_blend_and_weigh_as_in_csharp() {
    let mut rng = Rng::new(1);
    let mut script = Script::new("color");
    let color = |rng: &mut Rng| match rng.below(8) {
        0 => -1,
        1 => rng.below(256),
        _ => Color::rgb(rng.below(256) as u8, rng.below(256) as u8, rng.below(256) as u8).raw(),
    };
    for _ in 0..20_000 {
        let (a, b) = (color(&mut rng), color(&mut rng));
        script.push(format!("mix {a} {b} {}", rng.range(-64, 320) as f32 / 256.0));
        let rgb = Color::rgb(rng.below(256) as u8, rng.below(256) as u8, rng.below(256) as u8);
        script.push(format!("luma {}", rgb.raw()));
    }
    assert_same(&mut Oracle::start(), &script, port);
}
