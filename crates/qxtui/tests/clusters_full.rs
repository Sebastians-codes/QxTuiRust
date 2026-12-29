//! The table of characters of several code points once it is full. A test binary of its own:
//! the table is the program's, and nothing is taken out of it.

use qxtui::render::{CellBuffer, TextStyle};

/// What the first cells of a fresh row show: each one's text, nothing for a right half.
fn written(text: &str) -> (i32, Vec<String>) {
    let mut b = CellBuffer::new(8, 1);
    let columns = b.write_text(0, 0, text, TextStyle::default());
    let cells = b.cells().iter().take(columns as usize);
    let shown = cells.map(|cell| match cell.cluster() {
        Some(cluster) => cluster.to_owned(),
        None if cell.is_pad() => String::new(),
        None => cell.ch().to_string(),
    });
    (columns, shown.collect())
}

#[test]
fn a_full_table_leaves_the_base_character_alone_and_the_columns_as_they_were() {
    let known = "o\u{308}";
    assert_eq!(written(known), (1, vec![known.to_owned()]));
    for cp in (0x4E00..0x4E00 + 8191).map(|cp| char::from_u32(cp).unwrap()) {
        let text = format!("{cp}\u{301}");
        assert_eq!(written(&text).1[0], text);
    }
    for (text, columns, shown) in [
        ("e\u{301}x", 2, vec!["e", "x"]),
        // a narrow base of a wide character has a blank beside it
        ("❤\u{FE0F}x", 3, vec!["❤", " ", "x"]),
        ("👨\u{200D}👩x", 3, vec!["👨", "", "x"]),
        ("🇩🇪x", 3, vec!["🇩", " ", "x"]),
    ] {
        assert_eq!(written(text), (columns, shown.into_iter().map(str::to_owned).collect()));
    }
    // what is in it stays
    assert_eq!(written(known), (1, vec![known.to_owned()]));
}
