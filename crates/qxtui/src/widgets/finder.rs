//! A fuzzy finder: a query line, a list that narrows as it is typed with the matched letters
//! lit, and a preview of the row under the cursor beside it.

use crate::Point;
use crate::render::split::{MOST_PARTS, Split};
use crate::terminal::PointerShape;
use std::any::Any;
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::io::Write as _;
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use super::spinner::{FRAMES, ring};
use super::{card, extent};
use crate::anim::AnimId;
use crate::core::canvas::{Canvas, Part, PartState, TITLE};
use crate::core::jobs::{self, Cancel};
use crate::core::theme::{Theme, ThemeRole};
use crate::core::{App, Cx, Flags, Overlay, OverlayKind, Sender, View, Widget};
use crate::render::{Style, TextStyle, grapheme, text, width};
use crate::terminal::{Key, KeyEvent, MouseEvent, MouseKind};
use crate::text::{fuzzy, syntax};
use crate::{Color, Rect};

const SPIN_EVERY: Duration = Duration::from_millis(80);
const PREVIEWS_KEPT: usize = 32;

/// The keys of [`Widget::tick`].
const SPIN: u32 = 0;
const SEARCH: u32 = 1;

/// One row of a [`Finder`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FinderItem {
    /// What the query matches and the row shows.
    pub text: String,
    /// Quieter text after it (a folder, a kind, a line number).
    pub detail: Option<String>,
    /// A glyph before the text.
    pub icon: Option<String>,
    /// The icon's colour; `None` for the theme's dim one.
    pub icon_color: Option<Color>,
    /// Text before this byte is drawn dim: a path's folder before its name.
    pub emphasis_from: usize,
    /// What Tab puts in the query for this row, as a shell completes a path.
    pub completion: Option<String>,
    /// Byte ranges of the text to light up, for rows the finder does not match itself (a
    /// search's results: where it found its text).
    pub marks: Vec<Range<usize>>,
    /// The caller's own: what the row stands for.
    pub tag: u64,
}

impl FinderItem {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Self::default() }
    }
}

/// What a [`Finder`] shows beside its list for the row under the cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FinderPreview {
    pub text: String,
    /// A file's name or a language's; `None`: plain.
    pub language: Option<String>,
    /// A line of the text, from 0, to mark and bring into view.
    pub line: Option<usize>,
    /// On the marked line, the bytes to light up.
    pub column: usize,
    pub length: usize,
    /// The number of the text's first line: a window from the middle of a file.
    pub first_line_number: usize,
    /// Shown on the preview's border; `None`: the row's text.
    pub title: Option<String>,
}

impl FinderPreview {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            language: None,
            line: None,
            column: 0,
            length: 0,
            first_line_number: 1,
            title: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FinderEvent {
    /// Enter or a click on a row; the finder has closed.
    Picked { item: Arc<FinderItem>, query: String },
    /// The finder is gone without a pick: Esc, a press beside it, or closed from outside.
    Cancelled,
    /// The current row is another one: for a preview that changes the app itself.
    Selected(Option<Arc<FinderItem>>),
}

/// What any thread may hand an open finder, with [`Sender::to`].
#[derive(Clone, Debug)]
pub enum FinderFeed {
    /// More rows to match: an index still being built.
    Rows(Vec<FinderItem>),
    /// Shows a spinner: the rows are still being gathered.
    Loading(bool),
}

/// Where a search puts what it finds.
pub struct FinderSink<'a> {
    send: &'a dyn Fn(Vec<FinderItem>),
    cancel: &'a Cancel,
    room: usize,
}

impl FinderSink<'_> {
    /// Adds rows. False once the query has moved on or the finder is full: stop then.
    pub fn add(&mut self, rows: Vec<FinderItem>) -> bool {
        if self.cancel.is_cancelled() {
            return false;
        }
        self.room = self.room.saturating_sub(rows.len());
        (self.send)(rows);
        self.room > 0
    }

    /// Whether the query has moved on.
    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }
}

type Search = Arc<dyn Fn(&str, &mut FinderSink<'_>) -> Result<(), String> + Send + Sync>;
type SearchWhen = Box<dyn Fn(&str) -> bool>;
type Preview = Arc<dyn Fn(&FinderItem, &Cancel) -> Option<FinderPreview> + Send + Sync>;
type Row = Arc<FinderItem>;

/// What the finder's own jobs answer.
enum Answer {
    Ranked { generation: u64, rows: Vec<Row>, query: String, keep: Option<Row> },
    Found { generation: u64, rows: Vec<FinderItem> },
    Searched { generation: u64, failed: Option<String> },
    Previewed { row: Row, preview: Option<FinderPreview> },
}

/// The preview as it is painted.
#[derive(Default)]
struct Shown {
    preview: Option<Arc<FinderPreview>>,
    lines: Vec<String>,
    /// As far down as has been painted.
    tokens: Vec<Vec<syntax::Token>>,
    highlighter: Option<syntax::Highlighter>,
    top: usize,
}

/// A fuzzy finder, opened with [`Ui::open`](crate::core::Ui::open). Rows come either as a list
/// it matches itself ([`Finder::set_items`], [`FinderFeed::Rows`]; a long one is ranked on a
/// thread of its own), or from a [`Finder::search`] run for each query, streaming in.
///
/// Up/Down, Ctrl+K/J or Ctrl+P/N move, PageUp/PageDown by a page, Enter picks, Esc closes,
/// Shift+Up/Down scroll the preview, and the query is edited as a line.
pub struct Finder {
    /// On the box's top border.
    pub title: String,
    /// Before the query.
    pub prompt: String,
    /// Shown when nothing matches; a failed search puts its reason here.
    pub empty_text: String,
    /// The most rows of a search that are kept.
    pub max_results: usize,
    /// A search with a shorter query is not run, and shows nothing.
    pub min_search_length: usize,
    /// How long typing must pause before a search runs.
    pub search_delay: Duration,
    /// Up to this many rows are ranked at once, on the frame thread.
    pub rank_in_place_limit: usize,
    search: Option<Search>,
    search_when: Option<SearchWhen>,
    preview: Option<Preview>,

    /// Shared with the view while the query is empty, and with a ranking under way: a long
    /// list is not copied for either.
    items: Arc<Vec<Row>>,
    /// What the query shows, best first.
    view: Arc<Vec<Row>>,
    query: String,
    /// A byte of the query.
    caret: usize,
    cursor: usize,
    /// The first row in sight.
    top: usize,
    loading: bool,

    /// The query the rows were last ranked for, and over how many: a query that only grew
    /// narrows them.
    ranked_for: Option<String>,
    ranked_over: usize,
    ranking: u64,
    rank_job: Option<Cancel>,
    /// A ranking too long for the frame thread, to be started: the row to keep.
    rank_due: Option<Option<Row>>,
    filtering: bool,

    searches: u64,
    search_job: Option<Cancel>,
    search_timer: Option<AnimId>,
    search_due: bool,
    searching: bool,
    /// The view still holds the last query's rows.
    stale: bool,

    shown: Shown,
    preview_for: Option<Row>,
    preview_job: Option<Cancel>,
    /// The query changed and its rows are still to come: the old preview stays until they
    /// do, or the cursor is moved, so that typing does not ask for one per key.
    preview_waits: bool,
    previews: VecDeque<(Row, Option<Arc<FinderPreview>>)>,

    announced: Option<Option<Row>>,
    spin: Option<AnimId>,
    spin_frame: usize,
    picked: bool,
    /// On screen: rows may be fed to a finder that is hidden, and nothing of it runs then.
    mounted: bool,
    count: String,
    /// The query's line as last painted, from the widget's top left.
    field: Rect,
}

fn same(a: Option<&Row>, b: Option<&Row>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

/// The rows of `pool` the query matches: by score, then the shorter, then the earlier.
fn rank(
    pool: &[Row],
    query: &str,
    cancel: Option<&Cancel>,
    split: &Mutex<Split>,
) -> Option<Vec<Row>> {
    let shares: [Mutex<Vec<Found>>; MOST_PARTS] = std::array::from_fn(|_| Mutex::default());
    let cancelled = || cancel.is_some_and(Cancel::is_cancelled);
    let score = |part: usize, parts: usize| {
        let from = pool.len() * part / parts;
        let rows = &pool[from..pool.len() * (part + 1) / parts];
        let mut found = shares[part].lock().unwrap_or_else(PoisonError::into_inner);
        for (i, row) in rows.iter().enumerate() {
            if i % 1024 == 0 && cancelled() {
                return;
            }
            if let Some(score) = fuzzy::score(&row.text, query) {
                // as narrow as they go: a long list finds tens of thousands. No list in
                // memory has four billion rows, and a row that long only ties with another
                let length = u32::try_from(row.text.encode_utf16().count()).unwrap_or(u32::MAX);
                found.push((std::cmp::Reverse(score), length, (from + i) as u32));
            }
        }
        // sorted where it was found, so that joining them is all that is left
        found.sort_unstable();
    };
    Split::run_shared(split, pool.len(), MOST_PARTS, &score, &cancelled);
    if cancelled() {
        return None;
    }
    let mut shares = shares.map(|share| share.into_inner().unwrap_or_else(PoisonError::into_inner));
    let mut found = std::mem::take(&mut shares[0]);
    if shares.iter().any(|share| !share.is_empty()) {
        found.reserve_exact(shares.iter().map(Vec::len).sum());
        for share in shares {
            found.extend(share);
        }
        // no two are equal, and this sort joins sorted runs without sorting them again
        found.sort();
    }
    Some(found.into_iter().map(|(_, _, i)| pool[i as usize].clone()).collect())
}

/// A match: its score, its length and where it is in the rows looked through.
type Found = (std::cmp::Reverse<i32>, u32, u32);

/// The ranking of every finder: a unit is a row. The first guess is a short path's and query's
/// on a desktop processor of 2023.
static RANKING: Mutex<Split> = Mutex::new(Split::new(60_000));

/// The characters of `text` as cells hold them, each with the byte it starts at.
fn units(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let rest = text.get(at..).filter(|rest| !rest.is_empty())?;
        let from = at;
        at += width::unit(rest).0;
        Some((from, &text[from..at]))
    })
}

/// What a character counts for in a row or the query: its columns, or as the original has it,
/// its UTF-16 units.
fn measure(unit: &str, original: bool) -> i32 {
    if original { unit.encode_utf16().count() as i32 } else { width::of_text(unit) }
}

/// How far into `text` the byte `at` is, in what [`measure`] counts.
fn position(text: &str, at: usize, original: bool) -> i32 {
    let before = units(text).take_while(|&(i, _)| i < at);
    before.map(|(_, unit)| measure(unit, original)).sum()
}

/// `line` in `columns`, ending in "…" when cut, without allocating.
fn write_fit(canvas: &mut Canvas<'_>, x: i32, y: i32, columns: i32, line: &str, style: TextStyle) {
    let (kept, tail) = text::ellipsized(line, columns);
    canvas.text(x, y, kept, style);
    if !tail.is_empty() {
        canvas.text(x + width::of_text(kept), y, tail, style);
    }
}

impl Finder {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            prompt: "❯ ".to_owned(),
            empty_text: "nothing found".to_owned(),
            max_results: 20_000,
            min_search_length: 1,
            search_delay: Duration::from_millis(80),
            rank_in_place_limit: 8_000,
            search: None,
            search_when: None,
            preview: None,
            items: Arc::default(),
            view: Arc::default(),
            query: String::new(),
            caret: 0,
            cursor: 0,
            top: 0,
            loading: false,
            ranked_for: None,
            ranked_over: 0,
            ranking: 0,
            rank_job: None,
            rank_due: None,
            filtering: false,
            searches: 0,
            search_job: None,
            search_timer: None,
            search_due: false,
            searching: false,
            stale: false,
            shown: Shown::default(),
            preview_for: None,
            preview_job: None,
            preview_waits: false,
            previews: VecDeque::new(),
            announced: None,
            spin: None,
            spin_frame: 0,
            picked: false,
            mounted: false,
            count: String::new(),
            field: Rect::default(),
        }
    }

    /// Run for each query, on a thread of its own, after [`Finder::search_delay`] of no typing.
    /// The finder shows what it finds as it comes and does not match it.
    pub fn search(
        mut self,
        search: impl Fn(&str, &mut FinderSink<'_>) -> Result<(), String> + Send + Sync + 'static,
    ) -> Self {
        self.search = Some(Arc::new(search));
        self
    }

    /// Only the queries this accepts are searched; the others are matched against the list.
    pub fn search_when(mut self, when: impl Fn(&str) -> bool + 'static) -> Self {
        self.search_when = Some(Box::new(when));
        self
    }

    /// What to show beside the list for a row. Runs on a thread of its own: read files here.
    pub fn preview(
        mut self,
        preview: impl Fn(&FinderItem, &Cancel) -> Option<FinderPreview> + Send + Sync + 'static,
    ) -> Self {
        self.preview = Some(Arc::new(preview));
        self
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    /// The rows the query shows, best first.
    pub fn results(&self) -> &[Arc<FinderItem>] {
        &self.view
    }

    /// The row under the cursor.
    pub fn selected(&self) -> Option<&Arc<FinderItem>> {
        self.view.get(self.cursor)
    }

    pub fn current_preview(&self) -> Option<&FinderPreview> {
        self.shown.preview.as_deref()
    }

    /// Sets the query, as if typed.
    pub fn set_query(&mut self, query: impl Into<String>) {
        self.query = query.into();
        self.caret = self.query.len();
        self.query_changed();
    }

    /// The rows to match, in place of any given before.
    pub fn set_items(&mut self, items: Vec<FinderItem>) {
        self.items = Arc::new(items.into_iter().map(Arc::new).collect());
        self.ranked_for = None;
        self.refilter(false);
    }

    /// More rows to match. From another thread, send [`FinderFeed::Rows`].
    pub fn add_items(&mut self, items: Vec<FinderItem>) {
        Arc::make_mut(&mut self.items).extend(items.into_iter().map(Arc::new));
        self.refilter(true);
    }

    /// Shows a spinner: the rows are still being gathered.
    pub fn set_loading(&mut self, loading: bool) {
        self.loading = loading;
    }

    /// The query now goes to the search, not to the list.
    fn asks_search(&self) -> bool {
        self.search.is_some() && self.search_when.as_ref().is_none_or(|when| when(&self.query))
    }

    fn busy(&self) -> bool {
        self.loading || self.filtering || self.searching
    }

    fn query_changed(&mut self) {
        self.cursor = 0;
        self.top = 0;
        if self.asks_search() {
            self.cancel_ranking();
            // the rows shown will be the search's, not a narrowing of the list's
            self.ranked_for = None;
            self.search_due = true;
        } else {
            if self.search.is_some() {
                self.cancel_search();
            }
            self.refilter(false);
        }
        let searching =
            self.search_due && self.query.trim().chars().count() >= self.min_search_length;
        self.preview_waits = searching || self.rank_due.is_some();
    }

    fn cancel_ranking(&mut self) {
        self.ranking += 1;
        if let Some(job) = self.rank_job.take() {
            job.cancel();
        }
        self.rank_due = None;
        self.filtering = false;
    }

    fn cancel_search(&mut self) {
        self.searches += 1;
        if let Some(job) = self.search_job.take() {
            job.cancel();
        }
        self.search_due = false;
        self.searching = false;
        self.stale = false;
    }

    fn refilter(&mut self, keep_selection: bool) {
        if self.asks_search() {
            return;
        }
        let keep = if keep_selection { self.selected().cloned() } else { None };
        // a query that only grew narrows the rows the last one kept
        let narrow = self.ranked_over == self.items.len()
            && self
                .ranked_for
                .as_deref()
                .is_some_and(|last| !last.trim().is_empty() && self.query.starts_with(last));
        self.cancel_ranking();
        if self.query.trim().is_empty() {
            let all = Arc::clone(&self.items);
            self.apply(all, self.query.clone(), keep);
            return;
        }
        let pool = if narrow { &self.view } else { &self.items };
        if pool.len() <= self.rank_in_place_limit {
            let rows = rank(pool, &self.query, None, &RANKING).unwrap_or_default();
            self.apply(Arc::new(rows), self.query.clone(), keep);
        } else {
            self.filtering = true;
            self.rank_due = Some(keep);
        }
    }

    fn apply(&mut self, rows: Arc<Vec<Row>>, query: String, keep: Option<Row>) {
        self.filtering = false;
        self.preview_waits = false;
        self.view = rows;
        self.ranked_for = Some(query);
        self.ranked_over = self.items.len();
        // the first row equal to the kept one, as the original finds it: a list may hold
        // twins, and one with marks is only itself
        let at = keep.as_ref().and_then(|keep| {
            self.view
                .iter()
                .position(|row| Arc::ptr_eq(row, keep) || (keep.marks.is_empty() && row == keep))
        });
        self.cursor = match at {
            Some(at) => at,
            None if keep.is_none() => 0,
            None => self.cursor.min(self.view.len().saturating_sub(1)),
        };
    }

    /// Starts what only a `Cx` can: the jobs and timers that are due, and the spinner.
    fn start_due<A: App>(&mut self, cx: &mut Cx<'_, A, FinderEvent>)
    where
        A::Msg: Send,
    {
        if !self.mounted {
            return;
        }
        if let Some(keep) = self.rank_due.take() {
            let items = Arc::clone(&self.items);
            let (query, generation) = (self.query.clone(), self.ranking);
            self.rank_job = Some(cx.ui.spawn(move |cancel| {
                let rows = rank(&items, &query, Some(cancel), &RANKING).unwrap_or_default();
                Box::new(Answer::Ranked { generation, rows, query, keep })
            }));
        }
        if std::mem::take(&mut self.search_due) {
            self.start_search(cx);
        }
        if self.busy() && self.spin.is_none() {
            self.spin = Some(cx.ui.every(SPIN, SPIN_EVERY));
        } else if !self.busy()
            && let Some(spin) = self.spin.take()
        {
            cx.ui.cancel(spin);
        }
    }

    /// After a change: what is due, and the preview of the row now current. Asked for at once
    /// rather than at the frame's preparation, so that it is there a frame sooner.
    fn changed<A: App>(&mut self, cx: &mut Cx<'_, A, FinderEvent>)
    where
        A::Msg: Send,
    {
        self.start_due(cx);
        self.request_preview(cx);
    }

    fn start_search<A: App>(&mut self, cx: &mut Cx<'_, A, FinderEvent>)
    where
        A::Msg: Send,
    {
        self.cancel_search();
        if let Some(timer) = self.search_timer.take() {
            cx.ui.cancel(timer);
        }
        if self.query.trim().chars().count() < self.min_search_length {
            self.view = Arc::default();
            return;
        }
        self.stale = true;
        self.searching = true;
        if self.search_delay.is_zero() {
            self.run_search(cx);
        } else {
            self.search_timer = Some(cx.ui.after(SEARCH, self.search_delay));
        }
    }

    fn run_search<A: App>(&mut self, cx: &mut Cx<'_, A, FinderEvent>)
    where
        A::Msg: Send,
    {
        let Some(search) = self.search.clone() else { return };
        let (query, generation, room) = (self.query.clone(), self.searches, self.max_results);
        let (sender, me): (Sender<A>, _) = (cx.ui.sender(), cx.ui.me());
        self.search_job = Some(cx.ui.spawn(move |cancel| {
            let send = |rows| sender.to(me, Answer::Found { generation, rows });
            let mut sink = FinderSink { send: &send, cancel, room };
            // a search that panics is one that failed
            let failed = catch_unwind(AssertUnwindSafe(|| search(&query, &mut sink)))
                .unwrap_or_else(|panic| Err(jobs::message(&*panic)))
                .err();
            Box::new(Answer::Searched { generation, failed })
        }));
    }

    /// Asks for the preview of the current row, when that is another one.
    fn request_preview<A: App>(&mut self, cx: &mut Cx<'_, A, FinderEvent>)
    where
        A::Msg: Send,
    {
        let Some(preview) = self.preview.clone() else { return };
        if !self.mounted || self.preview_waits || same(self.selected(), self.preview_for.as_ref()) {
            return;
        }
        if let Some(job) = self.preview_job.take() {
            job.cancel();
        }
        self.preview_for = self.selected().cloned();
        let Some(row) = self.preview_for.clone() else {
            self.show_preview(None, cx);
            return;
        };
        if let Some((_, kept)) = self.previews.iter().find(|(r, _)| Arc::ptr_eq(r, &row)) {
            self.show_preview(kept.clone(), cx);
            return;
        }
        self.preview_job = Some(cx.ui.spawn(move |cancel| {
            // the reason takes the preview's place
            let preview = catch_unwind(AssertUnwindSafe(|| preview(&row, cancel)))
                .unwrap_or_else(|panic| Some(FinderPreview::new(jobs::message(&*panic))));
            Box::new(Answer::Previewed { row, preview })
        }));
    }

    fn show_preview<A: App>(
        &mut self,
        preview: Option<Arc<FinderPreview>>,
        cx: &mut Cx<'_, A, FinderEvent>,
    ) {
        let rows = self.preview_rows(cx);
        let shown = &mut self.shown;
        shown.lines.clear();
        shown.tokens.clear();
        shown.highlighter = None;
        shown.top = 0;
        if let Some(preview) = &preview {
            let text = preview.text.replace('\t', "    ");
            let lines = text.split('\n').map(|line| line.strip_suffix('\r').unwrap_or(line));
            shown.lines.extend(lines.map(str::to_owned));
            let language = preview.language.as_deref();
            let language =
                language.and_then(|l| syntax::for_path(l).or_else(|| syntax::for_name(l)));
            shown.highlighter = language.map(|l| syntax::Highlighter::new(Some(l)));
            shown.top = preview.line.map_or(0, |line| line.saturating_sub((rows / 3).max(1)));
        }
        shown.preview = preview;
        cx.ui.repaint();
    }

    fn box_in(&self, screen: Rect, at_top: bool) -> Rect {
        let w = (screen.w - 2)
            .min((screen.w.min(60)).max(screen.w * 17 / 20))
            .min(if self.preview.is_none() { 110 } else { 200 });
        let h = if at_top { screen.h } else { screen.h - 2 };
        let h = h.min(screen.h.min(12).max(screen.h * 4 / 5));
        let y = if at_top { 0 } else { ((screen.h - h) / 2).max(0) };
        Rect::new(screen.x + (screen.w - w) / 2, screen.y + y, w, h)
    }

    fn boxed<A: App>(&self, cx: &Cx<'_, A, FinderEvent>) -> Rect {
        let size = cx.ui.size();
        self.box_in(Rect::new(0, 0, size.w, size.h), cx.ui.overlay_settings().at_top)
    }

    /// Inside the border: the list on the left, and on the right the preview, when there is
    /// one and room for it.
    fn panes(&self, b: Rect) -> (Rect, Rect) {
        let inner = b.w - 2;
        if self.preview.is_none() || inner < 60 {
            return (Rect::new(b.x + 1, b.y + 1, inner, b.h - 2), Rect::default());
        }
        let list = (inner * 9 / 20).clamp(30, inner - 30);
        (
            Rect::new(b.x + 1, b.y + 1, list, b.h - 2),
            Rect::new(b.x + 2 + list, b.y + 1, inner - list - 1, b.h - 2),
        )
    }

    fn preview_rows<A: App>(&self, cx: &Cx<'_, A, FinderEvent>) -> usize {
        usize::try_from(self.boxed(cx).h - 2).unwrap_or(0).max(1)
    }

    fn scroll_preview<A: App>(&mut self, cx: &mut Cx<'_, A, FinderEvent>, by: isize) {
        let most = self.shown.lines.len().saturating_sub(self.preview_rows(cx) / 2);
        self.shown.top = self.shown.top.saturating_add_signed(by).min(most);
        cx.ui.repaint();
    }

    fn move_by(&mut self, by: isize) {
        if !self.view.is_empty() {
            self.cursor = self.cursor.saturating_add_signed(by).min(self.view.len() - 1);
            self.preview_waits = false;
        }
    }

    fn pick<A: App>(&mut self, cx: &mut Cx<'_, A, FinderEvent>) {
        let Some(item) = self.selected().cloned() else { return };
        self.picked = true;
        let me = cx.ui.me();
        cx.ui.emit(FinderEvent::Picked { item, query: self.query.clone() });
        cx.ui.close(me);
    }

    fn insert(&mut self, text: &str) {
        self.query.insert_str(self.caret, text);
        self.caret += text.len();
        self.query_changed();
    }

    /// Takes the query from `from` up to the caret out.
    fn delete_from(&mut self, from: usize) {
        if from < self.caret {
            self.query.replace_range(from..self.caret, "");
            self.caret = from;
            self.query_changed();
        }
    }

    fn before(&self, at: usize) -> usize {
        let mut start = 0;
        loop {
            let next = self.after(start);
            if next >= at || next == start {
                return start;
            }
            start = next;
        }
    }

    fn after(&self, at: usize) -> usize {
        match &self.query[at..] {
            "" => at,
            rest => at + grapheme::first(rest),
        }
    }

    fn word_start(&self) -> usize {
        let words = self.query[..self.caret].trim_end_matches(' ');
        words.rfind(' ').map_or(0, |space| space + 1)
    }

    fn word_end(&self) -> usize {
        let rest = &self.query[self.caret..];
        let word = rest.trim_start_matches(' ');
        let end = word.find(' ').unwrap_or(word.len());
        self.caret + (rest.len() - word.len()) + end
    }

    /// Pasted text joins the query, on one line.
    fn take_paste(&mut self, pasted: &str) {
        let mut line = String::new();
        for part in pasted.split(['\r', '\n', '\t']).filter(|part| !part.is_empty()) {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(part);
        }
        let line = line.trim();
        if !line.is_empty() {
            self.insert(line);
        }
    }

    fn handle<A: App>(&mut self, cx: &mut Cx<'_, A, FinderEvent>, key: &KeyEvent) {
        let ctrl = |letter: u8| {
            key.key == Key::Char
                && (key.ch == char::from(letter - b'a' + 1)
                    || key.ctrl && key.ch.to_ascii_lowercase() == char::from(letter))
        };
        let page = (self.boxed(cx).h - 4).max(1);
        let page = isize::try_from((page - 1).max(1)).unwrap_or(1);
        let half = isize::try_from((self.preview_rows(cx) / 2).max(1)).unwrap_or(1);
        let close = |cx: &mut Cx<'_, A, FinderEvent>| {
            let me = cx.ui.me();
            cx.ui.close(me);
        };
        match key.key {
            Key::Escape => close(cx),
            // Ctrl+J without the kitty protocol
            Key::Enter if key.ch == '\n' => self.move_by(1),
            Key::Enter => self.pick(cx),
            Key::Up if key.shift => self.scroll_preview(cx, -half),
            Key::Down if key.shift => self.scroll_preview(cx, half),
            Key::Tab if !key.shift => {
                if let Some(completion) = self.selected().and_then(|row| row.completion.clone()) {
                    self.set_query(completion);
                }
            }
            Key::Up => self.move_by(-1),
            Key::Down => self.move_by(1),
            Key::PageUp => self.move_by(-page),
            Key::PageDown => self.move_by(page),
            Key::Left if key.ctrl => self.caret = self.word_start(),
            Key::Left => self.caret = self.before(self.caret),
            Key::Right if key.ctrl => self.caret = self.word_end(),
            Key::Right => self.caret = self.after(self.caret),
            Key::Home => self.caret = 0,
            Key::End => self.caret = self.query.len(),
            Key::Backspace if key.ctrl || key.alt => self.delete_from(self.word_start()),
            Key::Backspace => self.delete_from(self.before(self.caret)),
            Key::Delete if self.caret < self.query.len() => {
                let end = self.after(self.caret);
                self.query.replace_range(self.caret..end, "");
                self.query_changed();
            }
            Key::Space if !key.ctrl && !key.alt => self.insert(" "),
            Key::Char if ctrl(b'k') || ctrl(b'p') => self.move_by(-1),
            Key::Char if ctrl(b'j') || ctrl(b'n') => self.move_by(1),
            Key::Char if ctrl(b'c') || ctrl(b'g') => close(cx),
            Key::Char if ctrl(b'a') => self.caret = 0,
            Key::Char if ctrl(b'e') => self.caret = self.query.len(),
            Key::Char if ctrl(b'w') => self.delete_from(self.word_start()),
            Key::Char if ctrl(b'u') => self.delete_from(0),
            Key::Char if ctrl(b'h') => self.delete_from(self.before(self.caret)),
            Key::Char if ctrl(b'v') => {
                if let Some(pasted) = cx.ui.read_clipboard() {
                    self.take_paste(&pasted);
                }
            }
            Key::Char if !key.ctrl && !key.alt && key.ch >= ' ' => {
                self.insert(key.ch.encode_utf8(&mut [0; 4]));
            }
            _ => {}
        }
    }

    fn paint_query(&self, canvas: &mut Canvas<'_>, list: Rect, y: i32, original: bool) {
        let (bg, accent) = (canvas.theme().panel_bg, canvas.theme().accent);
        let (text, dim) = (canvas.theme().text, canvas.color(ThemeRole::Dim));
        let state = PartState { focus: true, ..PartState::default() };
        canvas.part(Part::Field(bg), Rect::new(list.x, y, list.w, 1), state);
        let mut canvas = canvas.clipped(list);
        let count = i32::try_from(self.count.chars().count()).unwrap_or(0);
        let busy = if self.busy() { 2 } else { 0 };
        let prompt = extent(&self.prompt, original);
        let room = (list.w - 1 - prompt - (count + busy) - 1).max(4);
        let x = list.x + 1;
        canvas.text(x, y, &self.prompt, TextStyle { fg: accent, bg, bold: true });
        // the query from where the caret is in sight
        let caret = position(&self.query, self.caret, original);
        let from = (caret - room + 1).max(0);
        let (mut first, mut at) = (0, 0);
        for (_, unit) in units(&self.query) {
            if at >= from {
                break;
            }
            at += measure(unit, original);
            first += unit.len();
        }
        let (mut end, mut used) = (first, 0);
        for (_, unit) in units(&self.query[first..]) {
            used += measure(unit, original);
            if used > room {
                break;
            }
            end += unit.len();
        }
        let x = x + prompt;
        canvas.text(x, y, &self.query[first..end], TextStyle { fg: text, bg, bold: false });
        let under = match &self.query[self.caret..] {
            "" => " ",
            rest => &rest[..grapheme::first(rest)],
        };
        canvas.text(x + caret - at, y, under, TextStyle { fg: bg, bg: accent, bold: false });
        if self.busy() {
            let style = TextStyle { fg: accent, bg, bold: false };
            let x = list.right() - 1 - count - busy;
            let ring = ring(self.spin_frame, accent, bg);
            canvas.part(ring, Rect::new(x, y, 1, 1), PartState::default());
            canvas.text(x, y, FRAMES[self.spin_frame], style);
        }
        let style = TextStyle { fg: dim, bg, bold: false };
        canvas.text(list.right() - 1 - count, y, &self.count, style);
    }

    fn paint_list(&mut self, canvas: &mut Canvas<'_>, list: Rect, original: bool) {
        let theme = canvas.theme();
        let (bg, text, accent) = (theme.panel_bg, theme.text, theme.accent);
        let dim = canvas.color(ThemeRole::Dim);
        let faint = if original { theme.faint } else { theme.faint_ink() };
        let faint = canvas.raised_ink(faint);
        let y0 = list.y + 2;
        let rows = usize::try_from(list.bottom() - y0).unwrap_or(0);
        if rows == 0 {
            return;
        }
        let mut canvas = canvas.clipped(Rect::new(list.x, y0, list.w, list.bottom() - y0));
        let searching = self.asks_search();
        if self.view.is_empty() {
            if !self.busy() && (!self.query.is_empty() || !searching) {
                let style = TextStyle { fg: dim, bg, bold: false };
                write_fit(&mut canvas, list.x + 2, y0, list.w - 3, &self.empty_text, style);
            }
            return;
        }
        self.top = self.top.min(self.cursor).max((self.cursor + 1).saturating_sub(rows));
        self.top = self.top.min(self.view.len().saturating_sub(rows));

        // the last column is the scrollbar's when there is one
        let across = list.w - i32::from(self.view.len() > rows);
        canvas.scrolls(Rect::new(list.x, y0, across, rows as i32), self.top as i32);

        let mut hits = [0; fuzzy::MAX_POSITIONS];
        let matched = !searching && !self.query.trim().is_empty();
        for (row, item) in self.view.iter().enumerate().skip(self.top).take(rows) {
            let current = row == self.cursor;
            let y = y0 + (row - self.top) as i32;
            let colors = canvas.row_colors(current, text);
            let row_bg = colors.bg;
            // all of them, so that the current one fades into the next
            let state = PartState { current, focus: true, ..PartState::default() };
            canvas.part(Part::Row(row_bg), Rect::new(list.x, y, across, 1), state);
            // a filled row: the accent, and text that can be read on it
            let solid = current && !colors.bar;
            let fg = if solid { canvas.ink_on(row_bg) } else { colors.fg };
            let plain = TextStyle { fg, bg: row_bg, bold: false };
            if row_bg != bg {
                for x in list.x..list.right() {
                    canvas.text(x, y, " ", plain);
                }
            }
            if colors.bar {
                canvas.text(list.x, y, Theme::ROW_BAR_GLYPH, TextStyle { fg: accent, ..plain });
            }
            let mut x = list.x + 1;
            if let Some(icon) = &item.icon {
                let icon_fg = if solid { fg } else { item.icon_color.unwrap_or(dim) };
                x += canvas.text(x, y, icon, TextStyle { fg: icon_fg, ..plain }) + 1;
            }
            let found = match fuzzy::score_into(&item.text, &self.query, &mut hits) {
                Some((_, found)) if matched => found,
                _ => 0,
            };
            let detail = item.detail.as_deref().filter(|d| !d.is_empty());
            let detail_width = detail.map_or(0, |d| {
                extent(d, original).saturating_add(2).min(((list.right() - x) / 3).max(0))
            });
            let room = list.right() - 1 - x - detail_width;
            let look = RowLook {
                fg: if solid { fg } else { text },
                dim: if solid { fg } else { dim },
                hit: if solid { fg } else { accent },
                bg: row_bg,
                current,
                original,
            };
            let used = write_row(&mut canvas, x, y, room, item, &hits[..found], matched, &look);
            if let Some(detail) = detail
                && detail_width > 2
            {
                let at = x + used + 2;
                let fg = if solid { fg } else { faint };
                let style = TextStyle { fg, ..plain };
                write_fit(&mut canvas, at, y, list.right() - 1 - at, detail, style);
            }
        }

        // where in a long list
        if self.view.len() > rows {
            let (rows, len, top) = (rows as i64, self.view.len() as i64, self.top as i64);
            let thumb = (rows * rows / len).max(1);
            let at = (rows - thumb) * top / (len - rows).max(1);
            let border = theme.border;
            let long = (16 * rows * rows / len).max(16);
            let from = (16 * rows - long) * top / (len - rows).max(1);
            let (from, to) = (from as i32, (from + long) as i32);
            let part = Part::Scrollbar { ground: bg, thumb: bg, from, to };
            let bar = Rect::new(list.right() - 1, y0, 1, rows as i32);
            canvas.part(part, bar, PartState::default());
            for r in 0..rows {
                let on = r >= at && r < at + thumb;
                let style = TextStyle { fg: if on { border } else { bg }, bg, bold: false };
                let glyph = if on { "┃" } else { " " };
                canvas.text(list.right() - 1, y0 + r as i32, glyph, style);
            }
        }
    }

    fn paint_preview(&mut self, canvas: &mut Canvas<'_>, r: Rect, top: i32) {
        let theme = canvas.theme();
        let (bg, fg) = (theme.panel_bg, theme.text);
        let faint = canvas.color(ThemeRole::Faint);
        let Some(preview) = self.shown.preview.clone() else { return };
        let title = preview.title.as_deref();
        let title = title.or_else(|| self.preview_for.as_deref().map(|row| row.text.as_str()));
        if let Some(title) = title.filter(|t| !t.is_empty()) {
            let style = TextStyle { fg: theme.title, bg, bold: true };
            let mut canvas = canvas.clipped(Rect::new(r.x, top, r.w, 1));
            let (kept, tail) = text::ellipsized(title, (r.w - 4).max(1));
            let mut x = r.x + 1;
            x += canvas.text(x, top, " ", style);
            // over the numbers of the lines, which begin at the blank
            x += canvas.text_by((x, -1.0), top, kept, style);
            if !tail.is_empty() {
                x += canvas.text_by((x, -1.0), top, tail, style);
            }
            canvas.text(x, top, " ", style);
        }
        let last = preview.first_line_number + self.shown.lines.len().saturating_sub(1);
        let gutter = last.checked_ilog10().unwrap_or(0) as i32 + 3;
        let text_x = r.x + gutter;
        let text_area = Rect::new(text_x, r.y, (r.w - gutter).max(0), r.h);
        let marked =
            if bg.is_rgb() && theme.accent.is_rgb() { bg.mix(theme.accent, 0.16) } else { faint };
        let rows = usize::try_from(r.h).unwrap_or(0);
        let shown = &mut self.shown;
        if let Some(highlighter) = &mut shown.highlighter {
            let until = shown.lines.len().min(shown.top + rows);
            while shown.tokens.len() < until {
                let tokens = highlighter.line(&shown.lines[shown.tokens.len()]);
                shown.tokens.push(tokens);
            }
        }
        canvas.scrolls(r, shown.top as i32);
        for (i, line) in shown.lines.iter().enumerate().skip(shown.top).take(rows) {
            let y = r.y + (i - shown.top) as i32;
            let is_marked = preview.line == Some(i);
            let line_bg = if is_marked { marked } else { bg };
            let style = TextStyle { fg, bg: line_bg, bold: false };
            let mut canvas = canvas.clipped(r);
            if is_marked {
                let state = PartState::default();
                canvas.part(Part::Row(line_bg), Rect::new(r.x, y, r.w, 1), state);
                for x in r.x..r.right() {
                    canvas.text(x, y, " ", style);
                }
            }
            let mut number = [0; 20];
            let mut left = &mut number[..];
            // the longest number there is fits
            let _ = write!(left, "{}", preview.first_line_number + i);
            let n = 20 - left.len();
            if let Ok(number) = std::str::from_utf8(&number[..n]) {
                let ink = if is_marked { theme.title } else { canvas.raised_ink(theme.border) };
                canvas.text(text_x - 1 - n as i32, y, number, TextStyle { fg: ink, ..style });
            }
            let mut canvas = canvas.clipped(text_area);
            canvas.text(text_x, y, line, style);
            for token in shown.tokens.get(i).into_iter().flatten() {
                if token.start >= line.len() {
                    break;
                }
                let column = width::of_text(&line[..token.start]);
                if column >= text_area.w {
                    break;
                }
                let end = line.len().min(token.start + token.len);
                let style = TextStyle {
                    fg: theme.syntax_color(token.kind),
                    bg: line_bg,
                    bold: token.kind.bold(),
                };
                let piece = &line[token.start..end];
                canvas.text(text_x + column, y, piece, style);
                let extra = theme.syntax.as_ref().map(|s| s.style(token.kind));
                if let Some(extra) = extra.filter(|&s| s != Style::NONE) {
                    let from = text_x + column;
                    for x in from..text_area.right().min(from + width::of_text(piece)) {
                        if let Some(cell) = canvas.cell(x, y) {
                            cell.set_style(cell.style().with(extra));
                        }
                    }
                }
            }
            if is_marked && preview.length > 0 && preview.column < line.len() {
                let from = line.floor_char_boundary(preview.column);
                let to = line.floor_char_boundary(line.len().min(from + preview.length));
                let ink = if theme.accent.is_rgb() { bg } else { canvas.ink_on(theme.accent) };
                let style = TextStyle { fg: ink, bg: theme.accent, bold: true };
                canvas.text(text_x + width::of_text(&line[..from]), y, &line[from..to], style);
            }
        }
    }
}

/// How a row's text is drawn.
struct RowLook {
    fg: Color,
    dim: Color,
    hit: Color,
    bg: Color,
    current: bool,
    original: bool,
}

/// The row's text in `room` columns: the dim part, the rest, the hits lit. A text too long
/// keeps its hits in view: a path is cut at the front, so that its file's name stays; a row
/// with marks (a search's hit after its file and line) keeps that prefix and gives way in the
/// middle. Answers the columns taken.
#[allow(clippy::too_many_arguments)]
fn write_row(
    canvas: &mut Canvas<'_>,
    x: i32,
    y: i32,
    room: i32,
    item: &FinderItem,
    hits: &[usize],
    matched: bool,
    look: &RowLook,
) -> i32 {
    let s = item.text.as_str();
    if room <= 0 {
        return 0;
    }
    let original = look.original;
    let at = |byte| position(s, byte, original);
    let length = at(s.len());
    let (first_hit, last_hit) =
        if let (true, Some(&first), Some(&last)) = (matched, hits.first(), hits.last()) {
            (at(first), at(last))
        } else if let (Some(first), Some(last)) = (item.marks.first(), item.marks.last()) {
            (at(first.start), at(last.end) - 1)
        } else {
            (-1, -1)
        };
    // [from, to) shown as one "…"
    let (mut elide_from, mut elide_to) = (-1, -1);
    // [0, folders_to) shown as "…": a search hit's folders
    let mut folders_to = -1;
    let mut cut_end = false;
    if length > room {
        let keep = at(item.emphasis_from);
        if !matched && !item.marks.is_empty() && keep > 0 {
            // "path:line: text": its folders go first, then the text before the first mark
            let mut prefix = keep;
            if room - prefix - 1 < 16 {
                let folders = &s[..s.floor_char_boundary(item.emphasis_from)];
                let slash = folders.rfind('/').map_or(-1, at);
                if slash > 0 {
                    folders_to = slash + 1;
                    prefix = keep - folders_to + 1;
                }
            }
            let text_room = room - prefix - 1;
            if text_room >= 8 {
                let to = keep.max(first_hit - 6).min(length - text_room);
                if to > keep {
                    (elide_from, elide_to) = (keep, to);
                }
            }
            let folders = if folders_to > 0 { folders_to - 1 } else { 0 };
            let elided = if elide_to > elide_from { elide_to - elide_from - 1 } else { 0 };
            cut_end = length - folders - elided > room;
        } else if last_hit >= room - 1
            || (!matched && item.marks.is_empty() && item.emphasis_from > 0)
        {
            elide_from = 0;
            elide_to = (last_hit - (room - 1) + 1 + 8.min(room / 4))
                .max(1)
                .min(length - (room - 1))
                .max(1);
            if last_hit < 0 {
                elide_to = length - (room - 1);
            }
        } else {
            cut_end = true;
        }
    }
    let (mut column, end) = (x, x + room - i32::from(cut_end));
    let dim = TextStyle { fg: look.dim, bg: look.bg, bold: false };
    let (mut next_at, mut skip_to) = (0, 0);
    for (byte, unit) in units(s) {
        let here = next_at;
        next_at += measure(unit, original);
        if column >= end {
            break;
        }
        if here < skip_to {
            continue;
        }
        if here == 0 && folders_to > 0 {
            column += canvas.text(column, y, "…", dim);
            skip_to = folders_to;
            continue;
        }
        if here >= elide_from && elide_from >= 0 && here < elide_to {
            column += canvas.text(column, y, "…", dim);
            skip_to = elide_to;
            continue;
        }
        let after = byte + unit.len();
        let hit = if matched {
            hits.get(hits.partition_point(|&hit| hit < byte)).is_some_and(|&hit| hit < after)
        } else {
            item.marks.iter().any(|mark| mark.start < after && byte < mark.end)
        };
        let fg = if hit {
            look.hit
        } else if byte < item.emphasis_from {
            look.dim
        } else {
            look.fg
        };
        let style = TextStyle { fg, bg: look.bg, bold: hit };
        column += canvas.text(column, y, unit, style);
        if hit
            && look.current
            && let Some(cell) = canvas.cell(column - 1, y)
        {
            cell.set_style(cell.style().with(Style::UNDERLINE));
        }
    }
    if cut_end {
        canvas.text(column, y, "…", dim);
        column += 1;
    }
    column - x
}

impl<A: App> Widget<A> for Finder
where
    A::Msg: Send,
{
    type Event = FinderEvent;

    fn flags(&self) -> Flags {
        Flags { as_painted: true, ..Flags::default() }
    }

    fn overlay(&self) -> Overlay {
        Overlay { kind: OverlayKind::List, takes_paste: true, ..Overlay::default() }
    }

    fn overlay_box(&self, cx: &View<'_, A>, screen: Rect) -> Option<Rect> {
        Some(self.box_in(screen, cx.overlays_at_top()))
    }

    fn hit_test(&self, cx: &View<'_, A>, x: i32, y: i32) -> bool {
        self.box_in(cx.rect(), cx.overlays_at_top()).contains(x, y)
    }

    fn mounted(&mut self, cx: &mut Cx<'_, A, FinderEvent>) {
        self.picked = false;
        self.preview_waits = false;
        self.mounted = true;
        if self.asks_search() {
            self.search_due = true;
        } else if self.ranked_for.is_none() {
            self.refilter(false);
        }
        self.changed(cx);
    }

    fn detached(&mut self, cx: &mut Cx<'_, A, FinderEvent>) {
        self.mounted = false;
        // nothing ranked: the next opening starts over
        if self.filtering {
            self.ranked_for = None;
        }
        self.cancel_ranking();
        self.cancel_search();
        if let Some(job) = self.preview_job.take() {
            job.cancel();
            self.preview_for = None;
        }
        for timer in [self.spin.take(), self.search_timer.take()].into_iter().flatten() {
            cx.ui.cancel(timer);
        }
        if !self.picked {
            cx.ui.emit(FinderEvent::Cancelled);
        }
    }

    fn prepare(&mut self, cx: &mut Cx<'_, A, FinderEvent>) {
        self.start_due(cx);
        self.request_preview(cx);
        let current = self.selected().cloned();
        if self.announced.as_ref().is_none_or(|last| !same(last.as_ref(), current.as_ref())) {
            self.announced = Some(current.clone());
            cx.ui.emit(FinderEvent::Selected(current));
        }
        self.count.clear();
        let (found, all) = (self.view.len(), self.items.len());
        // a String takes any write
        let _ = if !self.asks_search() {
            write!(self.count, "{found}/{all}")
        } else if found == 0 && !self.searching {
            Ok(())
        } else {
            write!(self.count, "{found}")
        };
    }

    fn key(&mut self, cx: &mut Cx<'_, A, FinderEvent>, key: &KeyEvent) -> bool {
        self.handle(cx, key);
        if !self.picked {
            self.changed(cx);
        }
        cx.ui.repaint();
        true
    }

    fn key_release(&mut self, _cx: &mut Cx<'_, A, FinderEvent>, _key: &KeyEvent) -> bool {
        true
    }

    fn paste(&mut self, cx: &mut Cx<'_, A, FinderEvent>, pasted: &str) -> bool {
        self.take_paste(pasted);
        self.changed(cx);
        cx.ui.repaint();
        true
    }

    fn pointer_shape(&self, cx: &View<'_, A>, at: Point) -> Option<PointerShape> {
        let rect = cx.rect();
        self.field.contains(at.x - rect.x, at.y - rect.y).then_some(PointerShape::Text)
    }

    fn mouse(&mut self, cx: &mut Cx<'_, A, FinderEvent>, event: &MouseEvent) -> bool {
        let b = self.boxed(cx);
        if !b.contains(event.x, event.y) {
            return event.kind != MouseKind::Press;
        }
        let (list, preview) = self.panes(b);
        if preview.w > 0 && preview.contains(event.x, event.y) {
            match event.kind {
                MouseKind::WheelDown => self.scroll_preview(cx, 3),
                MouseKind::WheelUp => self.scroll_preview(cx, -3),
                _ => {}
            }
            return true;
        }
        match event.kind {
            MouseKind::WheelDown => self.move_by(3),
            MouseKind::WheelUp => self.move_by(-3),
            _ => {
                // the border, the query and the rule are above the rows
                let row = usize::try_from(event.y - b.y - 3).ok().map(|row| self.top + row);
                let inside = event.x >= list.x && event.x < list.right();
                let Some(row) = row.filter(|&row| row < self.view.len() && inside) else {
                    return true;
                };
                if event.kind == MouseKind::Motion && row != self.cursor {
                    self.cursor = row;
                    self.preview_waits = false;
                } else if event.kind == MouseKind::Release && event.button == 0 {
                    self.cursor = row;
                    self.preview_waits = false;
                    self.pick(cx);
                } else {
                    return true;
                }
            }
        }
        if !self.picked {
            self.changed(cx);
        }
        cx.ui.repaint();
        true
    }

    fn tick(&mut self, cx: &mut Cx<'_, A, FinderEvent>, key: u32, _cycle: i64) {
        if key == SEARCH {
            self.search_timer = None;
            // a query that left the search has no cx to stop its timer with
            if self.searching {
                self.run_search(cx);
            }
        } else {
            self.spin_frame = (self.spin_frame + 1) % FRAMES.len();
            cx.ui.repaint();
        }
    }

    fn received(&mut self, cx: &mut Cx<'_, A, FinderEvent>, what: Box<dyn Any + Send>) {
        let what = match what.downcast::<FinderFeed>() {
            Ok(feed) => {
                match *feed {
                    FinderFeed::Rows(rows) => self.add_items(rows),
                    FinderFeed::Loading(loading) => self.set_loading(loading),
                }
                self.changed(cx);
                return;
            }
            Err(what) => what,
        };
        let Ok(answer) = what.downcast::<Answer>() else { return };
        match *answer {
            Answer::Ranked { generation, rows, query, keep } => {
                if generation == self.ranking {
                    self.apply(Arc::new(rows), query, keep);
                }
            }
            Answer::Found { generation, rows } => {
                if generation == self.searches {
                    if std::mem::take(&mut self.stale) {
                        self.view = Arc::default();
                        self.cursor = 0;
                        self.top = 0;
                    }
                    let room = self.max_results.saturating_sub(self.view.len());
                    Arc::make_mut(&mut self.view).extend(rows.into_iter().take(room).map(Arc::new));
                    self.preview_waits = false;
                }
            }
            Answer::Searched { generation, failed } => {
                if generation == self.searches {
                    if let Some(reason) = failed {
                        self.empty_text = reason;
                    }
                    self.searching = false;
                    if std::mem::take(&mut self.stale) {
                        self.view = Arc::default();
                        self.preview_waits = false;
                    }
                }
            }
            Answer::Previewed { row, preview } => {
                let preview = preview.map(Arc::new);
                if !self.previews.iter().any(|(r, _)| Arc::ptr_eq(r, &row)) {
                    self.previews.push_back((row.clone(), preview.clone()));
                    if self.previews.len() > PREVIEWS_KEPT {
                        self.previews.pop_front();
                    }
                }
                if same(self.preview_for.as_ref(), Some(&row)) {
                    self.preview_job = None;
                    self.show_preview(preview, cx);
                }
            }
        }
        self.changed(cx);
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let original = cx.original_look();
        let b = self.box_in(cx.rect(), cx.overlays_at_top());
        let theme = canvas.theme();
        let (bg, border) = (theme.panel_bg, theme.border);
        // before the cells are filled: the box under the band is the overlay's own
        if b.h > 2 {
            canvas.part(Part::TitleBar(theme.overlay_ground()), b, PartState::default());
        }
        card(canvas, b, ("", TITLE), border);
        // the original puts two blanks around this title, one of them its own
        if b.h >= 2 && b.w - 4 > width::of_text(&self.title) + 2 {
            let style = TextStyle { fg: theme.title, bg: Color::DEFAULT, bold: true };
            let mut x = b.x + TITLE;
            x += canvas.text(x, b.y, "  ", style);
            let over = (b.x + TITLE - x) as f32;
            x += canvas.text_by((x, over), b.y, &self.title, style);
            canvas.text(x, b.y, "  ", style);
        }
        let (list, preview) = self.panes(b);
        self.field = Rect::new(list.x, b.y + 1, list.w, 1);
        self.paint_query(canvas, list, b.y + 1, original);
        let line = TextStyle { fg: border, bg, bold: false };
        let rule = b.y + 2;
        let across = Rect::new(list.x, rule, list.w, 1);
        canvas.part(Part::Line(bg, Color::DEFAULT), across, PartState::default());
        {
            let mut canvas = canvas.clipped(b);
            canvas.text(b.x, rule, "├", line);
            for x in list.x..list.right() {
                canvas.text(x, rule, "─", line);
            }
            canvas.text(list.right(), rule, "┤", line);
        }
        self.paint_list(canvas, list, original);
        if preview.w > 0 {
            let x = list.right();
            let down = Rect::new(x, b.y + 1, 1, (b.h - 2).max(0));
            canvas.part(Part::Line(bg, Color::DEFAULT), down, PartState::default());
            {
                let mut canvas = canvas.clipped(b);
                canvas.text(x, b.y, "┬", line);
                for y in b.y + 1..b.bottom() - 1 {
                    if y != rule {
                        canvas.text(x, y, "│", line);
                    }
                }
                canvas.text(x, b.bottom() - 1, "┴", line);
            }
            self.paint_preview(canvas, preview, b.y);
        }
    }
}

#[cfg(test)]
mod tests;
