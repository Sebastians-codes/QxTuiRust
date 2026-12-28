use super::*;

fn parser(bytes: &[u8]) -> KeyParser {
    let mut p = KeyParser::new();
    p.feed(bytes, 0);
    p
}

fn drain(p: &mut KeyParser) -> (Vec<KeyEvent>, Vec<MouseEvent>) {
    (std::iter::from_fn(|| p.read_key()).collect(), std::iter::from_fn(|| p.read_mouse()).collect())
}

/// Fed at once, then left long enough for a lone Esc to settle.
fn keys(bytes: &str) -> Vec<KeyEvent> {
    let mut p = parser(bytes.as_bytes());
    p.flush(0);
    p.flush(ESC_SETTLE_MS);
    drain(&mut p).0
}

fn only(bytes: &str) -> KeyEvent {
    let events = keys(bytes);
    assert_eq!(events.len(), 1, "{bytes:?}: {events:?}");
    events[0]
}

fn names(bytes: &str) -> Vec<Key> {
    keys(bytes).iter().map(|e| e.key).collect()
}

fn alt(ev: KeyEvent) -> KeyEvent {
    KeyEvent { alt: true, ..ev }
}

#[test]
fn plain_chars() {
    assert_eq!(keys("qw"), [KeyEvent::of_char('q'), KeyEvent::of_char('w')]);
}

#[test]
fn line_feed_is_an_enter_tagged_as_ctrl_j() {
    let events = keys("\r\n");
    assert_eq!((events[0].key, events[0].ch), (Key::Enter, '\0'));
    assert_eq!((events[1].key, events[1].ch), (Key::Enter, '\n'));
}

#[test]
fn esc_tab_and_esc_enter_are_one_alt_key() {
    assert_eq!(only("\x1b\t"), alt(KeyEvent::of(Key::Tab)));
    assert_eq!(only("\x1b\r"), alt(KeyEvent::of(Key::Enter)));
}

#[test]
fn shift_tab_is_back_tab() {
    assert_eq!(names("\t\x1b[Z"), [Key::Tab, Key::BackTab]);
}

#[test]
fn non_ascii_utf8_is_one_char_per_key() {
    let want = ['å', 'ä', 'ö', '€', '😀'].map(KeyEvent::of_char);
    assert_eq!(keys("åäö€😀"), want);
}

#[test]
fn non_ascii_cut_short_is_dropped_and_the_next_key_kept() {
    let mut p = parser(b"\xC3a");
    assert_eq!(drain(&mut p).0, [KeyEvent::of_char('a')]);
}

#[test]
fn arrows_csi_and_ss3() {
    assert_eq!(names("\x1b[A\x1b[B\x1b[C\x1b[D"), [Key::Up, Key::Down, Key::Right, Key::Left]);
    assert_eq!(names("\x1bOA\x1bOD"), [Key::Up, Key::Left]);
}

#[test]
fn enter_space_escape() {
    assert_eq!(names("\r \x1b"), [Key::Enter, Key::Space, Key::Escape]);
}

#[test]
fn partial_sequence_is_buffered_until_complete() {
    let mut p = parser(b"\x1b[");
    assert_eq!(p.read_key(), None);
    p.feed(b"C", 0);
    assert_eq!(p.read_key(), Some(KeyEvent::of(Key::Right)));
}

#[test]
fn lone_esc_then_char_yields_both() {
    assert_eq!(keys("\x1bq"), [KeyEvent::of(Key::Escape), KeyEvent::of_char('q')]);
}

#[test]
fn esc_as_alt_reads_esc_and_a_letter_as_one_key() {
    let mut p = KeyParser { esc_as_alt: true, ..KeyParser::new() };
    p.feed(b"\x1bh\x1bL\x1b1", 0);
    assert_eq!(drain(&mut p).0, ['h', 'L', '1'].map(|c| alt(KeyEvent::of_char(c))));

    p.feed(b"\x1b[D\x1bOA", 0);
    assert_eq!(drain(&mut p).0, [KeyEvent::of(Key::Left), KeyEvent::of(Key::Up)]);

    p.feed(b"\x1b\x7f", 0);
    assert_eq!(p.read_key(), Some(alt(KeyEvent::of(Key::Backspace))));
}

#[test]
fn function_keys() {
    for (bytes, key) in [
        ("\x1bOP", Key::F1),
        ("\x1bOS", Key::F4),
        ("\x1b[15~", Key::F5),
        ("\x1b[24~", Key::F12),
        ("\x1b[2~", Key::Insert),
        ("\x1b[3~", Key::Delete),
    ] {
        assert_eq!(only(bytes).key, key, "{bytes:?}");
    }
}

#[test]
fn modified_function_keys() {
    let f1 = only("\x1b[1;2P");
    assert_eq!((f1.key, f1.shift), (Key::F1, true));
    let f5 = only("\x1b[15;5~");
    assert_eq!((f5.key, f5.ctrl), (Key::F5, true));
}

#[test]
fn colour_answers_are_stored_not_typed() {
    let mut p = KeyParser { esc_as_alt: true, ..KeyParser::new() };
    p.feed(
        b"\x1b]11;rgb:1e1e/1e1e/2e2e\x1b\\\x1b]10;rgb:ff/80/00\x07\x1b]4;1;rgb:cccc/0000/0000\x1b\\x",
        0,
    );
    assert_eq!(drain(&mut p).0, [KeyEvent::of_char('x')]);
    assert_eq!(p.background(), Some(Color::rgb(30, 30, 46)));
    assert_eq!(p.foreground(), Some(Color::rgb(255, 128, 0)));
    assert_eq!(p.palette()[1], Some(Color::rgb(204, 0, 0)));
    assert_eq!(p.color_version(), 3);
}

#[test]
fn ctrl_c_is_the_interrupt_char() {
    assert_eq!(only("\x03"), KeyEvent::of_char('\x03'));
}

// ---- chunking

/// A stream cut into reads, each followed by what an app does at the end of a frame.
fn chunked(data: &[u8], cuts: &[usize]) -> (Vec<KeyEvent>, Vec<MouseEvent>) {
    let mut p = KeyParser::new();
    let (mut all_keys, mut all_mouse) = (Vec::new(), Vec::new());
    let mut start = 0;
    for &cut in cuts.iter().chain([&data.len()]) {
        p.feed(&data[start..cut], 0);
        p.flush(0);
        let (k, m) = drain(&mut p);
        all_keys.extend(k);
        all_mouse.extend(m);
        start = cut;
    }
    p.flush(0);
    let (k, m) = drain(&mut p);
    all_keys.extend(k);
    all_mouse.extend(m);
    (all_keys, all_mouse)
}

#[test]
fn every_split_point_reads_the_same() {
    for seq in [
        "\x1b[A",
        "\x1b[6~",
        "\x1b[<0;15;7M",
        "\x1b[<0;15;7m",
        "\x1b[<32;115;33M",
        "\x1b[<65;60;32M",
        "\x1b[16;10;20t",
        "\x1b[4;800;1600t",
        "abc \t\r\x7f",
        "\x1b",
        "\x1b\x1b[<65;1;1M",
        "\x1b[<65;60;32M\x1b[<65;60;33Mq\x1b[B",
    ] {
        let data = seq.as_bytes();
        let whole = chunked(data, &[]);
        for cut in 1..data.len() {
            assert_eq!(chunked(data, &[cut]), whole, "{seq:?} cut at {cut}");
        }
    }
}

#[test]
fn mouse_bytes_never_become_keys() {
    for seq in ["\x1b[<0;15;7M", "\x1b[<65;60;32M"] {
        for cut in 1..seq.len() {
            assert_eq!(chunked(seq.as_bytes(), &[cut]).0, [], "{seq:?} cut at {cut}");
        }
    }
}

fn soup(seed: &mut u64) -> u8 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    (*seed >> 24) as u8
}

#[test]
fn random_soup_recovers() {
    let mut seed = 0x00C0_FFEE;
    for _ in 0..300 {
        let buf: [u8; 64] = std::array::from_fn(|_| soup(&mut seed));
        let mut p = KeyParser::new();
        let mut rest = &buf[..];
        while !rest.is_empty() {
            let n = (usize::from(soup(&mut seed) % 7) + 1).min(rest.len());
            p.feed(&rest[..n], 0);
            p.flush(0);
            drain(&mut p);
            rest = &rest[n..];
        }
        // SUB aborts a half-received device string, then keys flow
        p.feed(b"\x1a\x1b[B", 0);
        let (keys, _) = drain(&mut p);
        // a paste left open swallows everything up to its end, as text
        assert!(p.state == State::Paste || keys.iter().any(|k| k.key == Key::Down), "{buf:?}");
    }
}

#[test]
fn three_way_splits_match_on_a_combined_stream() {
    let stream = b"\x1b[<65;60;32Mhello\x1b[B\x1b[<0;9;9M\x1b[6~\x1b[16;8;16t";
    let whole = chunked(stream, &[]);
    for a in 1..stream.len() {
        for b in a..stream.len() {
            assert_eq!(chunked(stream, &[a, b]), whole, "cut at {a} and {b}");
        }
    }
}

// ---- the kitty keyboard protocol

#[test]
fn kitty_event_types() {
    let events = keys("\x1b[119u\x1b[119;1:2u\x1b[119;1:3u");
    let kinds: Vec<_> = events.iter().map(|e| e.kind).collect();
    assert_eq!(kinds, [KeyKind::Press, KeyKind::Repeat, KeyKind::Release]);
    assert!(events.iter().all(|e| (e.ch, e.base) == ('w', 'w')));
}

#[test]
fn associated_text_is_the_char_and_base_the_physical_key() {
    let press = only("\x1b[49:33;2;33u");
    assert_eq!((press.ch, press.base, press.shift), ('!', '1', true));
    // its release carries no text: the shifted key stands in
    let release = only("\x1b[49:33;2:3u");
    assert_eq!((release.ch, release.base, release.kind), ('!', '1', KeyKind::Release));
}

#[test]
fn a_character_past_the_bmp_is_one_key() {
    for seq in ["\x1b[128512u", "\x1b[97;1;128512u"] {
        assert_eq!(only(seq), KeyEvent::of_char('😀'), "{seq:?}");
    }
}

/// Half a surrogate pair is no character: as a key it is dropped, as the text or the shifted
/// key it is passed over, as typed bytes it is three replacement characters.
#[test]
fn surrogate_code_points_never_become_keys() {
    for code in [0xD800, 0xDBFF, 0xDC00, 0xDFFF] {
        assert_eq!(keys(&format!("\x1b[{code}u")), [], "{code:x}");
        assert_eq!(only(&format!("\x1b[97;1;{code}u")).ch, 'a', "{code:x} as text");
        assert_eq!(only(&format!("\x1b[97:{code};2u")).ch, 'A', "{code:x} as shifted");
    }
    let mut p = parser(b"\xED\xA0\x80");
    assert_eq!(drain(&mut p).0, [KeyEvent::of_char('\u{FFFD}'); 3]);
}

#[test]
fn non_ascii_text_comes_through() {
    assert_eq!(only("\x1b[229;1;229u").ch, 'å');
}

#[test]
fn ctrl_letter_stays_a_control_char() {
    let ev = only("\x1b[99;5u");
    assert_eq!((ev.ch, ev.ctrl, ev.base), ('\x03', true, 'c'));
}

#[test]
fn arrow_release_is_not_a_press() {
    let events = keys("\x1b[A\x1b[1;1:2A\x1b[1;1:3A");
    assert!(events.iter().all(|e| e.key == Key::Up));
    let kinds: Vec<_> = events.iter().map(|e| e.kind).collect();
    assert_eq!(kinds, [KeyKind::Press, KeyKind::Repeat, KeyKind::Release]);
}

#[test]
fn xterm_modified_arrow_and_tilde_event_types() {
    let right = only("\x1b[1;5C");
    assert_eq!((right.key, right.ctrl, right.kind), (Key::Right, true, KeyKind::Press));
    let delete = only("\x1b[3;1:3~");
    assert_eq!((delete.key, delete.kind), (Key::Delete, KeyKind::Release));
}

#[test]
fn modifier_keys_are_keys() {
    let events = keys("\x1b[57441;2u\x1b[57442;5u\x1b[57449;3u\x1b[57441;1:3u");
    let pressed: Vec<_> = events.iter().map(|e| e.key).collect();
    assert_eq!(pressed, [Key::Shift, Key::Ctrl, Key::Alt, Key::Shift]);
    assert_eq!(events[3].kind, KeyKind::Release);
}

#[test]
fn enter_esc_tab_space_as_csi_u() {
    let events = keys("\x1b[13u\x1b[27u\x1b[9;2u\x1b[32;1:3u");
    let pressed: Vec<_> = events.iter().map(|e| e.key).collect();
    assert_eq!(pressed, [Key::Enter, Key::Escape, Key::BackTab, Key::Space]);
    assert!(events[3].is_release());
}

#[test]
fn modify_other_keys() {
    let ev = only("\x1b[27;2;13~");
    assert_eq!((ev.key, ev.shift), (Key::Enter, true));
}

#[test]
fn modify_other_keys_takes_exactly_three_fields() {
    assert_eq!(keys("\x1b[27;2~\x1b[27;2;13;5~\x1b[27;2;13;~"), []);
}

#[test]
fn flags_reply_and_focus_events_are_not_keys() {
    let mut p = parser(b"\x1b[?31u\x1b[O\x1b[I");
    assert_eq!(p.read_key(), None);
    assert_eq!(p.keyboard_flags(), Some(31));
    assert!(p.take_focus_lost()); // out then back in: still lost keys
    assert!(!p.take_focus_lost());
    assert_eq!(p.take_focus_change(), Some(true));
    assert_eq!(p.take_focus_change(), None);
}

// ---- probe answers, mouse, paste

#[test]
fn cell_size_reply_and_raw_pixel_coords() {
    let mut p = parser(b"\x1b[16;10;20t");
    assert_eq!(p.cell_pixels(), (10, 20));
    p.feed(b"\x1b[<0;296;106M", 0);
    let ev = p.read_mouse().unwrap();
    assert_eq!((ev.px, ev.py), (295, 105));
}

#[test]
fn window_size_and_the_standard_cell_size_answer() {
    assert_eq!(parser(b"\x1b[4;800;1600t").window_pixels(), (1600, 800));
    assert_eq!(parser(b"\x1b[6;20;10t").cell_pixels(), (10, 20));
}

#[test]
fn wheel_sequence_split_across_a_frame_end_leaks_no_keys() {
    let mut p = parser(b"\x1b[<65;60;3");
    assert!(!p.has_pending());
    p.flush(ESC_SETTLE_MS);
    assert_eq!(p.read_key(), None);
    p.feed(b"2M", 100);
    let ev = p.read_mouse().unwrap();
    assert_eq!((ev.kind, ev.x, ev.y), (MouseKind::WheelDown, 59, 31));
    assert_eq!(p.read_key(), None);
}

#[test]
fn lone_escape_flushes_only_once_it_has_settled() {
    let mut p = KeyParser::new();
    p.feed(b"\x1b", 1000);
    assert!(p.has_pending());
    p.flush(1000 + ESC_SETTLE_MS - 1);
    assert_eq!(p.read_key(), None);
    p.flush(1000 + ESC_SETTLE_MS);
    assert_eq!(p.read_key(), Some(KeyEvent::of(Key::Escape)));
}

#[test]
fn pixel_mouse_reply_status_decides_support() {
    assert_eq!(KeyParser::new().pixel_mouse_supported(), None);
    for (status, supported) in [(0, false), (1, true), (2, true), (3, true), (4, false)] {
        let mut p = parser(format!("\x1b[?1016;{status}$y").as_bytes());
        assert_eq!(p.pixel_mouse_supported(), Some(supported), "status {status}");
        assert_eq!(p.read_key(), None);
        assert_eq!(p.read_mouse(), None);
    }
    assert_eq!(parser(b"\x1b[?2004;1$y").pixel_mouse_supported(), None);
    assert_eq!(parser(b"\x1b[?1004;2$y").focus_reports_supported(), Some(true));
}

#[test]
fn a_reply_split_across_reads_still_parses() {
    let mut p = parser(b"\x1b[?1016;2");
    assert!(!p.has_pending());
    p.flush(ESC_SETTLE_MS);
    p.feed(b"$y", 0);
    assert_eq!(p.pixel_mouse_supported(), Some(true));
    assert_eq!(p.read_key(), None);
}

#[test]
fn other_intermediate_sequences_are_dropped() {
    assert_eq!(keys("\x1b[0 q"), []);
    assert_eq!(names("\x1b[?1016;2$y\x1b[1;5A\x1b[B"), [Key::Up, Key::Down]);
}

#[test]
fn probe_replies_are_read_and_forgotten() {
    let mut p = parser(b"\x1bP>|foot(1.28)\x1b\\\x1b_Gi=31;OK\x1b\\\x1b[?62;22c");
    assert_eq!(p.terminal_name(), Some("foot(1.28)"));
    assert_eq!(p.kitty_graphics_reply(), Some(true));
    assert!(p.device_attributes_seen());
    assert_eq!(p.read_key(), None);
    p.forget_probes();
    assert_eq!(
        (p.terminal_name(), p.kitty_graphics_reply(), p.device_attributes_seen()),
        (None, None, false)
    );
}

#[test]
fn answers_about_pictures_are_handed_on_in_order() {
    let socket = "1;00112233445566778899aabbccddeeff;unix:/run/user/1000/a-terminal/12345.pictures";
    let hex: String = socket.bytes().map(|b| format!("{b:02x}")).collect();
    let name = "7A656d6573";
    let bytes = format!(
        "\x1b_Gi=31;OK\x1b\\\x1b_Gi=32;EPERM:no\x1b\\\x1bP1+r{name}={hex}\x1b\\\x1b[?62;22c\
         \x1b_Gi=77,I=5;OK\x1b\\\x1b_GI=5;OK\x1b\\\x1bP0+r{name}\x1b\\\x1bP1+r544e=78\x1b\\\
         \x1bP1+r{name}=7\x1b\\"
    );
    let want = [
        Reply::Image { id: KITTY_QUERY_ID, ok: true },
        Reply::Image { id: KITTY_FILE_QUERY_ID, ok: false },
        Reply::Capability(socket.into()),
        Reply::Attributes,
        Reply::Image { id: 77, ok: true },
    ];
    for cut in 0..bytes.len() {
        let mut p = KeyParser::new();
        p.feed(&bytes.as_bytes()[..cut], 0);
        p.feed(&bytes.as_bytes()[cut..], 0);
        let got: Vec<Reply> = std::iter::from_fn(|| p.take_reply()).collect();
        assert_eq!(got, want, "cut at {cut}");
        assert_eq!(p.read_key(), None);
    }
}

#[test]
fn answers_nobody_reads_do_not_pile_up() {
    let mut p = KeyParser::new();
    for _ in 0..10_000 {
        p.feed(b"\x1b[?62;22c", 0);
    }
    assert!(std::iter::from_fn(|| p.take_reply()).count() < 1000);
    p.feed(b"\x1b[?62;22c", 0);
    p.forget_probes();
    assert_eq!(p.take_reply(), None);
}

#[test]
fn a_paste_is_the_same_however_the_bytes_were_cut() {
    let all = "\x1b[200~a~b~~\x1b[201\x1b[20~201~räk\x1b[201~x".as_bytes();
    for cut in 0..=all.len() {
        for second in cut..=all.len() {
            let mut p = KeyParser::new();
            for part in [&all[..cut], &all[cut..second], &all[second..]] {
                p.feed(part, 0);
            }
            assert_eq!(p.read_paste().as_deref(), Some("a~b~~\x1b[201\x1b[20~201~räk"), "{cut}");
            assert_eq!(p.read_key(), Some(KeyEvent::of_char('x')), "{cut} {second}");
        }
    }
}

#[test]
fn a_paste_comes_after_the_mouse_reports_before_it() {
    let mut p = parser(b"\x1b[<0;3;4M\x1b[200~hi\x1b[A\x1b[201~");
    assert_eq!(p.read_paste(), None);
    assert!(p.read_mouse().is_some());
    let text = p.read_paste().unwrap();
    assert_eq!(text, "hi\x1b[A");
    assert_eq!(p.read_key(), None);
    p.feed_as_keys(&text);
    assert_eq!(drain(&mut p).0, ['h', 'i', '[', 'A'].map(KeyEvent::of_char));
}

#[test]
fn overlong_numbers_do_not_wrap_round_to_small_ones() {
    // 2^32 + 3 would be Delete, 2^32 + 200 the start of a paste
    assert_eq!(keys("\x1b[4294967299~"), []);
    assert_eq!(keys("\x1b[4294967496~a"), [KeyEvent::of_char('a')]);

    for report in ["99999999999;5;5", "0;4294967297;5", "0;5;4294967297"] {
        let report = format!("\x1b[<{report}M");
        assert_eq!(parser(report.as_bytes()).read_mouse(), None, "{report:?}");
    }

    let p = parser(b"\x1b[16;4294967306;20t\x1b[4;800;4294968896t");
    assert_eq!((p.cell_pixels(), p.window_pixels()), ((0, 0), (0, 0)));
    assert_eq!(parser(b"\x1b[?4294968312;1$y").pixel_mouse_supported(), None);
}

// ---- strings cut off

#[test]
fn an_escape_sequence_ends_an_unfinished_string() {
    // Alt+Shift+P and Alt+Underscore open DCS and APC
    for open in ["\x1bP", "\x1b_", "\x1b]"] {
        let bytes = format!("{open}abc\x1b[Bx");
        assert_eq!(names(&bytes), [Key::Down, Key::Char], "{bytes:?}");
    }
    let mut p = parser(b"\x1bP>|half\x1b]11;rgb:0/0/0\x07");
    assert_eq!(p.terminal_name(), None);
    assert_eq!(p.background(), Some(Color::rgb(0, 0, 0)));
    assert_eq!(p.read_key(), None);
}

#[test]
fn a_lone_esc_gets_out_of_a_string() {
    for open in ["\x1bP", "\x1b_", "\x1b]"] {
        let mut p = parser(open.as_bytes());
        p.feed(b"typed\x1b", 1000);
        assert!(p.has_pending(), "{open:?}");
        p.flush(1000 + ESC_SETTLE_MS - 1);
        assert_eq!(p.read_key(), None);
        p.flush(1000 + ESC_SETTLE_MS);
        assert_eq!(p.read_key(), Some(KeyEvent::of(Key::Escape)), "{open:?}");
        p.feed(b"q", 2000);
        assert_eq!(p.read_key(), Some(KeyEvent::of_char('q')), "{open:?}");
    }
}

#[test]
fn a_string_without_an_esc_waits_however_long() {
    let mut p = parser(b"\x1bP>|fo");
    p.flush(1_000_000);
    p.feed(b"ot\x1b\\", 1_000_000);
    assert_eq!(p.terminal_name(), Some("foot"));
    assert_eq!(p.read_key(), None);
}

// ---- the number pad under the kitty protocol

#[test]
fn number_pad_keys_that_type_give_their_character() {
    let pad = [
        (57399, '0'),
        (57400, '1'),
        (57401, '2'),
        (57402, '3'),
        (57403, '4'),
        (57404, '5'),
        (57405, '6'),
        (57406, '7'),
        (57407, '8'),
        (57408, '9'),
        (57409, '.'),
        (57410, '/'),
        (57411, '*'),
        (57412, '-'),
        (57413, '+'),
        (57415, '='),
        (57416, ','),
    ];
    for (code, own) in pad {
        let sent = only(&format!("\x1b[{code}u"));
        assert_eq!(sent, KeyEvent { base: own, ..KeyEvent::of_char(own) }, "{code}");
        // the text the terminal sent wins: a locale's decimal comma, say
        let typed = only(&format!("\x1b[{code};1;1643u"));
        assert_eq!(typed, KeyEvent { base: own, ..KeyEvent::of_char('\u{66b}') }, "{code}");
    }
}

#[test]
fn number_pad_keys_that_do_not_type_are_the_main_keys() {
    let pad = [
        (57414, Key::Enter),
        (57417, Key::Left),
        (57418, Key::Right),
        (57419, Key::Up),
        (57420, Key::Down),
        (57421, Key::PageUp),
        (57422, Key::PageDown),
        (57423, Key::Home),
        (57424, Key::End),
        (57425, Key::Insert),
        (57426, Key::Delete),
    ];
    for (code, key) in pad {
        assert_eq!(only(&format!("\x1b[{code}u")), KeyEvent::of(key), "{code}");
    }
}

#[test]
fn number_pad_keys_carry_modifiers_and_events() {
    let ev = only("\x1b[57400;6:3u");
    assert_eq!(
        (ev.ch, ev.shift, ev.ctrl, ev.alt, ev.kind),
        ('1', true, true, false, KeyKind::Release)
    );
    let ev = only("\x1b[57419;3:2u");
    assert_eq!((ev.key, ev.alt, ev.kind), (Key::Up, true, KeyKind::Repeat));
    // xterm's modifyOtherKeys form of the same
    let ev = only("\x1b[27;5;57414~");
    assert_eq!((ev.key, ev.ctrl), (Key::Enter, true));
    // its neighbour on the protocol's list is still not ours
    assert_eq!(keys("\x1b[57427u\x1b[57398u"), []);
}

// ---- mouse reports

fn mouse(bytes: &str) -> Vec<MouseEvent> {
    drain(&mut parser(bytes.as_bytes())).1
}

fn at(x: i32, y: i32, button: i32, kind: MouseKind) -> MouseEvent {
    MouseEvent { x, y, button, kind, px: x, py: y, shift: false, ctrl: false, alt: false }
}

#[test]
fn sgr_press_and_release_are_zero_based() {
    let events = mouse("\x1b[<0;15;7M\x1b[<0;15;7m");
    assert_eq!(events, [at(14, 6, 0, MouseKind::Press), at(14, 6, 0, MouseKind::Release)]);
}

#[test]
fn extra_buttons_keep_their_number() {
    // 128 is button 8 (back), 129 is 9 (forward), +32 a drag holding it, +8 Alt
    let events = mouse("\x1b[<128;2;2M\x1b[<129;2;2M\x1b[<160;3;2M\x1b[<128;3;2m\x1b[<136;2;2M");
    let got: Vec<_> = events.iter().map(|e| (e.button, e.kind, e.alt)).collect();
    assert_eq!(
        got,
        [
            (8, MouseKind::Press, false),
            (9, MouseKind::Press, false),
            (8, MouseKind::Motion, false),
            (8, MouseKind::Release, false),
            (8, MouseKind::Press, true),
        ]
    );
}

#[test]
fn the_motion_bit_is_read() {
    assert_eq!(mouse("\x1b[<35;3;4M"), [at(2, 3, 3, MouseKind::Motion)]);
}

#[test]
fn mouse_and_keys_interleave() {
    let (keys, mouse) = drain(&mut parser(b"a\x1b[<0;2;2Mb\x1b[C"));
    assert_eq!(mouse, [at(1, 1, 0, MouseKind::Press)]);
    assert_eq!(keys, [KeyEvent::of_char('a'), KeyEvent::of_char('b'), KeyEvent::of(Key::Right)]);
}

#[test]
fn wheel_directions() {
    let events = mouse("\x1b[<64;5;5M\x1b[<65;9;9M");
    assert_eq!(events, [at(4, 4, 0, MouseKind::WheelUp), at(8, 8, 0, MouseKind::WheelDown)]);
}

#[test]
fn a_broken_paste_reads_the_same_whichever_way_it_is_decoded() {
    for text in ["plain words ".repeat(200), "räksmörgås 终端 ".repeat(200)] {
        let mut bytes = text.into_bytes();
        bytes.extend_from_slice(b"\xff\xc3 end");
        let mut p = KeyParser::new();
        p.feed(&[b"\x1b[200~", &bytes[..], b"\x1b[201~"].concat(), 0);
        assert_eq!(p.read_paste(), Some(String::from_utf8_lossy(&bytes).into_owned()));
    }
}
