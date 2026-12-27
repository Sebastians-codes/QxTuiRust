use parity::{Oracle, Reply, Script, assert_same};
use qxtui::text::chars::{Class, class, to_lower};
use std::fmt::Write;

fn port(_: &Script) -> Reply {
    let classes = (0..=u16::MAX)
        .map(|u| match class(u) {
            Class::Upper => 'U',
            Class::Lower => 'l',
            Class::Letter => 'L',
            Class::Digit => 'd',
            Class::Space => 's',
            Class::Other => '.',
        })
        .collect::<String>();
    let mut lower = String::new();
    for u in 0..=u16::MAX {
        if to_lower(u) != u {
            _ = write!(lower, "{u:x}>{:x} ", to_lower(u));
        }
    }
    vec![classes.into_bytes(), lower.into_bytes()]
}

#[test]
fn every_unit_is_classed_and_lowered_as_in_csharp() {
    assert_same(&mut Oracle::start(), &Script::new("chars"), port);
}
