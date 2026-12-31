use super::*;
use crate::terminal::KeyParser;

/// The chord of each key in what a terminal sent.
fn sent(bytes: &[u8]) -> Vec<String> {
    let mut parser = KeyParser::new();
    parser.feed(bytes, 0);
    parser.flush(1000);
    std::iter::from_fn(|| parser.read_key())
        .filter_map(|event| Chord::of(&event))
        .map(|chord| chord.to_string())
        .collect()
}

fn chord(text: &str) -> Chord {
    Chord::parse(text).unwrap()
}

#[test]
fn what_is_shown_reads_back() {
    for text in [
        "j",
        "G",
        "+",
        "-",
        ",",
        "Ctrl++",
        "Ctrl+P",
        "Ctrl+Shift+N",
        "Alt+Left",
        "Shift+Del",
        "F2",
        "Space",
        "Esc",
        "PgDn",
        "Shift+Tab",
        "~",
        "ä",
    ] {
        assert_eq!(chord(text).to_string(), text);
    }
    assert_eq!(chord("ctrl+shift+n"), chord("Ctrl+Shift+N"));
    assert_eq!(chord("shift+g"), chord("G"));
    assert_eq!(chord("delete"), chord("Del"));
    for wrong in ["", "Hyper+a", "ab", "Ctrl+", "F13"] {
        assert_eq!(Chord::parse(wrong), None, "{wrong}");
    }
    let keys = parse_keys("j, Down, g g, ,").unwrap();
    assert_eq!(keys_text(&keys), "j, Down, g g, ,");
    assert_eq!(parse_keys(""), Ok(Vec::new()));
    assert!(parse_keys("g g g").is_err() && parse_keys("j, nope").is_err());
}

#[test]
fn both_kinds_of_terminal_send_the_same_chords() {
    // plain
    assert_eq!(
        sent(b"\x10\x00\n\t\x1b[Z\x1b[3;2~\x1b\x0d"),
        ["Ctrl+P", "Ctrl+Space", "Ctrl+J", "Tab", "Shift+Tab", "Shift+Del", "Alt+Enter"]
    );
    // with the kitty protocol: Ctrl+P, Ctrl+Shift+N, Ctrl+3, Ctrl+Space, G, Alt+x
    let kitty = b"\x1b[112;5u\x1b[110;6u\x1b[51;5u\x1b[32;5u\x1b[103:71;2u\x1b[120;3u";
    assert_eq!(sent(kitty), ["Ctrl+P", "Ctrl+Shift+N", "Ctrl+3", "Ctrl+Space", "G", "Alt+X"]);
}

#[test]
fn only_what_a_plain_terminal_can_send_is_said_to_be() {
    // every key a plain terminal sends is one it is said to
    for byte in 0..=127u8 {
        let mut parser = KeyParser::new();
        parser.feed(&[byte], 0);
        parser.flush(1000);
        for chord in std::iter::from_fn(|| parser.read_key()).filter_map(|key| Chord::of(&key)) {
            // Backspace's other byte, and Ctrl with a sign, which keyboards put where they like
            let odd = chord.ctrl && chord.key == Key::Char && !chord.ch.is_ascii_lowercase();
            assert!(chord.plain_sends() || odd, "byte {byte} sends {chord}");
        }
    }
    for text in ["Ctrl+3", "Ctrl+Shift+N", "Ctrl+I", "Ctrl+M", "Alt+x", "Ctrl+Enter"] {
        assert!(!chord(text).plain_sends(), "{text}");
    }
}

#[test]
fn a_chord_comes_back_from_its_event() {
    for text in ["j", "G", "Ctrl+P", "Ctrl+Shift+N", "Alt+x", "Shift+Tab", "F5", "Ctrl+Space"] {
        assert_eq!(Chord::of(&chord(text).event()), Some(chord(text)), "{text}");
    }
    assert!(chord("Ctrl+P").event().is_ctrl('p'));
}

const LIST: u32 = 1;
const GRID: u32 = 2;

fn map() -> Keymap {
    let mut map = Keymap::default();
    map.add("down", "Down", LIST | GRID, "j, Down").unwrap();
    map.add("up-folder", "Up a folder", LIST, "h").unwrap();
    map.add("left", "Left", GRID, "h").unwrap();
    map.add("first", "First", LIST | GRID, "g g").unwrap();
    map.add("copy", "Copy", LIST | GRID, "y y, Ctrl+C").unwrap();
    map
}

#[test]
fn a_key_means_what_its_place_says() {
    let map = map();
    let hit = |place, waiting: Option<&str>, key| map.hit(place, waiting.map(chord), chord(key));
    assert_eq!(hit(LIST, None, "h"), Hit::Run(1));
    assert_eq!(hit(GRID, None, "h"), Hit::Run(2));
    assert_eq!(hit(LIST, None, "g"), Hit::Wait);
    assert_eq!(hit(LIST, Some("g"), "g"), Hit::Run(3));
    // a second key that makes nothing of the first counts for itself
    assert_eq!(hit(LIST, Some("g"), "j"), Hit::Run(0));
    assert_eq!(hit(LIST, Some("y"), "g"), Hit::Wait);
    assert_eq!(hit(LIST, None, "x"), Hit::Nothing);
    assert!(map.clashes(1).next().is_none() && map.clashes(2).next().is_none());
}

#[test]
fn a_key_used_twice_is_said_and_each_command_can_be_set_back() {
    let mut map = map();
    map.bind(1, parse_keys("j, g").unwrap());
    // "j" is Down's, and "g" begins "g g": both are clashes
    assert_eq!(map.clashes(1).collect::<Vec<_>>(), [0, 3]);
    assert_eq!(map.clashes(0).collect::<Vec<_>>(), [1]);
    assert!(map.commands()[1].is_changed());
    map.reset(1);
    assert!(map.clashes(1).next().is_none() && !map.commands()[1].is_changed());
}

#[test]
fn a_changed_key_reaches_a_widget_as_its_usual_one() {
    let mut map = Keymap::default();
    map.add("play", "Play", 1, "p").unwrap();
    map.add("sound", "Sound", 1, "m").unwrap();
    let given = |map: &Keymap, key: &str| map.translate(1, &chord(key).event());
    assert_eq!(given(&map, "p"), chord("p").event());
    map.bind(0, parse_keys("x").unwrap());
    assert_eq!(given(&map, "x"), chord("p").event());
    assert_eq!(given(&map, "p").key, Key::None);
    assert_eq!(given(&map, "m"), chord("m").event());
    assert_eq!(given(&map, "z"), chord("z").event());
    // one command's usual key, given to another
    map.bind(1, parse_keys("p").unwrap());
    assert_eq!(given(&map, "p"), chord("m").event());
}

#[test]
fn a_key_the_user_chose_wins_over_the_same_one_from_the_start() {
    let mut map = Keymap::default();
    let hidden = map.add("hidden", "Hidden", 1, ".").unwrap();
    let quit = map.add("quit", "Quit", 1, "q").unwrap();
    map.bind(quit, parse_keys(".").unwrap());
    assert_eq!(map.hit(1, None, chord(".")), Hit::Run(quit));
    assert_eq!(map.translate(1, &chord(".").event()), chord("q").event());
    map.reset(quit);
    assert_eq!(map.hit(1, None, chord(".")), Hit::Run(hidden));
}
