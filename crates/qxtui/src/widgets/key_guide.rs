//! What the keys typed so far go on to, in a panel along the bottom of the screen.

use std::fmt::Write as _;

use crate::core::canvas::{Canvas, Part, PartState};
use crate::core::theme::ThemeRole;
use crate::core::{App, Flags, Overlay, Styled, View, Widget};
use crate::render::frame::{self, BoxStyle};
use crate::render::text::ellipsized;
use crate::render::{Cell, TextStyle, width};
use crate::{Color, Rect};

/// A next key: its name as shown, what it does, and whether it leads to more keys.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyEntry {
    pub key: String,
    pub label: String,
    pub group: bool,
}

/// Each next key and what it does, a group of further keys marked "+", in columns read down.
/// An app opens it with [`crate::core::Ui::open`] when a key chord waits for its next key, and
/// changes it through `get_mut` as keys come. It takes no key and no press, and covers only
/// its box.
#[derive(Debug)]
pub struct KeyGuide {
    /// The keys typed so far, in its frame.
    pub title: String,
    /// Changed through [`KeyGuide::show`], which measures them: a frame lists them without
    /// reading every one again.
    entries: Vec<KeyEntry>,
    /// The widest key, and the widest label with its group's mark, in columns.
    widest: (i32, i32),
    /// Rows kept free at the bottom of the screen, say for a status line.
    pub bottom_inset: i32,
    /// The widest a label is shown before it is cut short.
    pub max_label_width: i32,
    /// Where text is put together, kept so that a paint allocates nothing.
    scratch: String,
}

/// Where the box is and how the entries are laid out in it.
struct Measured {
    area: Rect,
    columns: usize,
    rows: usize,
    key: i32,
    column: i32,
}

impl KeyGuide {
    pub fn new(title: impl Into<String>, entries: Vec<KeyEntry>) -> Self {
        Self {
            title: title.into(),
            widest: widest(&entries),
            entries,
            bottom_inset: 0,
            max_label_width: 28,
            scratch: String::new(),
        }
    }

    /// What it lists.
    pub fn entries(&self) -> &[KeyEntry] {
        &self.entries
    }

    /// Lists `entries` from now on, and hands back the ones it listed.
    pub fn show(&mut self, entries: Vec<KeyEntry>) -> Vec<KeyEntry> {
        self.widest = widest(&entries);
        std::mem::replace(&mut self.entries, entries)
    }

    fn laid(&self, screen: Rect) -> Option<Measured> {
        if screen.w < 12 || screen.h < 4 || self.entries.is_empty() {
            return None;
        }
        let (key, marked) = self.widest;
        let (key, label) = (key.max(1), marked.min(self.max_label_width).max(1));
        // a cell of the scene at each side
        let w = screen.w - 2;
        // the key, " → ", the label and a gap to the next column
        let column = key.saturating_add(label).saturating_add(6);
        let count = i32::try_from(self.entries.len()).unwrap_or(i32::MAX);
        let columns = ((w - 4 + 3) / column).min(count).max(1);
        let most = screen.h.saturating_sub(self.bottom_inset).saturating_sub(4).max(1);
        let rows = ((count - 1) / columns + 1).min(most);
        let below = screen.bottom().saturating_sub(self.bottom_inset);
        let y = below.saturating_sub(rows.saturating_add(2)).max(screen.y);
        Some(Measured {
            area: Rect::new(screen.x + 1, y, w, rows.saturating_add(2)),
            columns: columns as usize,
            rows: rows as usize,
            key,
            column,
        })
    }
}

fn widest(entries: &[KeyEntry]) -> (i32, i32) {
    entries.iter().fold((0, 0), |(key, label), entry| {
        let marked = width::of_text(&entry.label).saturating_add(i32::from(entry.group));
        (key.max(width::of_text(&entry.key)), label.max(marked))
    })
}

impl Styled for KeyGuide {}

impl<A: App> Widget<A> for KeyGuide {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { as_painted: true, ..Flags::default() }
    }

    fn overlay(&self) -> Overlay {
        Overlay { animates: false, ..Overlay::default() }
    }

    fn overlay_box(&self, _cx: &View<'_, A>, screen: Rect) -> Option<Rect> {
        Some(self.laid(screen).map_or(Rect::new(0, 0, 0, 0), |m| m.area))
    }

    fn hit_test(&self, _cx: &View<'_, A>, _x: i32, _y: i32) -> bool {
        false
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let Some(at) = self.laid(cx.rect()) else { return };
        let theme = canvas.theme();
        let (panel, text) = (theme.panel_bg, theme.text);
        let (accent, dim, border) = (theme.accent, theme.dim, theme.border);
        let (title, group) = (theme.title, theme.named("KeyGuideGroup", ThemeRole::Title));
        let area = at.area;
        // before the cells are filled: the box under the band is the overlay's own
        if !self.title.is_empty() {
            let band = Part::TitleBar(theme.overlay_ground());
            canvas.part(band, area, PartState::default());
        }
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                if let Some(cell) = canvas.cell(x, y) {
                    *cell = Cell::new(' ', text, panel);
                }
            }
        }
        let look = |fg: Color, bold| TextStyle { fg, bg: panel, bold };
        self.scratch.clear();
        if !self.title.is_empty() {
            let _ = write!(self.scratch, " {} ", self.title);
        }
        // where it is written: it has blanks of its own
        let framed = (!self.scratch.is_empty()).then_some((self.scratch.as_str(), frame::TITLE));
        canvas.frame_clipped(area, &BoxStyle::ROUNDED, Some(border), framed, Some(title));
        // nothing past the border and its margin
        let inside = Rect::new(area.x + 2, area.y + 1, area.w - 4, area.h - 2);
        let shown = self.entries.len().min(at.columns * at.rows);
        let cut = shown < self.entries.len();
        let place = |i: usize| {
            let (column, row) = ((i / at.rows) as i32, (i % at.rows) as i32);
            let x = area.x.saturating_add(2).saturating_add(column.saturating_mul(at.column));
            (x, area.y + 1 + row)
        };
        for (i, entry) in self.entries.iter().take(shown - usize::from(cut)).enumerate() {
            let ((x, y), wide) = (place(i), width::of_text(&entry.key));
            // a blank at either side, the first of them in the margin
            let cap = Rect::new(x.saturating_add(at.key - wide - 1), y, wide + 2, 1);
            if wide > 0 && cap.right() <= inside.right() {
                canvas.part(Part::Cap { ground: panel, on: panel }, cap, PartState::default());
                canvas.key_signs(cap.x + 1, y, &entry.key, accent, panel);
            }
        }
        let mut canvas = canvas.clipped(inside);
        for (i, entry) in self.entries.iter().take(shown).enumerate() {
            let (x, y) = place(i);
            let mut put = |x, line: &str, style| canvas.text(x, y, line, style);
            if cut && i == shown - 1 {
                self.scratch.clear();
                let _ = write!(self.scratch, "… {} more", self.entries.len() - shown + 1);
                put(x, &self.scratch, look(dim, false));
                break;
            }
            // keys line up on their right
            let key_x = x.saturating_add(at.key - width::of_text(&entry.key));
            put(key_x, &entry.key, look(accent, true));
            put(x.saturating_add(at.key + 1), "→", look(dim, false));
            self.scratch.clear();
            if entry.group {
                self.scratch.push('+');
            }
            self.scratch.push_str(&entry.label);
            let room = (at.column - at.key - 6).max(1);
            let (head, tail) = ellipsized(&self.scratch, room);
            let fg = if entry.group { group } else { text };
            let label_x = x.saturating_add(at.key + 3);
            put(label_x, head, look(fg, false));
            put(label_x.saturating_add(width::of_text(head)), tail, look(fg, false));
        }
    }
}

#[cfg(test)]
mod tests;
