//! The highlighting of a text that changes, line by line: what an editor keeps. Lines are
//! read on demand, from the first not yet known, so a screen near the top costs a screen's
//! worth, and the rest can be done a few milliseconds at a time between frames. An edit marks
//! only the lines it touched; reading stops as soon as a line ends in the same state as before,
//! so typing re-reads one line, not the rest of the file.
//!
//! The text stays the caller's: each call that reads takes a function from a line's number to
//! its text.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::highlight::{START, Token, tokenize_any_length};
use super::language::Language;

/// A state not yet known.
const UNKNOWN: i32 = i32::MIN;

/// How many lines above what [`SyntaxLines::ensure`] was asked for keep their tokens as they are
/// made: a screen and more.
const KEEP_BEHIND: usize = 256;

/// How far below what is done [`SyntaxLines::ensure_window`] starts to guess, unless told.
pub const REACH: usize = 5000;

#[derive(Clone)]
struct Line {
    /// None: not kept, made again from the state above the line when asked for.
    tokens: Option<Vec<Token>>,
    /// The block state the line ends in.
    after: i32,
}

const UNREAD: Line = Line { tokens: None, after: UNKNOWN };

/// Like Vim's `synmaxcol`, a line longer than `max_columns` is read up to there and plain after
/// it, so one minified line cannot stall a frame.
///
/// A big file: [`ensure_window`](Self::ensure_window) reads a screen far below what is done at
/// once (from a guess a few hundred lines above it, as Vim's `syntax sync` does), and
/// [`precompute`](Self::precompute) reads a copy of the whole text off the frame thread, for
/// [`adopt`](Self::adopt) to take in up to the first line edited since the copy.
///
/// Only lines asked for keep their tokens. The pass in slices ([`advance`](Self::advance)) and
/// precomputing keep each line's end state: a million-line file holds tokens for what was shown,
/// not for every line.
pub struct SyntaxLines {
    language: Option<Arc<Language>>,
    lines: Vec<Line>,
    /// Lines before this are right.
    valid: usize,
    /// Lines before this were read once; past `valid` they may be stale.
    known: usize,
    /// The last line an edit touched: no early stop before it.
    dirty_end: Option<usize>,
    /// Lines far ahead of `valid`, read from a guessed state.
    guessed: HashMap<usize, Vec<Token>>,
    scratch: Vec<Token>,
    /// UTF-16 units of a line that are highlighted.
    pub max_columns: usize,
    /// How far above a window [`ensure_window`](Self::ensure_window) starts its guess.
    pub sync_lines: usize,
}

/// The states of every line of a text, made off the frame thread.
pub struct Precomputed {
    states: Vec<i32>,
}

impl Precomputed {
    pub fn len(&self) -> usize {
        self.states.len()
    }

    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
    }
}

/// The first `max` UTF-16 units of a line, without half of a character.
fn clip(line: &str, max: usize) -> &str {
    if line.len() <= max {
        return line;
    }
    let mut units = 0;
    for (at, c) in line.char_indices() {
        units += c.len_utf16();
        if units > max {
            return &line[..at];
        }
    }
    line
}

impl SyntaxLines {
    /// `count` lines of a language; with none, every line is plain.
    pub fn new(language: Option<Arc<Language>>, count: usize) -> Self {
        let mut lines = Self {
            language,
            lines: Vec::new(),
            valid: 0,
            known: 0,
            dirty_end: None,
            guessed: HashMap::new(),
            scratch: Vec::new(),
            max_columns: 3000,
            sync_lines: 300,
        };
        lines.reset(count);
        lines
    }

    pub fn language(&self) -> Option<&Arc<Language>> {
        self.language.as_ref()
    }

    /// How many lines there are.
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// How many lines from the top are highlighted and right.
    pub fn valid(&self) -> usize {
        self.valid
    }

    /// Whether every line is highlighted.
    pub fn done(&self) -> bool {
        self.valid >= self.lines.len()
    }

    /// How many lines keep their tokens now: those shown or asked for.
    pub fn kept_lines(&self) -> usize {
        self.lines.iter().filter(|l| l.tokens.is_some()).count()
    }

    /// The tokens of a line, none when it is not highlighted yet (see [`ensure`](Self::ensure)).
    pub fn tokens<S: AsRef<str>>(
        &mut self,
        line: usize,
        mut text: impl FnMut(usize) -> S,
    ) -> &[Token] {
        if line >= self.valid {
            return self.guessed.get(&line).map_or(&[], Vec::as_slice);
        }
        if self.lines[line].tokens.is_none() {
            // read by a pass that kept only its state: made now, from the line above's
            let Some(language) = &self.language else { return &[] };
            let mut state = if line > 0 { self.lines[line - 1].after } else { START };
            let text = text(line);
            tokenize_any_length(
                clip(text.as_ref(), self.max_columns),
                0,
                language,
                &mut state,
                &mut self.scratch,
            );
            self.lines[line].tokens = Some(self.scratch.clone());
        }
        self.lines[line].tokens.as_deref().unwrap_or(&[])
    }

    /// Highlights the lines `first..end` about to be painted. Near what is done, as
    /// [`ensure`](Self::ensure); more than `reach` lines below it ([`REACH`]), the window is read
    /// from `sync_lines` above it starting outside any comment or string, which is right for
    /// nearly all code, and read again properly when the highlighting from the top reaches it.
    pub fn ensure_window<S: AsRef<str>>(
        &mut self,
        first: usize,
        end: usize,
        reach: usize,
        mut text: impl FnMut(usize) -> S,
    ) {
        let end = end.min(self.lines.len());
        if first.saturating_sub(self.valid) <= reach {
            self.ensure(end, text);
            return;
        }
        let Some(language) = &self.language else { return };
        if self.guessed.len() > 4096 {
            self.guessed.clear();
        }
        let from = self.valid.max(first.saturating_sub(self.sync_lines));
        let has = |i: usize| self.guessed.contains_key(&i);
        if has(first) && end.checked_sub(1).is_some_and(has) {
            return;
        }
        let mut state = START;
        for i in from..end {
            let text = text(i);
            tokenize_any_length(
                clip(text.as_ref(), self.max_columns),
                0,
                language,
                &mut state,
                &mut self.scratch,
            );
            // above the window only the state is needed
            if i >= first {
                let kept = self.guessed.entry(i).or_default();
                kept.clear();
                kept.extend_from_slice(&self.scratch);
            }
        }
    }

    /// Reads every line of a copy of the text on the calling thread: run it on a worker. None
    /// when cancelled.
    pub fn precompute<S: AsRef<str>>(
        language: &Language,
        count: usize,
        max_columns: usize,
        cancel: &AtomicBool,
        mut text: impl FnMut(usize) -> S,
    ) -> Option<Precomputed> {
        let mut states = Vec::with_capacity(count);
        let mut scratch = Vec::new();
        let mut state = START;
        for i in 0..count {
            if i % 1024 == 0 && cancel.load(Ordering::Relaxed) {
                return None;
            }
            let text = text(i);
            tokenize_any_length(
                clip(text.as_ref(), max_columns),
                0,
                language,
                &mut state,
                &mut scratch,
            );
            states.push(state);
        }
        Some(Precomputed { states })
    }

    /// Takes in precomputed highlighting for the lines above `unchanged_lines`: those not edited
    /// since the copy it was made from (the first line edited since, or the line count when
    /// nothing was).
    pub fn adopt(&mut self, done: &Precomputed, unchanged_lines: usize) {
        let n = unchanged_lines.min(done.len()).min(self.lines.len());
        if n <= self.valid {
            return;
        }
        for (line, &after) in self.lines.iter_mut().zip(&done.states[..n]) {
            *line = Line { tokens: None, after };
        }
        self.valid = n;
        // what was guessed or read past here came from other states: read it again
        self.known = n;
        self.dirty_end = None;
        self.guessed.retain(|&k, _| k >= n);
    }

    /// Forgets everything, for a text of `count` lines.
    pub fn reset(&mut self, count: usize) {
        self.lines.clear();
        self.lines.resize(count, UNREAD);
        self.valid = 0;
        self.known = 0;
        self.dirty_end = None;
        self.guessed.clear();
    }

    /// Forgets everything: a new language.
    pub fn set_language(&mut self, language: Option<Arc<Language>>, count: usize) {
        self.language = language;
        self.reset(count);
    }

    /// An edit: at line `line`, the `removed` lines after it were joined into it and `added` new
    /// ones follow it now (a newline typed: removed 0, added 1; a change inside one line: 0 and
    /// 0). Several edits are given one by one, in the order they were made.
    pub fn edit(&mut self, line: usize, removed: usize, added: usize) {
        self.guessed.clear();
        let last = self.lines.len().saturating_sub(1);
        let line = line.min(last);
        let removed = removed.min(last - line);
        // the state the edited stretch ended in: what its new last line is compared with
        let old_end = self.lines.get(line + removed).map_or(UNKNOWN, |l| l.after);
        if self.lines.is_empty() {
            self.lines.push(UNREAD);
        }
        // an edit inside one line keeps its tokens' memory, to be written over
        self.lines.splice(line + 1..line + 1 + removed, std::iter::repeat_n(UNREAD, added));
        if added > 0 {
            self.lines[line].after = UNKNOWN;
        }
        self.lines[line + added].after = old_end;
        // where a mark past the edited line stands now
        let moved = |mark: usize| (mark + added).saturating_sub(removed).max(line);
        if self.known > line {
            self.known = moved(self.known);
        }
        let dirty = self.dirty_end.map(|d| if d > line { moved(d) } else { d });
        self.dirty_end = Some(dirty.map_or(line + added, |d| d.max(line + added)));
        self.valid = self.valid.min(line);
    }

    /// Highlights every line before `lines` now: what is about to be painted. Lines above it that
    /// are not known yet are done too, since a line's colours depend on all before it.
    pub fn ensure<S: AsRef<str>>(&mut self, lines: usize, text: impl FnMut(usize) -> S) {
        let lines = lines.min(self.lines.len());
        self.run(lines, None, lines.saturating_sub(KEEP_BEHIND), text);
    }

    /// Highlights more lines for at most `budget`; true while lines are left.
    pub fn advance<S: AsRef<str>>(
        &mut self,
        budget: Duration,
        text: impl FnMut(usize) -> S,
    ) -> bool {
        if self.done() {
            return false;
        }
        self.run(self.lines.len(), Instant::now().checked_add(budget), usize::MAX, text);
        !self.done()
    }

    /// Lines from `keep_from` on keep their tokens; above it only a line that kept them already
    /// does (it was shown), the others only their state.
    fn run<S: AsRef<str>>(
        &mut self,
        until: usize,
        deadline: Option<Instant>,
        keep_from: usize,
        mut text: impl FnMut(usize) -> S,
    ) {
        let mut steps = 0;
        while self.valid < until {
            let i = self.valid;
            let mut state = if i > 0 { self.lines[i - 1].after } else { START };
            let line = &mut self.lines[i];
            if let Some(language) = &self.language {
                let before = line.after;
                let text = text(i);
                tokenize_any_length(
                    clip(text.as_ref(), self.max_columns),
                    0,
                    language,
                    &mut state,
                    &mut self.scratch,
                );
                if i >= keep_from || line.tokens.is_some() {
                    let kept = line.tokens.get_or_insert_default();
                    kept.clear();
                    kept.extend_from_slice(&self.scratch);
                }
                line.after = state;
                // the same state out as before the edit, past what the edit touched: the lines
                // after it read as they did, up to where they were known
                if self.dirty_end.is_none_or(|d| i >= d)
                    && before == state
                    && before != UNKNOWN
                    && self.known > i + 1
                {
                    self.valid = self.known;
                    self.dirty_end = None;
                    continue;
                }
            } else {
                *line = Line { tokens: Some(Vec::new()), after: START };
            }
            self.valid = i + 1;
            self.known = self.known.max(self.valid);
            if self.dirty_end.is_some_and(|d| self.valid > d) {
                self.dirty_end = None;
            }
            steps += 1;
            if steps % 64 == 0 && deadline.is_some_and(|d| Instant::now() >= d) {
                break;
            }
        }
        // stopped short of what was known: the line it stopped at may have been read from an
        // older state, so a later early stop must not come before it
        if self.valid < self.known {
            self.dirty_end = Some(self.dirty_end.map_or(self.valid, |d| d.max(self.valid)));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::super::TokenKind::{Comment, Keyword, String as Text};
    use super::super::{for_name, highlight};
    use super::*;

    fn cs() -> Arc<Language> {
        for_name("cs").unwrap()
    }

    fn lines_of(count: usize) -> SyntaxLines {
        SyntaxLines::new(Some(cs()), count)
    }

    fn code(n: usize) -> Vec<String> {
        (0..n)
            .map(|i| if i % 10 == 0 { "// note".into() } else { format!("int x{i} = {i};") })
            .collect()
    }

    fn assert_same(doc: &[String], lines: &mut SyntaxLines) {
        lines.ensure(lines.len(), |i| &doc[i]);
        assert_eq!(lines.len(), doc.len());
        for (i, fresh) in highlight(doc, Some(&cs())).iter().enumerate() {
            assert_eq!(lines.tokens(i, |i| &doc[i]), fresh, "line {i}: {}", doc[i]);
        }
    }

    #[test]
    fn only_what_is_asked_is_read() {
        let doc = code(10_000);
        let reads = Cell::new(0);
        let mut lines = lines_of(doc.len());
        lines.ensure(50, |i| {
            reads.set(reads.get() + 1);
            &doc[i]
        });
        assert_eq!((reads.get(), lines.valid()), (50, 50));
        assert!(lines.tokens(60, |i| &doc[i]).is_empty());
        assert_eq!(lines.tokens(1, |i| &doc[i])[0].kind, Keyword);
    }

    #[test]
    fn advance_does_the_rest_in_slices() {
        let doc = code(5_000);
        let mut lines = lines_of(doc.len());
        // no time at all still moves on
        let mut slices = 0;
        while lines.advance(Duration::ZERO, |i| &doc[i]) {
            slices += 1;
        }
        assert_eq!(slices, 5_000 / 64);
        assert!(lines.done());
        assert!(!lines.advance(Duration::MAX, |i| &doc[i]));
        assert_same(&doc, &mut lines);
    }

    /// Edits, then counts the lines read to be right again.
    fn reads(lines: &mut SyntaxLines, doc: &[String]) -> usize {
        let count = Cell::new(0);
        lines.ensure(lines.len(), |i| {
            count.set(count.get() + 1);
            &doc[i]
        });
        count.get()
    }

    #[test]
    fn an_edit_does_not_reread_the_rest_of_the_file() {
        let mut doc = code(10_000);
        let mut lines = lines_of(doc.len());
        lines.ensure(lines.len(), |i| &doc[i]);

        doc[100] = "int changed = 1;".into();
        lines.edit(100, 0, 0);
        assert_eq!(reads(&mut lines, &doc), 1);
        assert_same(&doc, &mut lines);

        doc.insert(101, "int added = 2;".into());
        lines.edit(100, 0, 1);
        assert!(reads(&mut lines, &doc) <= 3);
        assert_same(&doc, &mut lines);

        doc.drain(200..203);
        doc[199] = "int joined = 3;".into();
        lines.edit(199, 3, 0);
        assert!(reads(&mut lines, &doc) <= 3);
        assert_same(&doc, &mut lines);
    }

    #[test]
    fn opening_a_comment_recolours_everything_after_until_it_closes() {
        let mut doc = code(300);
        let mut lines = lines_of(doc.len());
        lines.ensure(lines.len(), |i| &doc[i]);
        doc[5] = "/* open".into();
        lines.edit(5, 0, 0);
        assert_same(&doc, &mut lines);
        assert_eq!(
            lines.tokens(200, |i| &doc[i]).iter().map(|t| t.kind).collect::<Vec<_>>(),
            [Comment]
        );

        doc.insert(8, "*/".into());
        lines.edit(7, 0, 1);
        assert_same(&doc, &mut lines);
        assert_eq!(lines.tokens(200, |i| &doc[i])[0].kind, Keyword);
    }

    #[test]
    fn several_edits_before_the_next_paint_all_count() {
        let mut doc = code(2_000);
        let mut lines = lines_of(doc.len());
        lines.ensure(lines.len(), |i| &doc[i]);
        doc[1500] = "string s = \"x\";".into();
        lines.edit(1500, 0, 0);
        doc.insert(11, "/* a".into());
        doc.insert(12, "b */".into());
        lines.edit(10, 0, 2);
        doc.remove(0);
        lines.edit(0, 1, 0);
        doc[0] = "int first;".into();
        assert_same(&doc, &mut lines);
    }

    #[test]
    fn a_long_line_is_highlighted_up_to_max_columns() {
        let doc = [format!("int a = 1; {} int b;", "x".repeat(5000)), "int c;".into()];
        let mut lines = lines_of(2);
        lines.max_columns = 100;
        lines.ensure(2, |i| &doc[i]);
        assert!(lines.tokens(0, |i| &doc[i]).iter().all(|t| t.start + t.len <= 100));
        assert_eq!(lines.tokens(1, |i| &doc[i])[0].kind, Keyword);
    }

    /// A line of exactly `len` columns, a keyword at its start and one ending at its end.
    fn long(len: usize) -> String {
        format!("new{}new", " ".repeat(len - 6))
    }

    #[test]
    fn a_line_is_coloured_up_to_the_cut_however_long() {
        for (max, len) in
            [(3000, 2000), (3000, 2001), (3000, 3000), (3000, 3001), (5000, 4999), (5000, 6000)]
        {
            let doc = [long(len)];
            // where the last keyword starts, if the cut leaves it whole
            let want: &[usize] = if len <= max { &[0, len - 3] } else { &[0] };
            let starts = |tokens: &[Token]| {
                tokens.iter().filter(|t| t.kind == Keyword).map(|t| t.start).collect::<Vec<_>>()
            };
            let mut lines = lines_of(1);
            lines.max_columns = max;
            lines.ensure(1, |i| &doc[i]);
            assert_eq!(starts(lines.tokens(0, |i| &doc[i])), want, "{len} cut at {max}");

            // made again after a pass that kept only the state
            let never = AtomicBool::new(false);
            let done = SyntaxLines::precompute(&cs(), 1, max, &never, |i| &doc[i]).unwrap();
            let mut lines = lines_of(1);
            lines.max_columns = max;
            lines.adopt(&done, 1);
            assert_eq!(starts(lines.tokens(0, |i| &doc[i])), want, "{len} cut at {max}, adopted");

            let mut lines = lines_of(20);
            lines.max_columns = max;
            lines.ensure_window(10, 11, 0, |_| &doc[0]);
            assert_eq!(starts(lines.tokens(10, |_| &doc[0])), want, "{len} cut at {max}, window");
        }
    }

    #[test]
    fn a_comment_opened_in_a_long_line_carries_to_the_next() {
        let doc = [format!("{} /* open", long(2500)), "int x;".into()];
        let never = AtomicBool::new(false);
        let done = SyntaxLines::precompute(&cs(), 2, 3000, &never, |i| &doc[i]).unwrap();
        let mut adopted = lines_of(2);
        adopted.adopt(&done, 2);
        let mut read = lines_of(2);
        read.ensure(2, |i| &doc[i]);
        let mut window = lines_of(2);
        window.ensure_window(1, 2, 0, |i| &doc[i]);
        for lines in [&mut adopted, &mut read, &mut window] {
            let tokens = lines.tokens(1, |i| &doc[i]);
            assert_eq!(tokens.iter().map(|t| t.kind).collect::<Vec<_>>(), [Comment]);
        }
    }

    #[test]
    fn the_cut_at_max_columns_takes_no_half_character() {
        assert_eq!(clip("ab😀", 3), "ab");
        assert_eq!(clip("ab😀", 4), "ab😀");
        assert_eq!(clip("ééé", 2), "éé");
    }

    #[test]
    fn no_language_gives_plain_lines() {
        let mut lines = SyntaxLines::new(None, 10);
        let unread = |_: usize| -> &str { unreachable!("plain lines are not read") };
        lines.ensure(10, unread);
        assert!(lines.tokens(3, unread).is_empty());
        assert!(lines.done());
    }

    #[test]
    fn random_edits_always_match_a_fresh_highlight() {
        const PIECES: [&str; 9] = [
            "int a = 1;",
            "/* open",
            "close */",
            "// note",
            "string s = \"x\";",
            "var r = \"\"\"",
            "\"\"\";",
            "}",
            "",
        ];
        for seed in 1..=8_u64 {
            let mut state = seed;
            let mut next = move |n: usize| {
                state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                (state >> 33) as usize % n
            };
            let mut doc: Vec<String> = (0..60).map(|_| PIECES[next(9)].into()).collect();
            let mut lines = lines_of(doc.len());
            for _ in 0..400 {
                for _ in 0..=next(3) {
                    let at = next(doc.len());
                    match next(3) {
                        0 => {
                            doc[at] = PIECES[next(9)].into();
                            lines.edit(at, 0, 0);
                        }
                        1 => {
                            let add = 1 + next(3);
                            let new: Vec<String> =
                                (0..add).map(|_| PIECES[next(9)].into()).collect();
                            doc.splice(at + 1..at + 1, new);
                            doc[at] = PIECES[next(9)].into();
                            lines.edit(at, 0, add);
                        }
                        _ => {
                            let remove = (1 + next(3)).min(doc.len() - 1 - at);
                            if remove > 0 {
                                doc.drain(at + 1..at + 1 + remove);
                                doc[at] = PIECES[next(9)].into();
                                lines.edit(at, remove, 0);
                            }
                        }
                    }
                }
                // paint a random screen, sometimes all of it
                if next(4) == 0 {
                    assert_same(&doc, &mut lines);
                } else {
                    let until = next(lines.len() + 1);
                    lines.ensure(until, |i| &doc[i]);
                }
            }
            assert_same(&doc, &mut lines);
        }
    }

    #[test]
    fn typing_inside_a_word_reuses_the_lines_memory() {
        let mut doc = code(100);
        let mut lines = lines_of(doc.len());
        lines.ensure(100, |i| &doc[i]);
        let before = lines.tokens(5, |i| &doc[i]).as_ptr();
        doc[5] = "int xy5 = 5;".into();
        lines.edit(5, 0, 0);
        lines.ensure(100, |i| &doc[i]);
        assert_eq!(lines.tokens(5, |i| &doc[i]).as_ptr(), before);
        assert_same(&doc, &mut lines);
    }

    #[test]
    fn the_pass_in_slices_keeps_only_states() {
        let mut doc: Vec<String> = (0..20_000)
            .map(|i| match i % 100 {
                0 => "/* open".into(),
                3 => "close */ int y;".into(),
                _ => format!("int x{i} = {i};"),
            })
            .collect();
        let mut lines = lines_of(doc.len());
        lines.ensure(40, |i| &doc[i]);
        while lines.advance(Duration::MAX, |i| &doc[i]) {}
        assert!((40..=40 + 256).contains(&lines.kept_lines()));
        let fresh = highlight(&doc, Some(&cs()));
        for i in [0, 1, 3, 4, 12_345, 15_001, 15_003, 19_999] {
            assert_eq!(lines.tokens(i, |i| &doc[i]), fresh[i], "line {i}");
        }
        assert!((40..=40 + 256 + 8).contains(&lines.kept_lines()));

        doc[15_000] = "int changed;".into();
        lines.edit(15_000, 0, 0);
        while lines.advance(Duration::MAX, |i| &doc[i]) {}
        let fresh = highlight(&doc, Some(&cs()));
        for i in [15_000, 15_001, 15_003] {
            assert_eq!(lines.tokens(i, |i| &doc[i]), fresh[i], "line {i} after the edit");
        }
    }

    fn texts(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("var x{i} = \"text {i}\"; // note")).collect()
    }

    fn has(
        lines: &mut SyntaxLines,
        doc: &[String],
        line: usize,
        kind: super::super::TokenKind,
    ) -> bool {
        lines.tokens(line, |i| &doc[i]).iter().any(|t| t.kind == kind)
    }

    #[test]
    fn a_window_far_below_is_read_without_everything_above() {
        let doc = texts(200_000);
        let reads = Cell::new(0);
        let mut lines = lines_of(doc.len());
        lines.ensure_window(150_000, 150_040, REACH, |i| {
            reads.set(reads.get() + 1);
            &doc[i]
        });
        assert!((40..=400).contains(&reads.get()));
        assert_eq!(lines.valid(), 0);
        assert!(has(&mut lines, &doc, 150_010, Keyword));
        assert!(has(&mut lines, &doc, 150_010, Text));
    }

    #[test]
    fn a_window_near_the_top_is_done_properly() {
        let doc = texts(1000);
        let mut lines = lines_of(doc.len());
        lines.ensure_window(100, 140, REACH, |i| &doc[i]);
        assert_eq!(lines.valid(), 140);
    }

    #[test]
    fn a_guess_gives_way_once_the_top_reaches_it() {
        let mut doc = texts(20_000);
        doc[0] = "/* a comment that".into();
        doc[19_999] = "ends here */".into();
        let mut lines = lines_of(doc.len());
        lines.ensure_window(10_000, 10_010, REACH, |i| &doc[i]);
        assert!(has(&mut lines, &doc, 10_005, Keyword));
        while lines.advance(Duration::MAX, |i| &doc[i]) {}
        assert!(lines.tokens(10_005, |i| &doc[i]).iter().all(|t| t.kind == Comment));
    }

    #[test]
    fn precomputed_states_are_adopted_above_the_first_edit_only() {
        let mut doc = texts(5000);
        let mut lines = lines_of(doc.len());
        let snapshot = doc.clone();
        let never = AtomicBool::new(false);
        let done =
            SyntaxLines::precompute(&cs(), snapshot.len(), 3000, &never, |i| &snapshot[i]).unwrap();
        doc[3000] = "/* opened".into();
        lines.edit(3000, 0, 0);
        lines.adopt(&done, 3000);
        assert_eq!(lines.valid(), 3000);
        lines.ensure(3002, |i| &doc[i]);
        assert!(lines.tokens(3001, |i| &doc[i]).iter().all(|t| t.kind == Comment));
        assert!(lines.kept_lines() < 300);
        assert!(has(&mut lines, &doc, 1500, Text));
    }

    #[test]
    fn lines_typed_into_an_empty_text_are_taken() {
        let doc = ["int a;", "int b;"];
        let mut lines = lines_of(0);
        lines.edit(0, 0, 1);
        lines.ensure(2, |i| doc[i]);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines.tokens(1, |i| doc[i])[0].kind, Keyword);
    }

    #[test]
    fn precompute_stops_when_cancelled() {
        let cancelled = AtomicBool::new(true);
        assert!(SyntaxLines::precompute(&cs(), 100_000, 3000, &cancelled, |_| "int x;").is_none());
    }
}
