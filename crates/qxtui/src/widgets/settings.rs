//! A settings page: sections of switches, choices, numbers and buttons, with a search line.

use std::cell::Cell as Flag;
use std::ops::{Range, RangeInclusive};

use crate::core::canvas::Canvas;
use crate::core::{App, Cx, Flags, Styled, View, Widget};
use crate::render::{Cell, TextStyle, chars, grapheme, wrap};
use crate::terminal::PointerShape;
use crate::terminal::{Key, KeyEvent, MouseEvent, MouseKind};
use crate::{Color, Point, Rect};

/// The options of a list in view at once.
const LINES: usize = 7;

type Get<A, T> = Box<dyn Fn(&A) -> T>;
type Set<A, T> = Box<dyn Fn(T) -> <A as App>::Msg>;

mod look;
mod original;

/// One setting on a [`SettingsView`]: a title, what it does, and a control. The app keeps the
/// value: the page asks `get` for it as it draws, and sends [`App::update`] what `set` makes
/// of the value chosen. A value the app does not take on springs back.
pub struct Setting<A: App> {
    pub title: String,
    pub description: Option<String>,
    /// Words that find it besides its title and description ("vim", "keys").
    pub keywords: Option<String>,
    control: Control<A>,
}

enum Control<A: App> {
    Toggle {
        get: Get<A, bool>,
        set: Set<A, bool>,
    },
    Choice {
        options: Vec<String>,
        get: Get<A, usize>,
        set: Set<A, usize>,
    },
    Number {
        min: i32,
        max: i32,
        step: i32,
        unit: Option<String>,
        get: Get<A, i32>,
        set: Set<A, i32>,
    },
    Action {
        label: String,
        run: Box<dyn Fn() -> A::Msg>,
    },
    List {
        options: Vec<String>,
        /// What stands beside each option, where there is something to say.
        marks: Vec<String>,
        get: Get<A, usize>,
        set: Set<A, usize>,
        /// The first option in view.
        top: usize,
        /// The value the view was last scrolled to show.
        seen: Option<usize>,
    },
}

impl<A: App> Setting<A> {
    fn with(title: impl Into<String>, control: Control<A>) -> Self {
        Self { title: title.into(), description: None, keywords: None, control }
    }

    /// On or off, drawn as a switch.
    pub fn toggle(
        title: impl Into<String>,
        get: impl Fn(&A) -> bool + 'static,
        set: impl Fn(bool) -> A::Msg + 'static,
    ) -> Self {
        Self::with(title, Control::Toggle { get: Box::new(get), set: Box::new(set) })
    }

    /// One of a few options, by its index: drawn as a segmented strip, or as a ‹ › cycler
    /// where the strip does not fit.
    pub fn choice(
        title: impl Into<String>,
        options: impl IntoIterator<Item = impl Into<String>>,
        get: impl Fn(&A) -> usize + 'static,
        set: impl Fn(usize) -> A::Msg + 'static,
    ) -> Self {
        let options = options.into_iter().map(Into::into).collect();
        Self::with(title, Control::Choice { options, get: Box::new(get), set: Box::new(set) })
    }

    /// A whole number between bounds, drawn as ‹ n › and stepped by one, or by
    /// [`Setting::step`].
    pub fn number(
        title: impl Into<String>,
        range: RangeInclusive<i32>,
        get: impl Fn(&A) -> i32 + 'static,
        set: impl Fn(i32) -> A::Msg + 'static,
    ) -> Self {
        let (min, max) = range.into_inner();
        let (get, set) = (Box::new(get), Box::new(set));
        Self::with(title, Control::Number { min, max, step: 1, unit: None, get, set })
    }

    /// A button: something to do rather than a value (open a file, reset).
    pub fn action(
        title: impl Into<String>,
        label: impl Into<String>,
        run: impl Fn() -> A::Msg + 'static,
    ) -> Self {
        Self::with(title, Control::Action { label: label.into(), run: Box::new(run) })
    }

    /// One of many options, by its index: a list, a few of them in view, the chosen one
    /// marked. Keys and clicks choose, and each choice is sent as it is made, so the app can
    /// show it at once; the wheel only scrolls.
    pub fn list(
        title: impl Into<String>,
        options: impl IntoIterator<Item = impl Into<String>>,
        get: impl Fn(&A) -> usize + 'static,
        set: impl Fn(usize) -> A::Msg + 'static,
    ) -> Self {
        let options = options.into_iter().map(Into::into).collect();
        let (get, set) = (Box::new(get), Box::new(set));
        let list = Control::List { options, marks: Vec::new(), get, set, top: 0, seen: None };
        Self::with(title, list)
    }

    /// A note beside each option of a list ("dark", "light"), in the options' order. Nothing
    /// for the other kinds.
    pub fn marks(mut self, notes: impl IntoIterator<Item = impl Into<String>>) -> Self {
        if let Control::List { marks, .. } = &mut self.control {
            *marks = notes.into_iter().map(Into::into).collect();
        }
        self
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn keywords(mut self, keywords: impl Into<String>) -> Self {
        self.keywords = Some(keywords.into());
        self
    }

    /// What a number is stepped by. Nothing for the other kinds.
    pub fn step(mut self, by: i32) -> Self {
        if let Control::Number { step, .. } = &mut self.control {
            *step = by;
        }
        self
    }

    /// What stands after a number ("ms", "lines"). Nothing for the other kinds.
    pub fn unit(mut self, name: impl Into<String>) -> Self {
        if let Control::Number { unit, .. } = &mut self.control {
            *unit = Some(name.into());
        }
        self
    }
}

/// A titled group of settings.
pub struct SettingsSection<A: App> {
    pub title: String,
    pub items: Vec<Setting<A>>,
}

impl<A: App> SettingsSection<A> {
    pub fn new(title: impl Into<String>, items: Vec<Setting<A>>) -> Self {
        Self { title: title.into(), items }
    }
}

/// What a page says; what is chosen on it goes to [`App::update`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsEvent {
    /// A value was changed, by the setting's section and its place there. The setting's own
    /// message has reached [`App::update`] by then.
    Changed { section: usize, item: usize },
    /// The page went away, or Esc was pressed on one that is part of a layout.
    Closed,
}

/// A setting the search leaves.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Entry {
    section: usize,
    item: usize,
}

enum RowKind {
    Section,
    Title,
    /// A wrapped line: these bytes of the description.
    Description(Range<usize>),
    /// The blank under a section's title.
    Head,
    /// The control, where it does not fit beside the title.
    Control,
    /// A line of a list: this one of those in view.
    Choices(usize),
    Gap,
}

struct Row {
    kind: RowKind,
    /// Among the entries; `None` for the gap between two sections.
    entry: Option<usize>,
}

/// What a press on a cell does.
#[derive(Clone, Copy)]
enum Press {
    Close,
    /// Chooses an entry: its row, or its section in the list on the left.
    Choose(usize),
    Flip(Entry),
    Pick(Entry, usize),
    /// An arrow of a choice drawn as a cycler, with the option it showed.
    Cycle(Entry, usize, bool),
    Step(Entry, bool),
    Run(Entry),
    Save,
    Cancel,
}

/// What a page with a draft sends: to keep it, or to put the old values back.
struct Draft<A: App> {
    save: Box<dyn Fn() -> A::Msg>,
    cancel: Box<dyn Fn() -> A::Msg>,
}

/// A settings page, as a desktop app's preferences window: a search line, the sections down
/// the left, and each setting on the right with its title, its control at the right edge and
/// what it does underneath, dim.
///
/// Typing searches the titles, descriptions, keywords and section names. Up and Down move
/// between settings, Left and Right change the one chosen, Space or Enter flips it or runs it,
/// Page Up and Down move a page, Esc clears the search and then closes. A click on a section
/// goes to it, on a control works it, the wheel scrolls.
///
/// A page given a [`draft`](SettingsView::draft) has Save and Cancel besides.
///
/// Opened with [`Ui::open`](crate::core::Ui::open) it draws a centred box of at most
/// `max_width` by `max_height`; placed in a layout, it fills its rect.
pub struct SettingsView<A: App> {
    pub title: String,
    /// The widest the box gets over the screen.
    pub max_width: i32,
    /// The tallest the box gets over the screen.
    pub max_height: i32,
    /// Width of the section list on the left; 0 hides it.
    pub sections_width: i32,
    /// The search line at the top, and typing that narrows the list; `true` unless cleared.
    /// Without it [`SettingsView::set_filter`] still narrows.
    pub search: bool,
    sections: Vec<SettingsSection<A>>,
    filter: String,
    /// What the search leaves, in the order shown.
    shown: Vec<Entry>,
    /// Among `shown`.
    selected: usize,
    /// Rows of the list above the view.
    scroll: usize,
    /// The view keeps the selection in it until the wheel moves it.
    follow: bool,
    /// Whether it is over the screen, as of the last frame.
    over: bool,
    /// The list as rows, and the width and look it was laid out for.
    rows: Vec<Row>,
    rows_for: Option<(i32, bool)>,
    draft: Option<Draft<A>>,
    /// Whether the draft has been saved or cancelled since it last changed.
    answered: Flag<bool>,
    /// The button at the foot that has the keys.
    foot: Option<usize>,
    /// Where the pointer is, from the widget's top left.
    pointer: Option<(i32, i32)>,
    /// What the pointer lights: the entry it is on and what a press there would hit.
    lit: (Option<usize>, Option<Rect>),
    // as drawn, from the widget's top left
    list: Rect,
    presses: Vec<(Rect, Press)>,
    /// The rows' own, which give way to everything in `presses`.
    under: Vec<(Rect, Press)>,
    number: String,
    /// Where a line made of parts is put together.
    line: String,
}

impl<A: App> SettingsView<A> {
    pub fn new(title: impl Into<String>, sections: Vec<SettingsSection<A>>) -> Self {
        let mut view = Self {
            title: title.into(),
            max_width: 104,
            max_height: 40,
            sections_width: 22,
            search: true,
            sections,
            filter: String::new(),
            shown: Vec::new(),
            selected: 0,
            scroll: 0,
            follow: true,
            over: false,
            rows: Vec::new(),
            rows_for: None,
            draft: None,
            answered: Flag::new(false),
            foot: None,
            pointer: None,
            lit: (None, None),
            list: Rect::default(),
            presses: Vec::new(),
            under: Vec::new(),
            number: String::new(),
            line: String::new(),
        };
        view.search();
        view
    }

    /// Makes what is chosen on the page a draft, with Save and Cancel at its foot (Tab and a
    /// click reach them, Ctrl+S saves). The page sends `save` or `cancel` exactly once for it:
    /// every other way out sends `cancel`, be it Esc, the cross, a click beside the box or the
    /// app closing it. Each choice still sends its own message, so the app keeps the draft and
    /// the old values, and can show a choice before it is kept.
    pub fn draft(
        mut self,
        save: impl Fn() -> A::Msg + 'static,
        cancel: impl Fn() -> A::Msg + 'static,
    ) -> Self {
        self.draft = Some(Draft { save: Box::new(save), cancel: Box::new(cancel) });
        self
    }

    /// What is typed in the search line.
    pub fn filter(&self) -> &str {
        &self.filter
    }

    /// Reach it with [`Ui::with`](crate::core::Ui::with) or `get_mut`, which paint it again.
    pub fn set_filter(&mut self, filter: impl Into<String>) {
        self.filter = filter.into();
        self.selected = 0;
        self.scroll = 0;
        self.follow = true;
        self.search();
    }

    /// The setting the keys act on, or `None` when the search leaves none.
    pub fn selected(&self) -> Option<&Setting<A>> {
        self.chosen().map(|entry| self.setting(entry))
    }

    /// Selects a setting by its title and brings it into view; `false` when none of those
    /// shown has it.
    pub fn select(&mut self, title: &str) -> bool {
        let Some(at) = self.shown.iter().position(|&e| self.setting(e).title == title) else {
            return false;
        };
        self.choose(at);
        true
    }

    /// Says something else below the setting of this title, for one whose description is its
    /// value: a folder, a name. The page stays where it is, search and all; `false` when it
    /// has no such setting.
    pub fn describe(&mut self, title: &str, description: impl Into<String>) -> bool {
        let chosen = self.chosen();
        let mut all = self.sections.iter_mut().flat_map(|section| &mut section.items);
        let Some(setting) = all.find(|setting| setting.title == title) else { return false };
        setting.description = Some(description.into());
        // the search looks in descriptions: another number of settings may be left
        self.search();
        let at = self.shown.iter().position(|&entry| Some(entry) == chosen);
        self.selected = at.unwrap_or(self.selected.min(self.shown.len().saturating_sub(1)));
        true
    }

    fn setting(&self, entry: Entry) -> &Setting<A> {
        &self.sections[entry.section].items[entry.item]
    }

    fn chosen(&self) -> Option<Entry> {
        self.shown.get(self.selected.min(self.shown.len().saturating_sub(1))).copied()
    }

    fn choose(&mut self, at: usize) {
        self.selected = at;
        self.follow = true;
    }

    fn search(&mut self) {
        let words = || self.filter.split(' ').filter(|word| !word.is_empty());
        self.shown.clear();
        for (section, s) in self.sections.iter().enumerate() {
            for (item, setting) in s.items.iter().enumerate() {
                let found = words().all(|word| {
                    holds(&setting.title, word)
                        || setting.description.as_deref().is_some_and(|d| holds(d, word))
                        || setting.keywords.as_deref().is_some_and(|k| holds(k, word))
                        || holds(&s.title, word)
                });
                if found {
                    self.shown.push(Entry { section, item });
                }
            }
        }
        // rows index into `shown`, and the wheel may come before the next frame lays them
        self.rows.clear();
        self.rows_for = None;
    }

    /// The box it takes of `screen` while over it.
    fn box_in(&self, screen: Rect) -> Rect {
        let w = self.max_width.min(screen.w - 4).max(screen.w.min(30));
        let h = self.max_height.min(screen.h - 2).max(screen.h.min(8));
        Rect::new(screen.x + (screen.w - w) / 2, screen.y + (screen.h - h) / 2, w, h)
    }

    fn step_by(&mut self, delta: isize) {
        if self.shown.is_empty() {
            return;
        }
        let last = self.shown.len() - 1;
        self.choose(self.selected.saturating_add_signed(delta).min(last));
    }

    fn set(&self, cx: &mut Cx<'_, A, SettingsEvent>, entry: Entry, message: A::Msg) {
        self.answered.set(false);
        cx.ui.hand_on(message);
        cx.ui.emit(SettingsEvent::Changed { section: entry.section, item: entry.item });
    }

    /// Space or Enter on a setting.
    fn activate(&self, cx: &mut Cx<'_, A, SettingsEvent>, entry: Entry) {
        match &self.setting(entry).control {
            Control::Toggle { get, set } => self.set(cx, entry, set(!get(cx.app))),
            Control::Choice { options, get, set } => {
                let next = get(cx.app).wrapping_add(1) % options.len().max(1);
                self.set(cx, entry, set(next));
            }
            Control::Action { run, .. } => cx.ui.hand_on(run()),
            Control::Number { .. } | Control::List { .. } => {}
        }
    }

    /// Saves or cancels the draft; a page over the screen goes away with it.
    fn answer(&mut self, cx: &mut Cx<'_, A, SettingsEvent>, keep: bool) {
        let Some(draft) = &self.draft else { return };
        if !self.answered.replace(true) {
            cx.ui.hand_on(if keep { (draft.save)() } else { (draft.cancel)() });
        }
        let me = cx.ui.me();
        if cx.ui.is_open(me) {
            cx.ui.close(me);
        } else if !keep {
            cx.ui.emit(SettingsEvent::Closed);
        }
    }

    /// Left or Right on a setting.
    fn nudge(&self, cx: &mut Cx<'_, A, SettingsEvent>, entry: Entry, up: bool) {
        match &self.setting(entry).control {
            Control::Toggle { get, set } => {
                if get(cx.app) != up {
                    self.set(cx, entry, set(up));
                }
            }
            Control::Choice { options, get, set } | Control::List { options, get, set, .. } => {
                let now = get(cx.app);
                let next = if up { now.saturating_add(1) } else { now.saturating_sub(1) };
                let next = next.min(options.len().saturating_sub(1));
                if next != now {
                    self.set(cx, entry, set(next));
                }
            }
            Control::Number { min, max, step, get, set, .. } => {
                let now = get(cx.app);
                let by = if up { *step } else { step.saturating_neg() };
                let next = now.saturating_add(by).min(*max).max(*min);
                if next != now {
                    self.set(cx, entry, set(next));
                }
            }
            Control::Action { .. } => {}
        }
    }

    fn pressed(&mut self, cx: &mut Cx<'_, A, SettingsEvent>, press: Press) {
        match press {
            Press::Close => {
                let me = cx.ui.me();
                cx.ui.close(me);
            }
            Press::Choose(at) => self.choose(at),
            Press::Flip(entry) => self.activate(cx, entry),
            Press::Pick(entry, pick) => {
                if let Control::Choice { get, set, .. } | Control::List { get, set, .. } =
                    &self.setting(entry).control
                    && get(cx.app) != pick
                {
                    self.set(cx, entry, set(pick));
                }
            }
            Press::Cycle(entry, shown, up) => {
                if let Control::Choice { options, set, .. } | Control::List { options, set, .. } =
                    &self.setting(entry).control
                {
                    if up && shown + 1 < options.len() {
                        self.set(cx, entry, set(shown + 1));
                    } else if !up && shown > 0 {
                        self.set(cx, entry, set(shown - 1));
                    }
                }
            }
            // as the arrow keys: from outside the range it goes inside
            Press::Step(entry, up) if !cx.ui.overlay_settings().original_look => {
                self.nudge(cx, entry, up);
            }
            Press::Step(entry, up) => {
                if let Control::Number { min, max, step, get, set, .. } =
                    &self.setting(entry).control
                {
                    let now = get(cx.app);
                    let next = if up {
                        now.saturating_add(*step).min(*max)
                    } else {
                        now.saturating_sub(*step).max(*min)
                    };
                    if next != now {
                        self.set(cx, entry, set(next));
                    }
                }
            }
            Press::Run(entry) => {
                if let Control::Action { run, .. } = &self.setting(entry).control {
                    cx.ui.hand_on(run());
                }
            }
            Press::Save => self.answer(cx, true),
            Press::Cancel => self.answer(cx, false),
        }
    }

    /// The list as rows at a width: each section's title, then each setting's title and its
    /// wrapped description, a blank row after each. The port's look adds a blank under a
    /// section's title, a row for a control that does not fit beside its title, and a list's
    /// lines.
    fn lay_rows(&mut self, width: i32, original: bool) {
        if self.rows_for == Some((width, original)) {
            return;
        }
        self.rows_for = Some((width, original));
        self.rows.clear();
        let mut section = None;
        for (at, entry) in self.shown.iter().enumerate() {
            let mut row = |kind, entry| self.rows.push(Row { kind, entry });
            let setting = &self.sections[entry.section].items[entry.item];
            if section != Some(entry.section) {
                if section.is_some() {
                    row(RowKind::Gap, None);
                }
                section = Some(entry.section);
                row(RowKind::Section, Some(at));
                if !original {
                    row(RowKind::Head, Some(at));
                }
            }
            row(RowKind::Title, Some(at));
            if !original && look::needs_row(setting, width) {
                row(RowKind::Control, Some(at));
            }
            if let Some(description) = setting.description.as_deref().filter(|d| !d.is_empty()) {
                for line in wrap::wrap(description, (width - 4).max(10)) {
                    // every line is a part of what was wrapped
                    let from = line.as_ptr() as usize - description.as_ptr() as usize;
                    row(RowKind::Description(from..from + line.len()), Some(at));
                }
            }
            if let Control::List { options, .. } = &setting.control
                && !original
            {
                (0..options.len().min(LINES))
                    .for_each(|line| row(RowKind::Choices(line), Some(at)));
            }
            row(RowKind::Gap, Some(at));
        }
    }

    /// The wheel over a list's lines scrolls the list; `false` when it has no further to go
    /// that way, or the pointer is on none.
    fn scroll_list(&mut self, y: i32, down: bool) -> bool {
        let Some(row) = usize::try_from(y - self.list.y).ok().map(|r| r + self.scroll) else {
            return false;
        };
        let Some(Row { kind: RowKind::Choices(_), entry: Some(at) }) = self.rows.get(row) else {
            return false;
        };
        let entry = self.shown[*at];
        let control = &mut self.sections[entry.section].items[entry.item].control;
        let Control::List { options, top, .. } = control else { return false };
        let last = options.len().saturating_sub(LINES);
        let to = if down { (*top + 1).min(last) } else { top.saturating_sub(1) };
        let moved = to != *top;
        *top = to;
        moved
    }

    /// Where the pointer is now, and whether that lights something else.
    fn point(&mut self, x: i32, y: i32) -> bool {
        self.pointer = Some((x, y));
        let row = usize::try_from(y - self.list.y).ok().map(|r| r + self.scroll);
        let inside = self.list.contains(x, y);
        let entry = row.filter(|_| inside).and_then(|r| self.rows.get(r)).and_then(|r| r.entry);
        let at = |(r, _): &&(Rect, Press)| r.contains(x, y);
        let area = self.presses.iter().rev().find(at).map(|&(r, _)| r);
        let was = std::mem::replace(&mut self.lit, (entry, area));
        was != self.lit
    }

    /// Scrolls the chosen setting into view, its section's title with it where it has it.
    /// `value` is the line of its list that holds the value: in a view too low for the whole
    /// setting, that is the line that stays.
    fn keep_in_view(&mut self, height: usize, value: Option<usize>) {
        if !self.follow {
            return;
        }
        let selected = Some(self.selected);
        let title = |r: &Row| r.entry == selected && matches!(r.kind, RowKind::Title);
        let Some(mut first) = self.rows.iter().position(title) else { return };
        let last = self.rows.iter().rposition(|r| r.entry == selected).unwrap_or(first);
        if first > 0 && matches!(self.rows[first - 1].kind, RowKind::Head) {
            first -= 1;
        }
        if first > 0 && matches!(self.rows[first - 1].kind, RowKind::Section) {
            first -= 1;
        }
        if first < self.scroll {
            self.scroll = first;
        } else if last >= self.scroll + height {
            self.scroll = first.min((last + 1).saturating_sub(height));
        }
        let holds = |r: &Row| {
            r.entry == selected && matches!(r.kind, RowKind::Choices(l) if Some(l) == value)
        };
        if let Some(row) = self.rows.iter().position(holds) {
            self.scroll = self.scroll.clamp((row + 1).saturating_sub(height), row);
        }
    }
}

/// Whether `word` is in `text`, the case of letters aside.
fn holds(text: &str, word: &str) -> bool {
    text.char_indices().any(|(from, _)| {
        let mut here = text[from..].chars();
        word.chars().all(|w| here.next().is_some_and(|c| chars::upper(c) == chars::upper(w)))
    })
}

pub(super) fn plain(fg: Color, bg: Color) -> TextStyle {
    TextStyle { fg, bg, bold: false }
}

pub(super) fn fill(canvas: &mut Canvas<'_>, area: Rect, fg: Color, bg: Color) {
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            if let Some(cell) = canvas.cell(x, y) {
                *cell = Cell::new(' ', fg, bg);
            }
        }
    }
}

/// Writes the parts as the one line they are, put together in `line`: a wide character the
/// edge cuts keeps its place, and nothing of a later part moves into it.
fn pieces(
    canvas: &mut Canvas<'_>,
    line: &mut String,
    x: i32,
    y: i32,
    parts: &[&str],
    style: TextStyle,
) {
    line.clear();
    parts.iter().for_each(|part| line.push_str(part));
    canvas.text(x, y, line, style);
}

impl<A: App> Styled for SettingsView<A> {}

impl<A: App> Widget<A> for SettingsView<A> {
    type Event = SettingsEvent;

    fn flags(&self) -> Flags {
        Flags {
            focusable: true,
            clickable: true,
            captures_mouse: true,
            as_painted: true,
            ..Flags::default()
        }
    }

    fn mounted(&mut self, cx: &mut Cx<'_, A, SettingsEvent>) {
        let me = cx.ui.me();
        self.over = cx.ui.is_open(me);
        // shown again, the page is owed its answer again
        self.answered.set(false);
        cx.ui.focus(me);
    }

    fn detached(&mut self, cx: &mut Cx<'_, A, SettingsEvent>) {
        if let Some(draft) = &self.draft
            && !self.answered.replace(true)
        {
            cx.ui.hand_on((draft.cancel)());
        }
        cx.ui.emit(SettingsEvent::Closed);
    }

    fn prepare(&mut self, cx: &mut Cx<'_, A, SettingsEvent>) {
        let me = cx.ui.me();
        self.over = cx.ui.is_open(me);
    }

    fn overlay_box(&self, _cx: &View<'_, A>, screen: Rect) -> Option<Rect> {
        Some(self.box_in(screen))
    }

    // over the screen it takes every press: one beside its box closes it
    fn hit_test(&self, cx: &View<'_, A>, x: i32, y: i32) -> bool {
        self.over || cx.rect().contains(x, y)
    }

    fn key(&mut self, cx: &mut Cx<'_, A, SettingsEvent>, key: &KeyEvent) -> bool {
        let me = cx.ui.me();
        let over = cx.ui.is_open(me);
        let chosen = self.chosen();
        let original = cx.ui.overlay_settings().original_look;
        // a value changed from the keys is one to see, wherever the wheel has gone
        if !original && matches!(key.key, Key::Left | Key::Right | Key::Home | Key::End) {
            self.follow = true;
        }
        let page = isize::try_from((self.list.h / 3).max(1)).unwrap_or(1);
        if self.draft.is_some() {
            if key.ch == '\u{13}' || key.ctrl && (key.ch == 's' || key.base == 's') {
                self.answer(cx, true);
                return true;
            }
            match key.key {
                // the list, then Save, then Cancel, and round
                // the original's look draws no buttons to go to
                Key::Tab | Key::BackTab if !original => {
                    let at = self.foot.map_or(0, |b| b + 1);
                    let back = key.key == Key::BackTab || key.shift;
                    let next = if back { (at + 2) % 3 } else { (at + 1) % 3 };
                    self.foot = next.checked_sub(1);
                    return true;
                }
                Key::Left | Key::Right if self.foot.is_some() => {
                    self.foot = Some(usize::from(key.key == Key::Right));
                    return true;
                }
                Key::Enter | Key::Space if self.foot.is_some() => {
                    self.answer(cx, self.foot == Some(0));
                    return true;
                }
                Key::Escape => {}
                // any other key goes back to the list
                _ => self.foot = None,
            }
        }
        match key.key {
            Key::Escape => {
                if self.search && !self.filter.is_empty() {
                    self.set_filter("");
                } else if over {
                    cx.ui.close(me);
                } else if self.draft.is_some() {
                    self.answer(cx, false);
                } else {
                    cx.ui.emit(SettingsEvent::Closed);
                }
                return true;
            }
            Key::Up => {
                self.step_by(-1);
                return true;
            }
            Key::Down => {
                self.step_by(1);
                return true;
            }
            Key::PageUp => {
                self.step_by(-page);
                return true;
            }
            Key::PageDown => {
                self.step_by(page);
                return true;
            }
            Key::Home if key.ctrl => {
                self.choose(0);
                return true;
            }
            Key::End if key.ctrl => {
                self.choose(self.shown.len().saturating_sub(1));
                return true;
            }
            Key::Home | Key::End => {
                if let Some(entry) = chosen
                    && let Control::List { options, get, set, .. } = &self.setting(entry).control
                {
                    let last = options.len().saturating_sub(1);
                    let to = if key.key == Key::Home { 0 } else { last };
                    if get(cx.app) != to {
                        self.set(cx, entry, set(to));
                    }
                    return true;
                }
            }
            Key::Left | Key::Right => {
                if let Some(entry) = chosen {
                    self.nudge(cx, entry, key.key == Key::Right);
                }
                return true;
            }
            Key::Enter => {
                if let Some(entry) = chosen {
                    self.activate(cx, entry);
                }
                return true;
            }
            // a space flips the chosen setting, unless a search is being typed: then it is text
            Key::Space => {
                let flips = chosen.filter(|&e| {
                    let flips = matches!(
                        self.setting(e).control,
                        Control::Toggle { .. } | Control::Action { .. }
                    );
                    !self.search && flips
                        || self.filter.is_empty()
                        || original && flips && !self.filter.ends_with(' ')
                });
                if let Some(entry) = flips {
                    self.activate(cx, entry);
                    return true;
                }
            }
            Key::Backspace if self.search => {
                if !self.filter.is_empty() {
                    let mut shorter = std::mem::take(&mut self.filter);
                    if key.ctrl {
                        let end = shorter.trim_end().len();
                        shorter.truncate(shorter[..end].rfind(' ').map_or(0, |i| i + 1));
                    } else {
                        // one character as drawn, as a text field takes
                        let (mut end, mut last) = (0, 0);
                        while end < shorter.len() {
                            last = end;
                            end += grapheme::first(&shorter[end..]);
                        }
                        shorter.truncate(last);
                    }
                    self.set_filter(shorter);
                }
                return true;
            }
            _ => {}
        }
        let typed = match key.key {
            Key::Char if self.search && !key.ctrl && !key.alt && key.ch >= ' ' => key.ch,
            Key::Space if self.search => ' ',
            // a page over the screen keeps its keys
            _ => return over,
        };
        let mut filter = std::mem::take(&mut self.filter);
        filter.push(typed);
        self.set_filter(filter);
        true
    }

    fn pointer_shape(&self, cx: &View<'_, A>, at: Point) -> Option<PointerShape> {
        let rect = cx.rect();
        let (x, y) = (at.x - rect.x, at.y - rect.y);
        let mut presses = self.presses.iter().chain(&self.under);
        presses.any(|(r, _)| r.contains(x, y)).then_some(PointerShape::Hand)
    }

    fn mouse(&mut self, cx: &mut Cx<'_, A, SettingsEvent>, event: &MouseEvent) -> bool {
        let me = cx.ui.me();
        let over = cx.ui.is_open(me);
        let rect = cx.ui.rect();
        let (x, y) = (event.x - rect.x, event.y - rect.y);
        let original = cx.ui.overlay_settings().original_look;
        let relit = !original && self.point(x, y);
        match event.kind {
            MouseKind::Motion if relit => cx.ui.repaint(),
            MouseKind::WheelUp | MouseKind::WheelDown if self.list.contains(x, y) => {
                let down = event.kind == MouseKind::WheelDown;
                if original || !self.scroll_list(y, down) {
                    self.scroll =
                        if down { self.scroll + 3 } else { self.scroll.saturating_sub(3) };
                    self.follow = false;
                }
                cx.ui.repaint();
                return true;
            }
            MouseKind::Press if event.button == 0 => {
                let at = |(r, _): &&(Rect, Press)| r.contains(x, y);
                let found =
                    self.presses.iter().rev().find(at).or_else(|| self.under.iter().find(at));
                if let Some(&(_, press)) = found {
                    self.foot = None;
                    self.pressed(cx, press);
                    cx.ui.repaint();
                } else if over {
                    // beside the box, as a click beside a menu does
                    let screen = Rect::new(0, 0, rect.w, rect.h);
                    if !self.box_in(screen).contains(x, y) {
                        cx.ui.close(me);
                    }
                }
                return true;
            }
            _ => {}
        }
        over || rect.contains(event.x, event.y)
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        self.presses.clear();
        self.under.clear();
        if cx.original_look() {
            self.paint_original(cx, canvas);
        } else {
            self.paint_port(cx, canvas);
        }
    }
}

#[cfg(test)]
mod tests;
