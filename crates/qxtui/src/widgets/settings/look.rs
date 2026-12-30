//! The page in the port's look: solid ground, room around things, controls that look like
//! something to press, and one accent. What is under the pointer is lit grey; what the keys
//! act on is tinted with the accent and has a bar beside it.

use std::fmt::Write as _;

use crate::core::canvas::parts::{HOVER_GREY, LIT_GREY, TRACK_GREY, chosen_ground, grey_on};
use crate::core::canvas::{Canvas, Part, PartState, Sign};
use crate::core::theme::ThemeRole;
use crate::core::{App, View};
use crate::render::frame::BoxStyle;
use crate::render::{TextStyle, text, width};
use crate::{Color, Rect};

use super::{Control, Entry, LINES, Press, RowKind, Setting, SettingsView, fill, pieces, plain};

/// The most of a title a control leaves room for before it takes a row of its own.
const TITLE: i32 = 24;

#[derive(Clone, Copy)]
struct Colors {
    ground: Color,
    title: Color,
    text: Color,
    dim: Color,
    accent: Color,
    /// Text on the accent.
    ink: Color,
    border: Color,
    danger: Color,
    /// The entry under the pointer.
    hover: Color,
    /// The entry the keys act on.
    chosen: Color,
    /// The search line, and a list's lines.
    field: Color,
    /// What a control stands on, and the same under the pointer.
    track: Color,
    lit: Color,
}

impl Colors {
    fn of(canvas: &Canvas<'_>) -> Self {
        let theme = canvas.theme();
        let panel = canvas.color(ThemeRole::PanelBg);
        let ground = if panel.is_default() { theme.overlay_ground() } else { panel };
        let accent = canvas.color(ThemeRole::Accent);
        let bright = accent.to_rgb().luma() >= 128;
        Self {
            ground,
            title: canvas.color(ThemeRole::Title),
            text: canvas.color(ThemeRole::Text),
            dim: canvas.color(ThemeRole::Dim),
            accent,
            ink: Color::palette(if bright { 232 } else { 231 }),
            border: canvas.color(ThemeRole::Border),
            danger: canvas.color(ThemeRole::Danger),
            hover: grey_on(ground, HOVER_GREY),
            chosen: chosen_ground(ground, accent),
            field: theme.overlay_field(),
            track: grey_on(ground, TRACK_GREY),
            lit: grey_on(ground, LIT_GREY),
        }
    }
}

/// The columns a setting's control takes beside its title, in a list `width` wide.
fn control_width<A: App>(setting: &Setting<A>, width: i32) -> i32 {
    // a row of its own starts two cells in and ends one short
    let room = (width - 3).max(7);
    let wanted = match &setting.control {
        Control::Toggle { .. } => 5,
        Control::Choice { options, .. } => {
            let strip = strip_width(options);
            if strip <= (width / 2).max(24).min(room) {
                strip
            } else {
                options.iter().map(|o| width::of_text(o)).max().unwrap_or(0).max(4) + 6
            }
        }
        Control::Number { min, max, unit, .. } => {
            let digits = |n: i32| n.unsigned_abs().checked_ilog10().map_or(1, |d| d as i32 + 1);
            let long = |n: i32| digits(n) + i32::from(n < 0);
            let unit = unit.as_deref().map_or(0, |u| width::of_text(u) + 1);
            (long(*min).max(long(*max)) + unit).max(4) + 6
        }
        Control::Action { label, .. } => width::of_text(label) + 4,
        Control::List { .. } => 0,
    };
    wanted.min(room)
}

/// The options side by side, a blank at each side of each and a cap at each end.
fn strip_width(options: &[String]) -> i32 {
    options.iter().map(|o| width::of_text(o) + 2).sum::<i32>() + 2
}

pub(super) fn needs_row<A: App>(setting: &Setting<A>, width: i32) -> bool {
    let control = control_width(setting, width);
    control > 0 && control + width::of_text(&setting.title).min(TITLE) + 5 > width
}

/// Cut with an ellipsis where it is wider than `room`.
fn cut(canvas: &mut Canvas<'_>, x: i32, y: i32, room: i32, line: &str, style: TextStyle) {
    let (kept, tail) = text::ellipsized(line, room.max(0));
    canvas.text(x, y, kept, style);
    if !tail.is_empty() {
        canvas.text(x + width::of_text(kept), y, tail, style);
    }
}

/// A pill `inside` wide with half a cell's edge at each end, on a ground of `under`.
fn caps(canvas: &mut Canvas<'_>, x: i32, y: i32, inside: i32, fill_with: Color, under: Color) {
    canvas.text(x, y, "▐", plain(fill_with, under));
    fill(canvas, Rect::new(x + 1, y, inside, 1), fill_with, fill_with);
    canvas.text(x + 1 + inside, y, "▌", plain(fill_with, under));
}

impl<A: App> SettingsView<A> {
    pub(super) fn paint_port(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        if !cx.hovered() {
            self.pointer = None;
        }
        let screen = canvas.bounds();
        let b = if self.over { self.box_in(screen) } else { screen };
        let c = Colors::of(canvas);
        if self.over {
            canvas.part(Part::Popup(c.ground), b, PartState::default());
        }
        fill(canvas, b, c.text, c.ground);
        let mut canvas = canvas.clipped(b);
        let canvas = &mut canvas;
        let mut inner = b;
        if self.over {
            canvas.frame_clipped(b, &BoxStyle::ROUNDED, Some(c.border), None, None);
            let title = TextStyle { fg: c.title, bg: c.ground, bold: true };
            let (kept, tail) = text::ellipsized(&self.title, (b.w - 8).max(0));
            pieces(canvas, &mut self.line, b.x + 2, b.y, &[" ", kept, tail, " "], title);
            let area = Rect::new(b.right() - 4, b.y, 3, 1);
            let over = self.under_pointer(area);
            let state = PartState { hover: over, ..PartState::default() };
            canvas.part(Part::Row(if over { c.danger } else { c.ground }), area, state);
            let close = if over {
                TextStyle { fg: c.ink, bg: c.danger, bold: true }
            } else {
                plain(c.dim, c.ground)
            };
            if canvas.has_icons() {
                let mark = Part::Mark { sign: Sign::Close, ink: close.fg, ground: close.bg };
                canvas.part(mark, area, state);
            }
            canvas.text(area.x, area.y, " × ", close);
            self.presses.push((area, Press::Close));
            inner = Rect::new(b.x + 1, b.y + 1, b.w - 2, b.h - 2);
        }
        if inner.w < 10 || inner.h < 4 {
            return;
        }

        // blank rows where there is height for them
        let air = i32::from(inner.h >= 14);
        let mut top = inner.y + air;
        if self.search {
            self.search_line(canvas, Rect::new(inner.x + 1, top, inner.w - 2, 1), c);
            top += 1 + air;
        }
        let footed = inner.h >= 8 || self.draft.is_some() && inner.h >= 6;
        let bottom = if footed { inner.bottom() - 2 } else { inner.bottom() };
        let body = Rect::new(inner.x, top, inner.w, bottom - top);

        self.selected = self.selected.min(self.shown.len().saturating_sub(1));
        let mut left = 0;
        // the list keeps its room: beside a narrower one the sections go
        if self.sections_width > 0 && inner.w >= self.sections_width.saturating_add(44) {
            left = self.sections_width;
            self.sections_down(canvas, body, left, c);
        }
        self.list = Rect::new(inner.x + left + 1, body.y, inner.w - left - 2, body.h);

        if footed {
            let y = bottom;
            let line = if self.over { b } else { inner };
            let line = Rect::new(line.x, y, line.w, 1);
            canvas.part(Part::Line(c.ground, c.border), line, PartState::default());
            for x in inner.x..inner.right() {
                canvas.text(x, y, "─", plain(c.border, c.ground));
            }
            if self.over {
                canvas.text(b.x, y, "├", plain(c.border, c.ground));
                canvas.text(b.right() - 1, y, "┤", plain(c.border, c.ground));
            }
            if left > 0 {
                canvas.text(inner.x + left, y, "┴", plain(c.border, c.ground));
            }
            self.foot_line(canvas, Rect::new(inner.x, y + 1, inner.w, 1), c);
        }

        if self.shown.is_empty() {
            self.line.clear();
            self.line.extend(["No settings match \"", &self.filter, "\""]);
            let x = self.list.x + 2;
            cut(canvas, x, body.y + 1, inner.right() - x, &self.line, plain(c.dim, c.ground));
            return;
        }
        self.entries(cx, canvas, c);

        // where the list is, when it is longer than the view
        let height = usize::try_from(body.h).unwrap_or(0);
        if self.rows.len() > height {
            let thumb = (height * height / self.rows.len()).max(1);
            let top = (height - thumb) * self.scroll / (self.rows.len() - height);
            let at = Rect::new(inner.right() - 1, body.y + top as i32, 1, thumb as i32);
            canvas.part(Part::Thumb(c.ground), at, PartState::default());
            for y in top..top + thumb {
                let at = body.y + y as i32;
                canvas.text(inner.right() - 1, at, "▐", plain(c.lit, c.ground));
            }
        }
    }

    fn under_pointer(&self, area: Rect) -> bool {
        self.pointer.is_some_and(|(x, y)| area.contains(x, y))
    }

    fn search_line(&self, canvas: &mut Canvas<'_>, line: Rect, c: Colors) {
        let Rect { x, y, w, .. } = line;
        canvas.part(Part::Field(c.field), line, PartState::default());
        fill(canvas, line, c.text, c.field);
        let typed = !self.filter.is_empty();
        let mark = if typed { c.accent } else { c.dim };
        let glass = Part::Mark { sign: Sign::Search, ink: mark, ground: c.field };
        canvas.part(glass, Rect::new(x + 1, y, 1, 1), PartState::default());
        canvas.text(x + 1, y, "⌕", plain(mark, c.field));
        if !typed {
            cut(canvas, x + 3, y, w - 4, "Search settings", plain(c.dim, c.field));
            return;
        }
        let style = plain(c.title, c.field);
        let (kept, tail) = text::ellipsized(&self.filter, w - 5);
        canvas.text(x + 3, y, kept, style);
        let mut caret = x + 3 + width::of_text(kept);
        if !tail.is_empty() {
            canvas.text(caret, y, tail, style);
            caret += width::of_text(tail);
        }
        if caret < x + w {
            canvas.text(caret, y, "▏", plain(c.accent, c.field));
        }
    }

    /// The sections down the left of `body`, those the search leaves something of.
    fn sections_down(&mut self, canvas: &mut Canvas<'_>, body: Rect, width: i32, c: Colors) {
        let current = self.shown.get(self.selected).map(|e| e.section);
        let mut y = body.y;
        let mut at = 0;
        while at < self.shown.len() && y < body.bottom() {
            let section = self.shown[at].section;
            let on = current == Some(section);
            let area = Rect::new(body.x + 1, y, width - 2, 1);
            let over = self.under_pointer(area);
            let bg = if over { c.hover } else { c.ground };
            let state = PartState { hover: over, current: on, ..PartState::default() };
            canvas.part(Part::Row(bg), area, state);
            fill(canvas, area, c.text, bg);
            if on {
                canvas.text(area.x, y, "▌", plain(c.accent, bg));
            }
            let style = TextStyle { fg: if on { c.title } else { c.text }, bg, bold: on };
            canvas.text_fit(area.x + 2, y, area.w - 2, &self.sections[section].title, style);
            self.presses.push((area, Press::Choose(at)));
            y += 1;
            while at < self.shown.len() && self.shown[at].section == section {
                at += 1;
            }
        }
        let line = Rect::new(body.x + width, body.y, 1, body.h);
        canvas.part(Part::Line(c.ground, c.border), line, PartState::default());
        for y in body.y..body.bottom() {
            canvas.text(body.x + width, y, "│", plain(c.border, c.ground));
        }
    }

    /// The keys at the left, as many as fit, and the draft's buttons at the right.
    fn foot_line(&mut self, canvas: &mut Canvas<'_>, line: Rect, c: Colors) {
        let mut right = line.right() - 1;
        if self.draft.is_some() {
            for (at, label, press) in [(1, "Cancel", Press::Cancel), (0, "Save", Press::Save)] {
                let wide = width::of_text(label) + 4;
                let area = Rect::new(right - wide, line.y, wide, 1);
                let on = self.foot == Some(at);
                let over = self.under_pointer(area);
                let back = if on {
                    c.accent
                } else if over {
                    c.lit
                } else {
                    c.track
                };
                let state = PartState { hover: over, focus: on, ..PartState::default() };
                canvas.part(Part::Button { ground: back, main: at == 0 }, area, state);
                caps(canvas, area.x, area.y, wide - 2, back, c.ground);
                // Save is the one the page asks for
                let fg = if on {
                    c.ink
                } else if at == 0 {
                    c.accent
                } else {
                    c.text
                };
                let fg = canvas.button_ink(at == 0, fg);
                let style = TextStyle { fg, bg: back, bold: on || at == 0 };
                canvas.text(area.x + 2, area.y, label, style);
                self.presses.push((area, press));
                right = area.x - 1;
            }
        }
        let searching = self.search && !self.filter.is_empty();
        let toggle = if searching { "Enter toggle" } else { "Space toggle" };
        let esc = match () {
            _ if searching => "Esc clear",
            _ if self.draft.is_some() => "Esc cancel",
            _ => "Esc close",
        };
        let save = if self.draft.is_some() { "Ctrl+S save" } else { "" };
        let mut x = line.x + 2;
        for says in ["↑↓ move", "←→ change", toggle, save, esc] {
            let wide = width::of_text(says);
            if wide == 0 || x + wide > right - 1 {
                continue;
            }
            canvas.text(x, line.y, says, plain(c.dim, c.ground));
            x += wide + 3;
        }
    }

    /// The settings on the right: the rows of the list in view.
    fn entries(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>, c: Colors) {
        let list = self.list;
        let height = usize::try_from(list.h).unwrap_or(0);
        self.lay_rows(list.w, false);
        self.follow_lists(cx);
        let value = self.value_line(cx);
        self.keep_in_view(height, value);
        self.scroll = self.scroll.min(self.rows.len().saturating_sub(height));
        let mut canvas = canvas.clipped(list);
        let canvas = &mut canvas;
        canvas.scrolls(list, self.scroll as i32);
        // what the pointer is on, as the rows are now
        let row_at = |y: i32| usize::try_from(y - list.y).ok().map(|r| r + self.scroll);
        let pointed = self.pointer.filter(|&(x, y)| list.contains(x, y));
        let lit = pointed.and_then(|(_, y)| self.rows.get(row_at(y)?)).and_then(|r| r.entry);
        let end = self.rows.len().min(self.scroll + height);
        for r in self.scroll..end {
            let y = list.y + (r - self.scroll) as i32;
            let Some(at) = self.rows[r].entry else { continue };
            let entry = self.shown[at];
            let part = self.is_setting_row(r);
            let chosen = part && at == self.selected && self.foot.is_none();
            let row = Rect::new(list.x, y, list.w, 1);
            let first = r == self.scroll || self.rows[r - 1].entry != Some(at);
            let bg = match () {
                _ if chosen => c.chosen,
                _ if part && lit == Some(at) => c.hover,
                _ => c.ground,
            };
            if part && (first || !self.is_setting_row(r - 1)) {
                let high = (r..end)
                    .take_while(|&r| self.rows[r].entry == Some(at) && self.is_setting_row(r))
                    .count();
                let area = Rect::new(list.x, y, list.w, high as i32);
                let hover = lit == Some(at);
                let state = PartState { hover, current: chosen, ..PartState::default() };
                canvas.part(Part::Row(bg), area, state);
                // all of it at once: what is laid on a later row reads what is behind it
                if bg != c.ground {
                    fill(canvas, area, c.text, bg);
                }
            }
            if bg != c.ground {
                fill(canvas, row, c.text, bg);
            }
            if chosen {
                canvas.text(row.x, y, "▌", plain(c.accent, bg));
            }
            if part {
                self.under.push((row, Press::Choose(at)));
            }
            let (x, room) = (list.x + 2, list.w - 3);
            match self.rows[r].kind {
                RowKind::Section => {
                    let style = TextStyle { fg: c.accent, bg, bold: true };
                    cut(canvas, x, y, room, &self.sections[entry.section].title, style);
                }
                RowKind::Title => {
                    let setting = &self.sections[entry.section].items[entry.item];
                    let beside = if matches!(setting.control, Control::List { .. })
                        || needs_row(setting, list.w)
                    {
                        list.right()
                    } else {
                        self.control(cx, canvas, entry, (list.right() - 1, y), bg, c)
                    };
                    let title = &self.sections[entry.section].items[entry.item].title;
                    let style =
                        TextStyle { fg: if chosen { c.title } else { c.text }, bg, bold: true };
                    cut(canvas, x, y, beside - x - 1, title, style);
                }
                RowKind::Control => {
                    let setting = &self.sections[entry.section].items[entry.item];
                    let right = (x + control_width(setting, list.w)).min(list.right() - 1);
                    self.control(cx, canvas, entry, (right, y), bg, c);
                }
                RowKind::Description(ref bytes) => {
                    let setting = &self.sections[entry.section].items[entry.item];
                    let line = setting.description.as_deref().map_or("", |d| &d[bytes.clone()]);
                    canvas.text(x, y, line, plain(c.dim, bg));
                }
                RowKind::Choices(line) => self.choice(cx, canvas, entry, line, y, bg, c),
                RowKind::Head | RowKind::Gap => {}
            }
        }
    }

    /// Whether row `r` of the list belongs to a setting, not to a section's head or a gap.
    fn is_setting_row(&self, r: usize) -> bool {
        !matches!(self.rows[r].kind, RowKind::Section | RowKind::Head | RowKind::Gap)
    }

    /// Which of its lines in view holds the chosen list's value; `None` when the wheel has
    /// taken the list elsewhere, or the chosen setting is no list.
    fn value_line(&self, cx: &View<'_, A>) -> Option<usize> {
        let entry = self.chosen()?;
        let Control::List { options, get, top, .. } = &self.setting(entry).control else {
            return None;
        };
        let now = get(cx.app).min(options.len().saturating_sub(1));
        now.checked_sub(*top).filter(|&line| line < LINES)
    }

    /// Scrolls each list to show its value, when that has changed since it was last looked at.
    fn follow_lists(&mut self, cx: &View<'_, A>) {
        for &Entry { section, item } in &self.shown {
            let control = &mut self.sections[section].items[item].control;
            let Control::List { options, get, top, seen, .. } = control else { continue };
            let now = get(cx.app).min(options.len().saturating_sub(1));
            if *seen != Some(now) {
                *seen = Some(now);
                *top = (*top).clamp(now.saturating_sub(LINES - 1), now);
            }
            *top = (*top).min(options.len().saturating_sub(LINES));
        }
    }

    /// One line of a list, with where the view is at the right of them.
    #[allow(clippy::too_many_arguments)]
    fn choice(
        &mut self,
        cx: &View<'_, A>,
        canvas: &mut Canvas<'_>,
        entry: Entry,
        line: usize,
        y: i32,
        bg: Color,
        c: Colors,
    ) {
        let setting = &self.sections[entry.section].items[entry.item];
        let Control::List { options, marks, get, top, .. } = &setting.control else { return };
        let option = top + line;
        let Some(name) = options.get(option) else { return };
        let longest = |all: &[String]| all.iter().map(|o| width::of_text(o)).max().unwrap_or(0);
        let marked = longest(marks);
        let marked = if marked > 0 { marked + 2 } else { 0 };
        let x = self.list.x + 2;
        let wide = (longest(options) + marked + 4).max(20).min(self.list.w - 10);
        let area = Rect::new(x, y, wide, 1);
        let current = option == get(cx.app).min(options.len() - 1);
        // the box of the whole list, laid with the first of its lines in view
        let shown = options.len().min(LINES);
        if line == 0 || y == self.list.y {
            let lines = Rect::new(x, y, wide, shown.saturating_sub(line) as i32);
            canvas.part(Part::Field(c.field), lines, PartState::default());
        }
        // the value is filled only in the chosen list: elsewhere it would compete with the choice
        let chosen = self.foot.is_none()
            && self
                .shown
                .get(self.selected)
                .is_some_and(|e| (e.section, e.item) == (entry.section, entry.item));
        let back = match () {
            _ if current && chosen => c.accent,
            _ if self.under_pointer(area) => c.lit,
            _ if current => c.track,
            _ => c.field,
        };
        let ink = match () {
            _ if current && chosen => c.ink,
            _ if current => c.accent,
            _ => c.text,
        };
        let hover = self.under_pointer(area);
        // the list's own ground first: the row's part would else lay the card's over the box
        fill(canvas, area, c.text, c.field);
        canvas.part(Part::Row(back), area, PartState { hover, ..PartState::default() });
        fill(canvas, area, ink, back);
        let style = TextStyle { fg: ink, bg: back, bold: current };
        let note = marks.get(option).map_or("", String::as_str);
        let room = wide - 4 - if note.is_empty() { 0 } else { width::of_text(note) + 2 };
        cut(canvas, x + 2, y, room, name, style);
        if !note.is_empty() {
            let fg = if current { ink } else { c.dim };
            canvas.text(area.right() - 2 - width::of_text(note), y, note, plain(fg, back));
        }
        self.presses.push((area, Press::Pick(entry, option)));

        let beside = area.right() + 1;
        let chevron = |canvas: &mut Canvas<'_>, sign| {
            let part = Part::Mark { sign, ink: c.dim, ground: bg };
            canvas.part(part, Rect::new(beside, y, 1, 1), PartState::default());
        };
        if line == 0 && *top > 0 {
            chevron(canvas, Sign::ChevronUp);
            canvas.text(beside, y, "▲", plain(c.dim, bg));
        }
        if line + 1 == shown && top + shown < options.len() {
            chevron(canvas, Sign::ChevronDown);
            canvas.text(beside, y, "▼", plain(c.dim, bg));
        }
        if line == usize::from(shown > 1) && options.len() > shown {
            self.number.clear();
            // a String takes any write
            let _ = write!(self.number, "{}/{}", get(cx.app) + 1, options.len());
            canvas.text(beside, y, &self.number, plain(c.dim, bg));
        }
    }

    /// Draws a setting's control ending before `right`, and says where it starts.
    fn control(
        &mut self,
        cx: &View<'_, A>,
        canvas: &mut Canvas<'_>,
        entry: Entry,
        (right, y): (i32, i32),
        under: Color,
        c: Colors,
    ) -> i32 {
        let width = control_width(&self.sections[entry.section].items[entry.item], self.list.w);
        let pointer = self.pointer;
        let over = |area: Rect| pointer.is_some_and(|(x, y)| area.contains(x, y));
        match &self.sections[entry.section].items[entry.item].control {
            // a switch: the knob at the left of a grey track, at the right of the accent
            Control::Toggle { get, .. } => {
                let on = get(cx.app);
                let area = Rect::new(right - 5, y, 5, 1);
                let back = match (on, over(area)) {
                    (true, false) => c.accent,
                    (true, true) => c.accent.faded(c.title, 0.3),
                    (false, false) => c.track,
                    (false, true) => c.lit,
                };
                let part = Part::Mark { sign: Sign::Switch(on), ink: c.title, ground: back };
                let state = PartState { hover: over(area), ..PartState::default() };
                canvas.part(part, area, state);
                caps(canvas, area.x, y, 3, back, under);
                let knob = if on { c.ink } else { c.title };
                canvas.text(area.x + if on { 3 } else { 1 }, y, "●", plain(knob, back));
                self.presses.push((area, Press::Flip(entry)));
                area.x
            }
            Control::Choice { options, get, .. } => {
                let current = get(cx.app).min(options.len().saturating_sub(1));
                let strip = strip_width(options);
                // on a row of its own it has the whole width
                let limit =
                    if needs_row(&self.sections[entry.section].items[entry.item], self.list.w) {
                        self.list.w - 3
                    } else {
                        (self.list.w / 2).max(24).min(self.list.w - 3)
                    };
                if strip > limit {
                    let value = options.get(current).map_or("", String::as_str);
                    let ends = [
                        (current > 0, Press::Cycle(entry, current, false)),
                        (current + 1 < options.len(), Press::Cycle(entry, current, true)),
                    ];
                    let at = (right - width, y);
                    cycler(canvas, &mut self.presses, pointer, value, at, width, under, ends, c);
                    return right - width;
                }
                let start = right - strip;
                let track = Rect::new(start, y, strip, 1);
                canvas.part(Part::Trough(c.track), track, PartState::default());
                caps(canvas, start, y, strip - 2, c.track, under);
                let mut x = start + 1;
                for (i, option) in options.iter().enumerate() {
                    let area = Rect::new(x, y, width::of_text(option) + 2, 1);
                    let on = i == current;
                    let back = match () {
                        _ if on => c.accent,
                        _ if over(area) => c.lit,
                        _ => c.track,
                    };
                    // the end segments have their cap with them
                    let caps = (i32::from(i == 0), i32::from(i + 1 == options.len()));
                    let piece = Rect::new(area.x - caps.0, y, area.w + caps.0 + caps.1, 1);
                    let state =
                        PartState { hover: over(area), current: on, ..PartState::default() };
                    canvas.part(Part::Segment(back), piece, state);
                    fill(canvas, area, c.text, back);
                    let fg = if on { c.ink } else { c.text };
                    // in the middle of what is drawn, with the caps
                    let spare = piece.w - width::of_text(option);
                    let by = (piece.x - x - 1) as f32 + spare as f32 / 2.0;
                    let style = TextStyle { fg, bg: back, bold: on };
                    canvas.text_by((x + 1, by), y, option, style);
                    // the caps beside the end segments take their colour
                    if i == 0 {
                        canvas.text(start, y, "▐", plain(back, under));
                    }
                    if i + 1 == options.len() {
                        canvas.text(area.right(), y, "▌", plain(back, under));
                    }
                    self.presses.push((area, Press::Pick(entry, i)));
                    x = area.right();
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
                let ends = [
                    (now > *min, Press::Step(entry, false)),
                    (now < *max, Press::Step(entry, true)),
                ];
                // a value from outside the range may be wider than the range's ends
                let room = (self.list.w - 3).max(7);
                let width = width.max(width::of_text(&self.number) + 6).min(room);
                let at = (right - width, y);
                let value = &self.number;
                cycler(canvas, &mut self.presses, pointer, value, at, width, under, ends, c);
                right - width
            }
            Control::Action { label, .. } => {
                let area = Rect::new(right - width, y, width, 1);
                let chosen = self.shown.get(self.selected).is_some_and(|e| {
                    (e.section, e.item) == (entry.section, entry.item) && self.foot.is_none()
                });
                let back = match () {
                    _ if chosen => c.accent,
                    _ if over(area) => c.lit,
                    _ => c.track,
                };
                let state = PartState { hover: over(area), focus: chosen, ..PartState::default() };
                canvas.part(Part::Button { ground: back, main: false }, area, state);
                caps(canvas, area.x, y, width - 2, back, under);
                let fg = canvas.button_ink(false, if chosen { c.ink } else { c.title });
                let style = TextStyle { fg, bg: back, bold: chosen };
                cut(canvas, area.x + 2, y, width - 4, label, style);
                self.presses.push((area, Press::Run(entry)));
                area.x
            }
            Control::List { .. } => right,
        }
    }
}

/// ‹ value › on a track, `width` wide from `(x, y)`, the value in its middle. Each arrow says
/// whether it leads anywhere and what a press on it does.
#[allow(clippy::too_many_arguments)]
fn cycler(
    canvas: &mut Canvas<'_>,
    presses: &mut Vec<(Rect, Press)>,
    pointer: Option<(i32, i32)>,
    value: &str,
    (x, y): (i32, i32),
    width: i32,
    under: Color,
    ends: [(bool, Press); 2],
    c: Colors,
) {
    canvas.part(Part::Trough(c.track), Rect::new(x, y, width, 1), PartState::default());
    caps(canvas, x, y, width - 2, c.track, under);
    let style = TextStyle { fg: c.title, bg: c.track, bold: true };
    let spare = width - 6 - width::of_text(value);
    if spare < 0 {
        cut(canvas, x + 3, y, width - 6, value, style);
    } else {
        // its cells are half a column too far right where an odd number is left over
        let by = if spare % 2 == 0 { 0.0 } else { -0.5 };
        canvas.text_by((x + 3 + (spare + 1) / 2, by), y, value, style);
    }
    let arrows = [(x, " ‹ ", Sign::ChevronLeft), (x + width - 3, " › ", Sign::ChevronRight)];
    for ((leads, press), (at, arrow, sign)) in ends.into_iter().zip(arrows) {
        let area = Rect::new(at, y, 3, 1);
        let over = leads && pointer.is_some_and(|(x, y)| area.contains(x, y));
        let back = if over { c.accent } else { c.track };
        let fg = match () {
            _ if over => c.ink,
            _ if leads => c.title,
            _ => c.lit,
        };
        let state = PartState { hover: over, disabled: !leads, ..PartState::default() };
        // a piece of the track, so that the stepper is one
        canvas.part(Part::Segment(back), area, state);
        let fg = match () {
            _ if !canvas.has_shapes() => fg,
            _ if leads => canvas.button_ink(false, fg),
            _ => c.dim,
        };
        // elsewhere the character is enough of a sign
        if canvas.has_icons() {
            let mark = Part::Mark { sign, ink: fg, ground: back };
            canvas.part(mark, area, PartState::default());
        }
        // the cap at its outer edge stays
        let inner = Rect::new(if at == x { at + 1 } else { at }, y, 2, 1);
        fill(canvas, inner, fg, back);
        if over {
            let cap = if at == x { (at, "▐") } else { (at + 2, "▌") };
            canvas.text(cap.0, y, cap.1, plain(back, under));
        }
        canvas.text(at + 1, y, &arrow[1..arrow.len() - 1], plain(fg, back));
        presses.push((area, press));
    }
}
