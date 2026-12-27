//! Fuzzy matching as fzf does it: the query's letters in order anywhere in the text, scored by
//! where they fall. A letter at the start of a word, after a path separator, at a camelCase
//! hump or right after the one before scores higher; a gap costs. The best alignment wins
//! ("ap" in "app/Paste" takes the two word starts, not the first a and p).
//!
//! Smart case: a query with a capital letter matches case exactly, else case is ignored.
//! Spaces split a query into terms that must all match, anywhere and in any order ("app cs"
//! finds "src/App/EdqApp.cs"). Nothing is allocated once warm.

use std::cell::RefCell;

use super::chars::{self, Class};
use super::find;

/// The most positions a match reports (letters past it still count for the score).
pub const MAX_POSITIONS: usize = 256;

const SCORE_MATCH: i32 = 16;
const GAP_START: i32 = -3;
const GAP_EXTENSION: i32 = -1;
const BONUS_BOUNDARY: i32 = SCORE_MATCH / 2; // after a non-word character
const BONUS_NON_WORD: i32 = SCORE_MATCH / 2; // the non-word character itself
const BONUS_CAMEL: i32 = BONUS_BOUNDARY + GAP_EXTENSION; // aB, a1
const BONUS_CONSECUTIVE: i32 = -(GAP_START + GAP_EXTENSION);
const BONUS_BOUNDARY_WHITE: i32 = BONUS_BOUNDARY + 2; // after a space
const BONUS_BOUNDARY_DELIMITER: i32 = BONUS_BOUNDARY + 1; // after / \ : ; , |
const FIRST_CHAR_MULTIPLIER: i32 = 2;
const MAX_CELLS: usize = 1 << 16; // the full alignment over a window this size, else greedy

/// Ordered: what comes after `Delimiter` is part of a word.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum CharClass {
    White,
    NonWord,
    Delimiter,
    Lower,
    Upper,
    Letter,
    Number,
}

/// What the text and the query are matched in: bytes when both are ASCII, else UTF-16 units,
/// which give an emoji the weight of two characters.
trait Unit: Copy + Eq + Into<u16> {
    fn lower(self) -> Self;

    /// The first unit that is `q`, or has it as its lower case when case is ignored.
    fn find(units: &[Self], q: Self, case_sensitive: bool) -> Option<usize>;
}

impl Unit for u8 {
    fn lower(self) -> Self {
        self.to_ascii_lowercase()
    }

    #[inline]
    fn find(units: &[u8], q: u8, case_sensitive: bool) -> Option<usize> {
        let other = if case_sensitive { q } else { q.to_ascii_uppercase() };
        find::either(units, q, other)
    }
}

impl Unit for u16 {
    #[inline]
    fn lower(self) -> Self {
        chars::to_lower(self)
    }

    fn find(units: &[u16], q: u16, case_sensitive: bool) -> Option<usize> {
        units.iter().position(|&t| t == q || (!case_sensitive && t.lower() == q))
    }
}

/// A cell of the alignment that takes its letter at its own place. Every other cell of a row
/// only carries the last take's score on, a gap further each time, so it need not be kept.
#[derive(Clone, Copy)]
struct Take {
    at: usize,
    score: i32,
    /// The letters taken side by side, up to this one.
    run: usize,
    /// The bonus of the place the run started.
    run_bonus: i32,
}

#[derive(Default)]
struct Table {
    /// Row after row, each in the text's order.
    takes: Vec<Take>,
    /// Where each row ends in `takes`.
    ends: Vec<usize>,
    back: Vec<usize>,
    /// The first place each letter of the term can take.
    earliest: Vec<usize>,
}

#[derive(Default)]
struct Scratch {
    table: Table,
    term: Vec<u8>,
    wide_term: Vec<u16>,
    wide: Vec<u16>,
    /// The byte where the character of each unit of `wide` starts.
    starts: Vec<usize>,
}

thread_local! {
    static SCRATCH: RefCell<Scratch> = RefCell::default();
}

/// The score of `text` for `query`, `None` when it doesn't match. An empty query matches
/// everything with 0.
pub fn score(text: &str, query: &str) -> Option<i32> {
    score_into(text, query, &mut []).map(|(score, _)| score)
}

/// Whether every letter of the query is in the text, in order (per term).
pub fn is_match(text: &str, query: &str) -> bool {
    score(text, query).is_some()
}

/// The score, and in `positions` the byte offsets of the matched characters, ascending: as
/// many as fit, which is the count returned with it.
pub fn score_into(text: &str, query: &str, positions: &mut [usize]) -> Option<(i32, usize)> {
    let plain_query = query.is_ascii();
    let case_sensitive = if plain_query {
        query.bytes().any(|b| b.is_ascii_uppercase())
    } else {
        query.encode_utf16().any(|u| chars::class(u) == Class::Upper)
    };
    SCRATCH.with_borrow_mut(|s| {
        let ascii = plain_query && text.is_ascii();
        // most rows do not match: see that before the text is rewritten as UTF-16
        if !ascii && !has_plain_letters(text.as_bytes(), query, case_sensitive) {
            return None;
        }
        if !ascii {
            s.wide.clear();
            s.starts.clear();
        }
        if !ascii && positions.is_empty() {
            // nobody asks where: no places to keep
            s.wide.reserve(text.len());
            for c in text.chars() {
                match u16::try_from(u32::from(c)) {
                    Ok(unit) => s.wide.push(unit),
                    Err(_) => s.wide.extend_from_slice(c.encode_utf16(&mut [0; 2])),
                }
            }
        } else if !ascii {
            for (at, c) in text.char_indices() {
                for &unit in c.encode_utf16(&mut [0; 2]).iter() {
                    s.wide.push(unit);
                    s.starts.push(at);
                }
            }
        }

        let (mut total, mut count) = (0i32, 0);
        let mut any = false;
        for term in query.split(' ').filter(|t| !t.is_empty()) {
            any = true;
            let room = positions.len() - count;
            let out = &mut positions[count..];
            let (score, found) = if ascii {
                s.term.clear();
                s.term.extend(term.bytes().map(|b| if case_sensitive { b } else { b.lower() }));
                let out = &mut out[..room.min(s.term.len())];
                match_term(&mut s.table, text.as_bytes(), &s.term, case_sensitive, out)?
            } else {
                s.wide_term.clear();
                let units = term.encode_utf16();
                s.wide_term.extend(units.map(|u| if case_sensitive { u } else { u.lower() }));
                let out = &mut out[..room.min(s.wide_term.len())];
                match_term(&mut s.table, &s.wide, &s.wide_term, case_sensitive, out)?
            };
            // a wide gap can cost more than the letters earn: still a match, never a debt
            total = total.saturating_add(score.max(0));
            count += found;
        }
        if !any {
            return Some((0, 0));
        }

        if !ascii {
            for p in &mut positions[..count] {
                *p = s.starts[*p];
            }
        }
        // terms may share letters, and both halves of an emoji are one place
        positions[..count].sort_unstable();
        let mut kept = count.min(1);
        for r in 1..count {
            if positions[r] != positions[kept - 1] {
                positions[kept] = positions[r];
                kept += 1;
            }
        }
        Some((total, kept))
    })
}

/// Whether each term's ASCII letters are in the text in order, which a match needs. The Kelvin
/// sign is a `k` in lower case, so a `k` is not looked for when case is ignored.
fn has_plain_letters(text: &[u8], query: &str, case_sensitive: bool) -> bool {
    query.split(' ').all(|term| {
        let mut rest = text;
        let mut wanted = term.bytes().filter(|&b| b.is_ascii() && (case_sensitive || b != b'k'));
        wanted.all(|q| {
            let other = if case_sensitive { q } else { q.to_ascii_uppercase() };
            find::either(rest, q, other).map(|i| rest = &rest[i + 1..]).is_some()
        })
    })
}

/// Whether the text's unit at `i` is the term's at `j`. Half an emoji only counts beside its
/// other half, or a query's emoji would be found in two others that share its halves.
#[inline(always)]
fn eq<U: Unit>(text: &[U], i: usize, term: &[U], j: usize, case_sensitive: bool) -> bool {
    let (t, q) = (text[i], term[j]);
    if !(t == q || (!case_sensitive && t.lower() == q)) {
        return false;
    }
    match q.into() {
        0xD800..0xDC00 => text.get(i + 1) == term.get(j + 1),
        0xDC00..0xE000 => i > 0 && j > 0 && text[i - 1] == term[j - 1],
        _ => true,
    }
}

#[inline]
fn class_of<U: Unit>(unit: U) -> CharClass {
    let unit = unit.into();
    match u8::try_from(unit) {
        Ok(b @ ..0x80) => match b {
            b'a'..=b'z' => CharClass::Lower,
            b'A'..=b'Z' => CharClass::Upper,
            b'0'..=b'9' => CharClass::Number,
            b' ' | b'\t' | b'\n' | b'\r' => CharClass::White,
            b'/' | b'\\' | b':' | b';' | b',' | b'|' => CharClass::Delimiter,
            _ => CharClass::NonWord,
        },
        _ => match chars::class(unit) {
            Class::Lower => CharClass::Lower,
            Class::Upper => CharClass::Upper,
            Class::Digit => CharClass::Number,
            Class::Letter => CharClass::Letter,
            Class::Space => CharClass::White,
            Class::Other => CharClass::NonWord,
        },
    }
}

fn bonus_for(prev: CharClass, class: CharClass) -> i32 {
    if class > CharClass::Delimiter {
        match prev {
            CharClass::White => return BONUS_BOUNDARY_WHITE,
            CharClass::Delimiter => return BONUS_BOUNDARY_DELIMITER,
            CharClass::NonWord => return BONUS_BOUNDARY,
            _ => {}
        }
    }
    if (prev == CharClass::Lower && class == CharClass::Upper)
        || (prev != CharClass::Number && class == CharClass::Number)
    {
        return BONUS_CAMEL;
    }
    match class {
        CharClass::NonWord | CharClass::Delimiter => BONUS_NON_WORD,
        CharClass::White => BONUS_BOUNDARY_WHITE,
        _ => 0,
    }
}

/// The class before the text's unit `i`: its start counts as one after a separator.
fn class_before<U: Unit>(text: &[U], i: usize) -> CharClass {
    if i == 0 { CharClass::Delimiter } else { class_of(text[i - 1]) }
}

/// One term's score and the number of its places put in `positions`, as units of `text`.
fn match_term<U: Unit>(
    table: &mut Table,
    text: &[U],
    term: &[U],
    case_sensitive: bool,
    positions: &mut [usize],
) -> Option<(i32, usize)> {
    let m = term.len();
    // the window: from the first letter's first place to the last letter's last place
    table.earliest.clear();
    let mut from = 0;
    for (j, &q) in term.iter().enumerate() {
        loop {
            let i = from + U::find(&text[from..], q, case_sensitive)?;
            from = i + 1;
            // half an emoji may be the wrong one's
            if eq(text, i, term, j, case_sensitive) {
                table.earliest.push(i);
                break;
            }
        }
    }
    let first = table.earliest[0];
    let last = (first..text.len())
        .rev()
        .find(|&i| eq(text, i, term, m - 1, case_sensitive))
        .unwrap_or(text.len() - 1);

    let n = last - first + 1;
    if n.saturating_mul(m) <= MAX_CELLS {
        Some(align(table, text, term, first, n, case_sensitive, positions))
    } else {
        Some(greedy(text, term, first, case_sensitive, positions))
    }
}

/// The score of the gap from a take to `i` places after it.
fn carried(score: i32, i: usize) -> i32 {
    score + GAP_START + (i as i32 - 1) * GAP_EXTENSION
}

fn bonus_at<U: Unit>(text: &[U], i: usize) -> i32 {
    bonus_for(class_before(text, i), class_of(text[i]))
}

/// The best alignment (fzf's v2): the best score of the term's first j+1 letters placed in the
/// window's first characters, letter j at the last of them or before. Only the places where
/// that letter stands are looked at.
fn align<U: Unit>(
    table: &mut Table,
    text: &[U],
    term: &[U],
    first: usize,
    n: usize,
    case_sensitive: bool,
    positions: &mut [usize],
) -> (i32, usize) {
    let Table { takes, ends, back, earliest } = table;
    let window = &text[..first + n];
    takes.clear();
    ends.clear();

    // the row above's takes: `above..row`
    let mut above = 0;
    for (j, &place) in earliest.iter().enumerate() {
        let row = takes.len();
        let mut up = above;
        let mut last: Option<(usize, i32)> = None;
        let mut i = place;
        loop {
            // half an emoji may be the wrong one's
            if eq(text, i, term, j, case_sensitive) {
                let mut take = Take { at: i, score: SCORE_MATCH, run: 1, run_bonus: 0 };
                let own = bonus_at(text, i);
                if j == 0 {
                    take.score += own * FIRST_CHAR_MULTIPLIER;
                    take.run_bonus = own;
                } else {
                    // past the first place of the letter before, so there is a take up there
                    while up + 1 < row && takes[up + 1].at < i {
                        up += 1;
                    }
                    let Take { at, score, run, run_bonus } = takes[up];
                    let mut b = own;
                    take.run_bonus = own;
                    if at + 1 == i {
                        take.run = run + 1;
                        // a run keeps the bonus of the place it started, unless this is a
                        // better start
                        if b >= BONUS_BOUNDARY && b > run_bonus {
                            take.run = 1;
                        } else {
                            b = b.max(BONUS_CONSECUTIVE.max(run_bonus));
                            take.run_bonus = run_bonus;
                        }
                        take.score += score + b;
                    } else {
                        take.score += carried(score, i - 1 - at) + b;
                    }
                }
                if last.is_none_or(|(at, score)| take.score >= carried(score, i - at)) {
                    takes.push(take);
                    last = Some((i, take.score));
                }
            }
            match U::find(&window[i + 1..], term[j], case_sensitive) {
                Some(more) => i += 1 + more,
                None => break,
            }
        }
        above = row;
        ends.push(takes.len());
    }

    // the last row's first place with its best score
    let mut best = takes[above];
    for &take in &takes[above + 1..] {
        if take.score > best.score {
            best = take;
        }
    }
    if positions.is_empty() {
        return (best.score, 0);
    }
    // walk back: each letter at the last take before the one after it
    let m = term.len();
    back.clear();
    back.resize(m, 0);
    back[m - 1] = best.at;
    for j in (0..m - 1).rev() {
        let from = if j == 0 { 0 } else { ends[j - 1] };
        let row = &takes[from..ends[j]];
        back[j] = row[row.partition_point(|take| take.at < back[j + 1]) - 1].at;
    }
    let found = m.min(positions.len());
    positions[..found].copy_from_slice(&back[..found]);
    (best.score, found)
}

/// Too big for the full table: the first places forward, then the tightest start backward.
fn greedy<U: Unit>(
    text: &[U],
    term: &[U],
    first: usize,
    case_sensitive: bool,
    positions: &mut [usize],
) -> (i32, usize) {
    let m = term.len();
    let (mut j, mut end) = (0, first);
    for i in first..text.len() {
        if j == m {
            break;
        }
        if eq(text, i, term, j, case_sensitive) {
            j += 1;
            end = i;
        }
    }
    let (mut left, mut start) = (m, end);
    for i in (0..=end).rev() {
        if left == 0 {
            break;
        }
        if eq(text, i, term, left - 1, case_sensitive) {
            left -= 1;
            start = i;
        }
    }

    let (mut score, mut run, mut run_bonus) = (0i32, 0, 0);
    let (mut in_gap, mut found, mut j) = (false, 0, 0);
    for i in start..=end {
        if j < m && eq(text, i, term, j, case_sensitive) {
            let mut b = bonus_for(class_before(text, i), class_of(text[i]));
            if run == 0 || (b >= BONUS_BOUNDARY && b > run_bonus) {
                run_bonus = b;
            } else {
                b = b.max(BONUS_CONSECUTIVE.max(run_bonus));
            }
            score = score
                .wrapping_add(SCORE_MATCH + if j == 0 { b * FIRST_CHAR_MULTIPLIER } else { b });
            if let Some(slot) = positions.get_mut(found) {
                *slot = i;
                found += 1;
            }
            run += 1;
            j += 1;
            in_gap = false;
        } else {
            score = score.wrapping_add(if in_gap { GAP_EXTENSION } else { GAP_START });
            in_gap = true;
            run = 0;
        }
    }
    (score, found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hits(text: &str, query: &str) -> Vec<usize> {
        let mut at = [0; MAX_POSITIONS];
        let (_, n) = score_into(text, query, &mut at).expect("a match");
        at[..n].to_vec()
    }

    // what has_plain_letters takes for granted
    #[test]
    fn no_letter_outside_ascii_but_the_kelvin_sign_is_ascii_in_lower_case() {
        let mut odd = (0x80..=u16::MAX).filter(|&u| u.lower() < 0x80).map(Unit::lower);
        assert!(odd.all(|u: u16| u == u16::from(b'k')));
        assert_eq!(is_match("5 \u{212a}", "k"), 0x212a_u16.lower() == u16::from(b'k'));
    }

    #[test]
    fn the_querys_letters_must_come_in_order() {
        assert!(is_match("src/App/EdqApp.cs", "eapp"));
        assert!(!is_match("src/App/EdqApp.cs", "ppae"));
        assert!(!is_match("abc", "abcd"));
        assert_eq!(score("anything", ""), Some(0));
        assert_eq!(score("anything", "   "), Some(0));
    }

    #[test]
    fn a_capital_matches_exactly_lower_case_matches_either() {
        assert!(is_match("EdqApp", "edqapp"));
        assert!(is_match("EdqApp", "EA"));
        assert!(!is_match("edqapp", "EA"));
    }

    #[test]
    fn word_starts_beat_letters_in_the_middle() {
        // "fb" takes F of Foo and B of Bar, not the b in "foobar"
        assert_eq!(hits("Foo_Bar", "fb"), [0, 4]);
        assert!(score("foo_bar.cs", "fb") > score("afxbz.cs", "fb"));
        assert!(score("src/Finder.cs", "finder") > score("src/fixinder.cs", "finder"));
    }

    #[test]
    fn the_best_alignment_wins_not_the_first_letters_found() {
        // greedy would take the a and p of "xapp"; the best takes "Ap" after the slash
        assert_eq!(hits("xapp/AppPaste", "ap"), [5, 6]);
        assert_eq!(hits("src/Ui/Finder.cs", "finder"), [7, 8, 9, 10, 11, 12]);
    }

    #[test]
    fn a_run_of_letters_beats_the_same_letters_spread_out() {
        assert!(score("main.cs", "main") > score("m_a_i_n.cs", "main"));
        assert!(score("README.md", "read") > score("reload_dialog.md", "read"));
    }

    #[test]
    fn spaces_split_the_query_into_terms_that_all_match_in_any_order() {
        assert!(is_match("src/App/EdqApp.cs", "cs app"));
        assert!(!is_match("src/App/EdqApp.cs", "cs zzz"));
        let got = hits("src/App/EdqApp.cs", "cs src");
        assert!(got.is_sorted_by(|a, b| a < b), "ascending, once each: {got:?}");
        assert!(got.contains(&0));
    }

    #[test]
    fn a_very_long_text_still_matches() {
        let text = "x".repeat(200_000) + "needle" + &"y".repeat(50_000);
        assert_eq!(hits(&text, "needle")[0], 200_000);
    }

    #[test]
    fn letters_far_apart_still_match() {
        let text = format!("a{}b", "x".repeat(100));
        assert_eq!(score(&text, "ab"), Some(0));
        assert_eq!(hits(&text, "ab"), [0, 101]);
        assert_eq!(score(&text, "ab a"), score(&text, "a"));
        // past the full table too
        assert!(is_match(&format!("a{}b", "x".repeat(100_000)), "ab"));
    }

    #[test]
    fn positions_are_bytes_and_an_emoji_is_one_place() {
        assert_eq!(hits("å/😀b", "å😀b"), [0, 3, 7]);
    }

    #[test]
    fn an_emoji_is_not_found_in_the_halves_of_two_others() {
        // U+1F600 is D83D DE00: the first here gives D83D, the second DE00
        assert!(!is_match("\u{1F601}\u{1F200}", "\u{1F600}"));
        assert!(is_match("\u{1F601}\u{1F600}", "\u{1F600}"));
    }
}
