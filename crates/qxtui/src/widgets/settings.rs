//! A settings page: sections of switches, choices, numbers and buttons, with a search line.

use std::fmt::Write as _;
use std::ops::{Range, RangeInclusive};

use crate::core::canvas::Canvas;
use crate::core::theme::ThemeRole;
use crate::core::{App, Cx, Flags, Styled, View, Widget};
use crate::render::frame::BoxStyle;
use crate::render::{Cell, TextStyle, chars, grapheme, text, width, wrap};
use crate::terminal::{Key, KeyEvent, MouseEvent, MouseKind};
use crate::{Color, Rect};

/// Dark text on the accent background.
const DARK: Color = Color::palette(232);
const HINT: &str = "↑↓ move  ←→ change  Space toggle  Esc close";
/// What the keys do while the search holds text, in as many columns.
const SEARCH_HINT: &str = "↑↓ move  ←→ change  Enter toggle  Esc clear";

type Get<A, T> = Box<dyn Fn(&A) -> T>;
type Set<A, T> = Box<dyn Fn(T) -> <A as App>::Msg>;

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
#[derive(Clone, Copy)]
struct Entry {
    section: usize,
    item: usize,
}

enum RowKind {
    Section,
    Title,
    /// A wrapped line: these bytes of the description.
    Description(Range<usize>),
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
    /// The list as rows, and the width it was laid out for.
    rows: Vec<Row>,
    rows_width: Option<i32>,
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
            sections,
            filter: String::new(),
            shown: Vec::new(),
            selected: 0,
            scroll: 0,
            follow: true,
            over: false,
            rows: Vec::new(),
            rows_width: None,
            list: Rect::default(),
            presses: Vec::new(),
            under: Vec::new(),
            number: String::new(),
            line: String::new(),
        };
        view.search();
        view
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
        self.rows_width = None;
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
            Control::Number { .. } => {}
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
            Control::Choice { options, get, set } => {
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
                if let Control::Choice { get, set, .. } = &self.setting(entry).control
                    && get(cx.app) != pick
                {
                    self.set(cx, entry, set(pick));
                }
            }
            Press::Cycle(entry, shown, up) => {
                if let Control::Choice { options, set, .. } = &self.setting(entry).control {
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
        }
    }

    /// The list as rows at a width: each section's title, then each setting's title and its
    /// wrapped description, a blank row after each.
    fn lay_rows(&mut self, width: i32) {
        if self.rows_width == Some(width) {
            return;
        }
        self.rows_width = Some(width);
        self.rows.clear();
        let mut section = None;
        for (at, entry) in self.shown.iter().enumerate() {
            let mut row = |kind, entry| self.rows.push(Row { kind, entry });
            if section != Some(entry.section) {
                if section.is_some() {
                    row(RowKind::Gap, None);
                }
                section = Some(entry.section);
                row(RowKind::Section, Some(at));
            }
            row(RowKind::Title, Some(at));
            let setting = &self.sections[entry.section].items[entry.item];
            if let Some(description) = setting.description.as_deref().filter(|d| !d.is_empty()) {
                for line in wrap::wrap(description, (width - 4).max(10)) {
                    // every line is a part of what was wrapped
                    let from = line.as_ptr() as usize - description.as_ptr() as usize;
                    row(RowKind::Description(from..from + line.len()), Some(at));
                }
            }
            row(RowKind::Gap, Some(at));
        }
    }

    /// Scrolls the chosen setting into view, its section's title with it where it has it.
    fn keep_in_view(&mut self, height: usize) {
        if !self.follow {
            return;
        }
        let selected = Some(self.selected);
        let title = |r: &Row| r.entry == selected && matches!(r.kind, RowKind::Title);
        let Some(mut first) = self.rows.iter().position(title) else { return };
        let last = self.rows.iter().rposition(|r| r.entry == selected).unwrap_or(first);
        if first > 0 && matches!(self.rows[first - 1].kind, RowKind::Section) {
            first -= 1;
        }
        if first < self.scroll {
            self.scroll = first;
        } else if last >= self.scroll + height {
            self.scroll = first.min((last + 1).saturating_sub(height));
        }
    }

    fn paint_search(&self, canvas: &mut Canvas<'_>, inner: Rect, original: bool) {
        let (bg, border) = (canvas.color(ThemeRole::PanelBg), canvas.color(ThemeRole::Border));
        let Rect { x, y, w, .. } = inner;
        let typed = !self.filter.is_empty();
        let says = if typed && !original { SEARCH_HINT } else { HINT };
        let hint = width::of_text(says);
        let show_hint = w - hint > 30;
        let mark = if typed { ThemeRole::Accent } else { ThemeRole::Dim };
        canvas.text(x + 1, y, "⌕", plain(canvas.color(mark), bg));
        if typed {
            let room = w - 6 - if show_hint { hint } else { 0 };
            let style = plain(canvas.color(ThemeRole::Title), bg);
            let (kept, tail) = text::ellipsized(&self.filter, room);
            canvas.text(x + 3, y, kept, style);
            if !tail.is_empty() {
                canvas.text(x + 3 + width::of_text(kept), y, tail, style);
            }
            let before = if original {
                width::of_text(&self.filter)
            } else {
                width::of_text(kept) + width::of_text(tail)
            };
            let caret = x + 3 + before;
            if caret < x + w {
                canvas.text(caret, y, "▏", plain(canvas.color(ThemeRole::Accent), bg));
            }
        } else {
            canvas.text(x + 3, y, "Search settings", plain(canvas.color(ThemeRole::Faint), bg));
        }
        if show_hint {
            canvas.text(x + w - hint - 1, y, says, plain(canvas.color(ThemeRole::Faint), bg));
        }
        for x in x..x + w {
            canvas.text(x, y + 1, "─", plain(border, bg));
        }
    }

    /// The sections down the left of `body`, those the search leaves something of.
    fn paint_sections(&mut self, canvas: &mut Canvas<'_>, body: Rect, width: i32) {
        let bg = canvas.color(ThemeRole::PanelBg);
        let current = self.shown.get(self.selected).map(|e| e.section);
        let mut y = body.y + 1;
        let mut at = 0;
        while at < self.shown.len() && y < body.bottom() {
            let section = self.shown[at].section;
            let on = current == Some(section);
            let row_bg = if on { canvas.color(ThemeRole::Field) } else { bg };
            if on {
                let text = canvas.color(ThemeRole::Text);
                fill(canvas, Rect::new(body.x, y, width, 1), text, row_bg);
                canvas.text(body.x, y, "▎", plain(canvas.color(ThemeRole::Accent), row_bg));
            }
            let role = if on { ThemeRole::Title } else { ThemeRole::Text };
            let style = TextStyle { fg: canvas.color(role), bg: row_bg, bold: on };
            canvas.text_fit(body.x + 2, y, width - 3, &self.sections[section].title, style);
            self.presses.push((Rect::new(body.x, y, width, 1), Press::Choose(at)));
            y += 1;
            while at < self.shown.len() && self.shown[at].section == section {
                at += 1;
            }
        }
        let border = canvas.color(ThemeRole::Border);
        for y in body.y..body.bottom() {
            canvas.text(body.x + width, y, "│", plain(border, bg));
        }
    }

    /// Draws a setting's control at the right end of `span`, its row from where the list
    /// begins, and says where the control starts.
    fn paint_control(
        &mut self,
        cx: &View<'_, A>,
        canvas: &mut Canvas<'_>,
        entry: Entry,
        span: Rect,
        selected: bool,
    ) -> i32 {
        let (left, right, y) = (span.x, span.right(), span.y);
        let accent = canvas.color(ThemeRole::Accent);
        let track = canvas.color(ThemeRole::Faint);
        let text = canvas.color(ThemeRole::Text);
        let title = canvas.color(ThemeRole::Title);
        let value_fg = if selected { title } else { text };
        let setting = &self.sections[entry.section].items[entry.item];
        match &setting.control {
            // a switch: the knob at the left on a grey track, at the right on the accent
            Control::Toggle { get, .. } => {
                let on = get(cx.app);
                let x = right - 5;
                let style = TextStyle {
                    fg: if on { DARK } else { text },
                    bg: if on { accent } else { track },
                    bold: true,
                };
                canvas.text(x, y, if on { "   ● " } else { " ●   " }, style);
                self.presses.push((Rect::new(x, y, 5, 1), Press::Flip(entry)));
                x
            }
            Control::Choice { options, get, .. } => {
                let current = get(cx.app).min(options.len().saturating_sub(1));
                let strip = options.iter().map(|o| width::of_text(o) + 3).sum::<i32>() - 1;
                let strip = strip.max(0);
                if strip > ((right - left) / 2).max(24) {
                    let value = options.get(current).map_or("", String::as_str);
                    // both arrows look live, though one does nothing at either end
                    let back = (true, Press::Cycle(entry, current, false));
                    let forth = (true, Press::Cycle(entry, current, true));
                    return paint_cycler(
                        canvas,
                        &mut self.presses,
                        &mut self.line,
                        value,
                        value_fg,
                        (right, y),
                        [back, forth],
                    );
                }
                let start = right - strip;
                let mut x = start;
                let dim = canvas.color(ThemeRole::Dim);
                for (i, option) in options.iter().enumerate() {
                    let on = i == current;
                    let fg = if on { DARK } else { value_fg };
                    let style = TextStyle { fg, bg: if on { accent } else { track }, bold: on };
                    let wide = width::of_text(option) + 2;
                    pieces(canvas, &mut self.line, x, y, &[" ", option, " "], style);
                    self.presses.push((Rect::new(x, y, wide, 1), Press::Pick(entry, i)));
                    x += wide;
                    if i + 1 < options.len() {
                        let edge = if on || i + 1 == current { " " } else { "│" };
                        canvas.text(x, y, edge, plain(dim, track));
                        x += 1;
                    }
                }
                start
            }
            Control::Number { min, max, unit, get, .. } => {
                let now = get(cx.app);
                self.number.clear();
                // a String takes any write
                let _ = match unit {
                    Some(unit) => write!(self.number, "{now} {unit}"),
                    None => write!(self.number, "{now}"),
                };
                let back = (now > *min, Press::Step(entry, false));
                let forth = (now < *max, Press::Step(entry, true));
                paint_cycler(
                    canvas,
                    &mut self.presses,
                    &mut self.line,
                    &self.number,
                    value_fg,
                    (right, y),
                    [back, forth],
                )
            }
            Control::Action { label, .. } => {
                let wide = width::of_text(label) + 2;
                let x = right - wide;
                let style = TextStyle {
                    fg: if selected { DARK } else { title },
                    bg: if selected { accent } else { track },
                    bold: selected,
                };
                pieces(canvas, &mut self.line, x, y, &[" ", label, " "], style);
                self.presses.push((Rect::new(x, y, wide, 1), Press::Run(entry)));
                x
            }
        }
    }

    /// The settings on the right: the rows of `list` in view.
    fn paint_list(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>, list: Rect) {
        let bg = canvas.color(ThemeRole::PanelBg);
        let height = usize::try_from(list.h).unwrap_or(0);
        self.lay_rows(list.w);
        self.keep_in_view(height);
        self.scroll = self.scroll.min(self.rows.len().saturating_sub(height));
        let drawn = Rect::new(list.x - 1, list.y, list.w + 2, list.h);
        let mut canvas = canvas.clipped(drawn);
        let end = self.rows.len().min(self.scroll + height);
        for r in self.scroll..end {
            let y = list.y + (r - self.scroll) as i32;
            let entry = self.rows[r].entry;
            let selected = entry == Some(self.selected)
                && matches!(self.rows[r].kind, RowKind::Title | RowKind::Description(_));
            let row_bg = if selected { canvas.color(ThemeRole::Field) } else { bg };
            if selected {
                let text = canvas.color(ThemeRole::Text);
                fill(&mut canvas, Rect::new(list.x - 1, y, list.w + 1, 1), text, row_bg);
                canvas.text(list.x - 1, y, "▎", plain(canvas.color(ThemeRole::Accent), row_bg));
            }
            let Some(at) = entry else { continue };
            let entry = self.shown[at];
            match self.rows[r].kind {
                RowKind::Section => {
                    let fg = canvas.color(ThemeRole::Accent);
                    let title = &self.sections[entry.section].title;
                    canvas.text(list.x + 1, y, title, TextStyle { fg, bg, bold: true });
                }
                RowKind::Title => {
                    let span = Rect::new(list.x - 1, y, list.w, 1);
                    let from = self.presses.len();
                    let control = self.paint_control(cx, &mut canvas, entry, span, selected);
                    // what the list cuts off takes no press
                    if !cx.original_look() {
                        for (area, _) in &mut self.presses[from..] {
                            *area = area.intersect(drawn);
                        }
                    }
                    let role = if selected { ThemeRole::Title } else { ThemeRole::Text };
                    let style = TextStyle { fg: canvas.color(role), bg: row_bg, bold: true };
                    let room = (control - list.x - 3).max(0);
                    let title = &self.sections[entry.section].items[entry.item].title;
                    canvas.text_fit(list.x + 1, y, room, title, style);
                    // a press on the row left of its control chooses it
                    let row = Rect::new(list.x - 1, y, control - list.x, 1);
                    self.under.push((row, Press::Choose(at)));
                }
                RowKind::Description(ref bytes) => {
                    let setting = &self.sections[entry.section].items[entry.item];
                    let line = setting.description.as_deref().map_or("", |d| &d[bytes.clone()]);
                    let style = plain(canvas.color(ThemeRole::Dim), row_bg);
                    canvas.text(list.x + 1, y, line, style);
                    let row = Rect::new(list.x - 1, y, list.w + 1, 1);
                    self.under.push((row, Press::Choose(at)));
                }
                RowKind::Gap => {}
            }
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

fn plain(fg: Color, bg: Color) -> TextStyle {
    TextStyle { fg, bg, bold: false }
}

fn fill(canvas: &mut Canvas<'_>, area: Rect, fg: Color, bg: Color) {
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

/// ‹ value › ending before `right`, the value at least a few columns wide; answers where it
/// starts. Each arrow says whether it leads anywhere and what a press on it does.
fn paint_cycler(
    canvas: &mut Canvas<'_>,
    presses: &mut Vec<(Rect, Press)>,
    line: &mut String,
    value: &str,
    value_fg: Color,
    (right, y): (i32, i32),
    [(can_back, back), (can_forth, forth)]: [(bool, Press); 2],
) -> i32 {
    const LEAST: i32 = 4;
    let track = canvas.color(ThemeRole::Faint);
    let text = canvas.color(ThemeRole::Text);
    let columns = width::of_text(value);
    let wide = columns.max(LEAST);
    // centred, the odd column before it
    let before = if columns < LEAST { (LEAST - columns + 1) / 2 } else { 0 };
    let x = right - (wide + 6);
    let arrow = |can: bool| plain(if can { text } else { track }, track);
    canvas.text(x, y, " ‹ ", arrow(can_back));
    let style = TextStyle { fg: value_fg, bg: track, bold: true };
    // at most three blanks to either side of the shortest values
    const BLANKS: &str = "    ";
    let blanks = |count: i32| &BLANKS[..usize::try_from(count).unwrap_or(0)];
    let after = wide - before - columns;
    pieces(canvas, line, x + 3, y, &[blanks(before), value, blanks(after)], style);
    canvas.text(x + 3 + wide, y, " › ", arrow(can_forth));
    presses.push((Rect::new(x, y, 3, 1), back));
    presses.push((Rect::new(x + 3 + wide, y, 3, 1), forth));
    x
}

impl<A: App> Styled for SettingsView<A> {}

impl<A: App> Widget<A> for SettingsView<A> {
    type Event = SettingsEvent;

    fn flags(&self) -> Flags {
        Flags { focusable: true, clickable: true, captures_mouse: true, ..Flags::default() }
    }

    fn mounted(&mut self, cx: &mut Cx<'_, A, SettingsEvent>) {
        let me = cx.ui.me();
        self.over = cx.ui.is_open(me);
        cx.ui.focus(me);
    }

    fn detached(&mut self, cx: &mut Cx<'_, A, SettingsEvent>) {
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
        let page = isize::try_from((self.list.h / 3).max(1)).unwrap_or(1);
        match key.key {
            Key::Escape => {
                if !self.filter.is_empty() {
                    self.set_filter("");
                } else if over {
                    cx.ui.close(me);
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
                let original = cx.ui.overlay_settings().original_look;
                let flips = chosen.filter(|&e| {
                    let flips = matches!(
                        self.setting(e).control,
                        Control::Toggle { .. } | Control::Action { .. }
                    );
                    self.filter.is_empty() || original && flips && !self.filter.ends_with(' ')
                });
                if let Some(entry) = flips {
                    self.activate(cx, entry);
                    return true;
                }
            }
            Key::Backspace => {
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
            Key::Char if !key.ctrl && !key.alt && key.ch >= ' ' => key.ch,
            Key::Space => ' ',
            // a page over the screen keeps its keys
            _ => return over,
        };
        let mut filter = std::mem::take(&mut self.filter);
        filter.push(typed);
        self.set_filter(filter);
        true
    }

    fn mouse(&mut self, cx: &mut Cx<'_, A, SettingsEvent>, event: &MouseEvent) -> bool {
        let me = cx.ui.me();
        let over = cx.ui.is_open(me);
        let rect = cx.ui.rect();
        let (x, y) = (event.x - rect.x, event.y - rect.y);
        match event.kind {
            MouseKind::WheelUp | MouseKind::WheelDown if self.list.contains(x, y) => {
                self.scroll = if event.kind == MouseKind::WheelDown {
                    self.scroll + 3
                } else {
                    self.scroll.saturating_sub(3)
                };
                self.follow = false;
                cx.ui.repaint();
                return true;
            }
            MouseKind::Press if event.button == 0 => {
                let at = |(r, _): &&(Rect, Press)| r.contains(x, y);
                let found =
                    self.presses.iter().rev().find(at).or_else(|| self.under.iter().find(at));
                if let Some(&(_, press)) = found {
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
        let screen = canvas.bounds();
        let b = if self.over { self.box_in(screen) } else { screen };
        let bg = canvas.color(ThemeRole::PanelBg);
        let text_fg = canvas.color(ThemeRole::Text);
        fill(canvas, b, text_fg, bg);
        let mut canvas = canvas.clipped(b);
        let canvas = &mut canvas;
        let border = canvas.color(ThemeRole::Border);
        let mut inner = b;
        if self.over {
            canvas.frame_clipped(b, &BoxStyle::ROUNDED, Some(border), None, None);
            let title = TextStyle { fg: canvas.color(ThemeRole::Title), bg, bold: true };
            // short of the cross and the corner
            let (kept, tail) = if cx.original_look() {
                (&self.title[..], "")
            } else {
                text::ellipsized(&self.title, (b.w - 8).max(0))
            };
            pieces(canvas, &mut self.line, b.x + 2, b.y, &[" ", kept, tail, " "], title);
            const CLOSE: &str = " × ";
            let x = b.right() - 4;
            canvas.text(x, b.y, CLOSE, plain(canvas.color(ThemeRole::Dim), bg));
            self.presses.push((Rect::new(x, b.y, 3, 1), Press::Close));
            inner = Rect::new(b.x + 1, b.y + 1, b.w - 2, b.h - 2);
        }
        if inner.w < 10 || inner.h < 4 {
            return;
        }

        self.paint_search(canvas, inner, cx.original_look());
        if self.over {
            canvas.text(b.x, inner.y + 1, "├", plain(border, bg));
            canvas.text(b.right() - 1, inner.y + 1, "┤", plain(border, bg));
        }

        self.selected = self.selected.min(self.shown.len().saturating_sub(1));
        let body = Rect::new(inner.x, inner.y + 2, inner.w, inner.h - 2);
        let mut left = 0;
        if self.sections_width > 0 && inner.w > self.sections_width.saturating_add(30) {
            left = self.sections_width;
            self.paint_sections(canvas, body, left);
            if self.over {
                canvas.text(inner.x + left, inner.y + 1, "┬", plain(border, bg));
                canvas.text(inner.x + left, b.bottom() - 1, "┴", plain(border, bg));
            }
            left += 1;
        }

        self.list = Rect::new(inner.x + left + 1, body.y, inner.w - left - 2, body.h);
        if self.shown.is_empty() {
            let style = plain(canvas.color(ThemeRole::Dim), bg);
            let (x, y) = (self.list.x + 1, body.y + 1);
            self.line.clear();
            self.line.extend(["No settings match \"", &self.filter, "\""]);
            let (kept, tail) = if cx.original_look() {
                (&self.line[..], "")
            } else {
                text::ellipsized(&self.line, inner.right() - x)
            };
            canvas.text(x, y, kept, style);
            if !tail.is_empty() {
                canvas.text(x + width::of_text(kept), y, tail, style);
            }
            return;
        }
        self.paint_list(cx, canvas, self.list);

        // where the list is, when it is longer than the view
        let height = usize::try_from(body.h).unwrap_or(0);
        if self.rows.len() > height {
            let thumb = (height * height / self.rows.len()).max(1);
            let top = (height - thumb) * self.scroll / (self.rows.len() - height);
            let style = plain(canvas.color(ThemeRole::Faint), bg);
            for y in top..top + thumb {
                canvas.text(inner.right() - 1, body.y + y as i32, "▐", style);
            }
        }
    }
}

#[cfg(test)]
mod tests;
