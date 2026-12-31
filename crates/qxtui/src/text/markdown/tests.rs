use super::*;
use crate::render::width;

fn lines(markdown: &str, width: i32) -> Vec<String> {
    parse(markdown).layout(width).lines().iter().map(Line::text).collect()
}

#[test]
fn paragraphs_join_their_lines_and_wrap_at_words() {
    assert_eq!(lines("one two\nthree four five", 13), ["one two three", "four five"]);
    assert_eq!(lines("first\n\nsecond", 20), ["first", "", "second"]);
    assert_eq!(lines("hard  \nbreak", 20), ["hard", "break"]);
    assert_eq!(lines("a<br>b", 20), ["a", "b"]);
    // a word longer than the line is cut
    assert_eq!(lines("abcdefghij", 8), ["abcdefgh", "ij"]);
}

#[test]
fn headings_lists_quotes_and_rules_take_their_shapes() {
    let got = lines(
        "# Title\nSub\n---\n- one\n- a longer item that wraps\n  - nested\n1. first\n\
         - [x] done\n- [ ] todo\n\n> quoted text\n\n***",
        16,
    );
    assert_eq!(got[0], "Title");
    assert_eq!(got[2], "Sub");
    for want in [
        "• one",
        "• a longer item",
        "  that wraps",
        "  • nested",
        "1. first",
        "☑ done",
        "☐ todo",
        "│ quoted text",
    ] {
        assert!(got.iter().any(|l| l == want), "{want}: {got:?}");
    }
    assert_eq!(got.last(), Some(&"─".repeat(16)));
    assert!(got[4..11].iter().all(|l| !l.is_empty()), "no blank lines inside the list");
}

#[test]
fn inline_marks_are_dropped_and_escapes_and_entities_read() {
    let one = |markdown: &str| lines(markdown, 80).join("\n");
    assert_eq!(
        one("**bold** *italic* `code` ~~strike~~ [link](https://x.y)"),
        "bold italic code strike link"
    );
    assert_eq!(one("snake_case_name stays"), "snake_case_name stays");
    assert_eq!(one("2 * 3 * 4"), "2 * 3 * 4");
    assert_eq!(one("\\*not italic\\* &lt;tag&gt; &amp; &mdash;"), "*not italic* <tag> & —");
    assert_eq!(one("``a `tick` inside``"), "a `tick` inside");
    assert_eq!(one("![diagram](d.png)"), "🖼 diagram");
}

#[test]
fn tables_line_up_their_columns_and_give_way_when_narrow() {
    let table = "| name | size |\n|------|-----:|\n| a.cs | 12 |\n| longer.txt | 3 |";
    let wide = lines(table, 40);
    assert_eq!(wide[..3], ["name       │ size", "───────────┼─────", "a.cs       │   12"]);
    let narrow = lines(table, 12);
    assert!(narrow.iter().all(|l| width::of_text(l) <= 12), "{narrow:?}");
    assert!(narrow[3].contains('…'));
}

#[test]
fn natural_width_is_the_longest_unwrapped_line() {
    assert_eq!(parse("short\n\nhello world").natural_width(), 11);
    assert_eq!(parse("").natural_width(), 0);
    assert!(parse("").is_empty());
}

#[test]
fn a_link_is_found_under_its_columns() {
    let layout = parse("see [the docs](https://x.y) or https://z.w.").layout(80);
    assert_eq!(layout.link_at(0, 4), Some("https://x.y"));
    assert_eq!(layout.link_at(0, 0), None);
    assert_eq!(layout.link_at(0, 16), Some("https://z.w"));
    assert_eq!(layout.link_at(9, 0), None);
}

#[test]
fn a_heading_ending_in_a_hash_keeps_it() {
    assert_eq!(lines("## Notes on C#", 40), ["Notes on C#"]);
    assert_eq!(lines("## Closed ##", 40), ["Closed"]);
    assert_eq!(lines("### ###", 40), [""]);
}

#[test]
fn a_character_wider_than_a_code_line_does_not_hang_the_layout() {
    // a prepended mark and a wide character are one character as seen, three columns wide
    let got = lines("```\n\u{600}世x\n```", 4);
    assert_eq!(got.len(), 2, "{got:?}");
}

#[test]
fn a_text_nested_very_deeply_is_read() {
    let text = format!("{}x{}", "[".repeat(50_000), "](u)".repeat(50_000));
    assert!(!parse(&text).is_empty());
}

#[test]
fn code_left_plain_is_coloured_when_asked() {
    let text = "```\nfn main() {}\n\nlet x = 1;\n```\n```shell-session\n$ export A=1\n```\n```text\nfn main() {}\n```\n```\njust words\n```";
    let tokens = |document: &Document| {
        let code = |block: &Block| match block {
            Block::Code(lines) => lines.iter().flatten().any(|run| run.token != TokenKind::Text),
            _ => false,
        };
        document.blocks.iter().map(code).collect::<Vec<_>>()
    };
    let mut document = parse(text);
    assert_eq!(tokens(&document), [false; 4]);
    let width = document.natural_width();
    document.guess_code();
    assert_eq!(tokens(&document), [true, true, false, false]);
    assert_eq!(document.natural_width(), width);
}

/// A text put together from its lines alone, as a copy of it is.
fn together(markdown: &str, width: i32) -> String {
    let mut all = String::new();
    for (i, line) in parse(markdown).layout(width).lines().iter().enumerate() {
        match line.follows {
            Follows::Anew if i > 0 => all.push('\n'),
            Follows::Blank => all.push(' '),
            _ => {}
        }
        all.push_str(&line.text()[line.lead..]);
    }
    all
}

#[test]
fn the_lines_say_how_the_text_goes_on_whatever_the_width() {
    let markdown = "A first paragraph with a**bold**ly joined word.  \nIts second line.\n\n\
                    - an item that is long enough to wrap\n  - [x] nested and done\n\n\
                    > quoted words that go on and on\n\n\
                    ```\nlet several = \"words  in code\";\n\n    indented\n```\n\n\
                    averyveryverylongword 世界世界世界";
    let want = "A first paragraph with aboldly joined word.\nIts second line.\n\n\
                an item that is long enough to wrap\nnested and done\n\n\
                quoted words that go on and on\n\n\
                let several = \"words  in code\";\n\n    indented\n\n\
                averyveryverylongword 世界世界世界";
    for width in [8, 9, 10, 13, 17, 24, 40, 200] {
        assert_eq!(together(markdown, width), want, "at {width}");
    }
    // a marker alone on its line
    assert_eq!(together("- \n- b", 20), "\nb");
}
