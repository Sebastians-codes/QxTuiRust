//! A tree of nodes that open and close, with a cursor, a selection of several and a scrollbar.
//!
//! The app names each node with a key of its own. The rows in view are kept as a list that
//! opening, closing and loading change in place, so that painting and scrolling cost what is on
//! screen and not what the tree holds. The cursor and the selection are nodes, and stay on them
//! whatever happens to the rows above.

mod model;

use std::any::Any;
use std::hash::Hash;

use crate::Color;
use crate::core::canvas::Canvas;
use crate::core::theme::ThemeRole;
use crate::core::{App, Cx, Styled, View, Widget};
use crate::render::{TextStyle, width};
use crate::terminal::keys::{Key, KeyEvent};
use crate::widgets::vscroll::{self, Scroll, Track};
use model::Model;
pub use model::TreeItem;

/// Dark ink on the accent and title backgrounds.
const DARK: Color = Color::palette(232);

/// What a tree says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeEvent<K> {
    /// Enter, or a double click, on a leaf.
    Activated(K),
    /// A double click on any node.
    DoubleClicked(K),
    /// A node was opened or closed by the user.
    Toggled(K),
    /// The user moved the cursor.
    SelectionChanged(K),
}

type Detail<K> = Box<dyn Fn(&dyn Any, &K, &mut String)>;

/// See the module.
pub struct TreeView<K> {
    model: Model<K>,
    /// The first row shown.
    offset: i32,
    detail: Option<Detail<K>>,
    /// The last row's detail, kept for its room.
    detail_text: String,
    pub show_scrollbar: bool,
    /// Rows inside a selected folder are marked too.
    pub mark_descendants: bool,
    /// Space opens and closes the node under the cursor.
    pub space_toggles: bool,
    /// The cursor's row shows, quieter, while the tree has no focus too.
    pub cursor_visible_unfocused: bool,
    /// Shown faint when there are no rows.
    pub empty_text: Option<String>,
    /// Rows kept between the cursor and the top or bottom edge as it moves.
    pub scroll_off: i32,
    /// Moving the cursor leaves a selection of more than the cursor's row as it is.
    pub sticky_selection: bool,
}

impl<K: Clone + Eq + Hash + 'static> TreeView<K> {
    pub fn new(root: TreeItem<K>) -> Self {
        Self {
            model: Model::new(root, true),
            offset: 0,
            detail: None,
            detail_text: String::new(),
            show_scrollbar: true,
            mark_descendants: true,
            space_toggles: true,
            cursor_visible_unfocused: false,
            empty_text: None,
            scroll_off: 0,
            sticky_selection: false,
        }
    }

    /// Without the root's own row: its children are the top level, and always shown.
    pub fn without_root(mut self) -> Self {
        self.model.set_show_root(false);
        self
    }

    /// Right-aligned text per row, painted dim; the label makes room for it. `write` leaves
    /// the string empty for none.
    pub fn detail<A: 'static>(mut self, write: impl Fn(&A, &K, &mut String) + 'static) -> Self {
        self.detail = Some(Box::new(move |app: &dyn Any, key: &K, out: &mut String| {
            if let Some(app) = app.downcast_ref::<A>() {
                write(app, key, out);
            }
        }));
        self
    }

    /// A new tree in place of the old: cursor, selection and scroll start over.
    pub fn set_root(&mut self, root: TreeItem<K>) {
        self.model = Model::new(root, self.model.show_root());
        self.offset = 0;
    }

    /// The children of `key` from now on. The cursor and the selection stay on their keys; one
    /// that is gone hands the cursor to the next of its siblings, else the one before, else
    /// its parent.
    pub fn set_children(&mut self, key: &K, items: impl IntoIterator<Item = TreeItem<K>>) {
        self.model.set_children(key, items);
    }

    pub fn set_label(&mut self, key: &K, label: &str) {
        self.model.set_label(key, label);
    }

    /// Opens or closes a node; true if that changed it. Closing takes what it hides out of
    /// the selection, and selects the node itself when that was all of it.
    pub fn set_expanded(&mut self, key: &K, expanded: bool) -> bool {
        self.model.set_expanded(key, expanded)
    }

    /// `None` for a key the tree has not.
    pub fn is_expanded(&self, key: &K) -> Option<bool> {
        self.model.is_expanded(key)
    }

    /// The rows there are.
    pub fn len(&self) -> usize {
        self.model.rows().len()
    }

    pub fn is_empty(&self) -> bool {
        self.model.rows().is_empty()
    }

    /// The first row shown.
    pub fn offset(&self) -> i32 {
        self.offset
    }

    /// The keys of the rows, top to bottom.
    pub fn visible(&self) -> impl Iterator<Item = &K> {
        self.model.rows().iter().map(|&node| self.model.key(node))
    }

    /// The node under the cursor.
    pub fn selected(&self) -> Option<&K> {
        self.model.cursor().map(|node| self.model.key(node))
    }

    /// The node at a row of the widget.
    pub fn node_at(&self, y: i32) -> Option<&K> {
        let row = usize::try_from(y).ok()?.checked_add(usize::try_from(self.offset).ok()?)?;
        self.model.rows().get(row).map(|&node| self.model.key(node))
    }

    /// Adds a node to the selection or takes it out, the cursor staying. A node not in view
    /// of the tree (under a closed one) is left alone.
    pub fn set_marked(&mut self, key: &K, marked: bool) {
        self.model.set_marked(key, marked);
    }

    pub fn is_marked(&self, key: &K) -> bool {
        self.model.is_marked(key)
    }

    /// Selects exactly these, the cursor on the last of them.
    pub fn select_nodes<'a>(&mut self, keys: impl IntoIterator<Item = &'a K>) {
        self.model.select_nodes(keys);
    }

    pub fn clear_selection(&mut self) {
        self.model.clear_selection();
    }

    /// The selected nodes, top to bottom, without what lies inside another of them; the
    /// cursor's when none is selected.
    pub fn selected_roots(&self) -> Vec<K> {
        self.model.selected_roots()
    }

    /// The selected nodes with all that lies under each, open or not.
    pub fn selected_nodes(&self) -> Vec<K> {
        self.model.selected_nodes()
    }

    /// The columns and rows that show every row whole, of the first `scan_rows` rows.
    pub fn content_size<A: 'static>(&mut self, app: &A, scan_rows: usize) -> (i32, i32) {
        let rows = self.model.rows();
        let mut widest = match &self.empty_text {
            Some(empty) if rows.is_empty() && !empty.is_empty() => width::of_text(empty) + 2,
            _ => 1,
        };
        for &node in rows.iter().take(scan_rows) {
            let (depth, seen) = (self.model.depth(node), self.model.node(node));
            let mut row = depth.saturating_mul(2).saturating_add(2 + width::of_text(&seen.label));
            self.detail_text.clear();
            if let Some(detail) = &self.detail {
                detail(app, &seen.key, &mut self.detail_text);
            }
            if !self.detail_text.is_empty() {
                // a gap, then it
                row = row.saturating_add(2 + width::of_text(&self.detail_text));
            }
            widest = widest.max(row);
        }
        let rows = i32::try_from(rows.len()).unwrap_or(i32::MAX);
        (widest.saturating_add(i32::from(self.show_scrollbar)), rows.max(1))
    }

    /// Puts row `row` at the top, as far as the rows go.
    pub fn scroll_to<A: App>(&mut self, cx: &mut Cx<'_, A, TreeEvent<K>>, row: i32) {
        self.offset = row.clamp(0, self.last_offset(cx.ui.rect().h));
        cx.ui.repaint();
    }

    pub fn scroll_by<A: App>(&mut self, cx: &mut Cx<'_, A, TreeEvent<K>>, rows: i32) {
        self.scroll_to(cx, self.offset.saturating_add(rows));
    }

    /// Moves the cursor to a node in view of the tree and selects it alone; the view follows,
    /// with a little above it where there is room.
    pub fn scroll_to_node<A: App>(&mut self, cx: &mut Cx<'_, A, TreeEvent<K>>, key: &K) {
        let Some(row) = self.model.move_to_key(key) else { return };
        let row = i32::try_from(row).unwrap_or(i32::MAX);
        let height = cx.ui.rect().h;
        if row < self.offset || row >= self.offset.saturating_add(height) {
            self.offset = (row - (height / 3).max(0)).max(0);
        }
        cx.ui.repaint();
    }

    /// Moves the cursor `rows` down and leaves the selection as it is.
    pub fn move_cursor_by<A: App>(&mut self, cx: &mut Cx<'_, A, TreeEvent<K>>, rows: i32) {
        let row = self.model.cursor_row().map_or(0, |row| row as i64);
        self.move_cursor(cx, row + i64::from(rows), false);
    }

    /// What a key does to the focused tree; `false` for a key that is not its.
    pub fn handle_key<A: App>(&mut self, cx: &mut Cx<'_, A, TreeEvent<K>>, key: &KeyEvent) -> bool {
        let Some(row) = self.model.cursor_row() else { return false };
        let node = self.model.rows()[row];
        let (parent, open) = {
            let seen = self.model.node(node);
            (seen.has_children(), seen.expanded)
        };
        let row = row as i64;
        let page = i64::from(cx.ui.rect().h.saturating_sub(1).max(1));
        match key.key {
            Key::Down => self.move_cursor(cx, row + 1, true),
            Key::Up => self.move_cursor(cx, row - 1, true),
            Key::Left if parent && open => self.toggle(cx, node),
            Key::Left => {
                if let Some(up) = self.model.parent_row(row as usize) {
                    self.move_cursor(cx, up as i64, true);
                }
            }
            Key::Right if parent && !open => self.toggle(cx, node),
            Key::Right => {
                // an open folder's first child is the next row
                if parent {
                    self.move_cursor(cx, row + 1, true);
                }
            }
            Key::Home => self.move_cursor(cx, 0, true),
            Key::End => self.move_cursor(cx, i64::MAX, true),
            Key::PageDown => self.move_cursor(cx, row + page, true),
            Key::PageUp => self.move_cursor(cx, row - page, true),
            Key::Enter if parent => self.toggle(cx, node),
            Key::Enter => cx.ui.emit(TreeEvent::Activated(self.model.key(node).clone())),
            Key::Space if self.space_toggles => self.toggle(cx, node),
            _ => return false,
        }
        true
    }

    /// Opens or closes a node with children, as the user does.
    fn toggle<A: App>(&mut self, cx: &mut Cx<'_, A, TreeEvent<K>>, node: u32) {
        let seen = self.model.node(node);
        if !seen.has_children() {
            return;
        }
        let open = seen.expanded;
        self.model.expand(node, !open);
        cx.ui.emit(TreeEvent::Toggled(self.model.key(node).clone()));
        self.ensure_visible(cx);
    }

    /// Moves the cursor to `row`, held inside the rows, and tells of it if it moved. With
    /// `select` the row is the selection from now on, unless a sticky one stands.
    fn move_cursor<A: App>(&mut self, cx: &mut Cx<'_, A, TreeEvent<K>>, row: i64, select: bool) {
        let select = select && !(self.sticky_selection && !self.model.selection_is_the_cursor());
        let Some(node) = self.model.move_to_row(row, select) else { return };
        cx.ui.emit(TreeEvent::SelectionChanged(self.model.key(node).clone()));
        self.ensure_visible(cx);
    }

    fn ensure_visible<A: App>(&mut self, cx: &mut Cx<'_, A, TreeEvent<K>>) {
        let height = cx.ui.rect().h;
        let margin = self.scroll_off.clamp(0, (height.saturating_sub(1) / 2).max(0));
        let row = self.model.cursor_row().map_or(0, |row| i32::try_from(row).unwrap_or(i32::MAX));
        if row < self.offset.saturating_add(margin) {
            self.offset = row.saturating_sub(margin);
        } else if row >= self.offset.saturating_add(height).saturating_sub(margin) {
            self.offset = row.saturating_sub(height).saturating_add(margin + 1);
        }
        self.offset = self.offset.clamp(0, self.last_offset(height));
        cx.ui.repaint();
    }

    /// The offset that shows the last row at the bottom.
    fn last_offset(&self, height: i32) -> i32 {
        i32::try_from(self.model.rows().len()).unwrap_or(i32::MAX).saturating_sub(height).max(0)
    }
}

impl<K> Styled for TreeView<K> {}

impl<A: App, K: Clone + Eq + Hash + 'static> Widget<A> for TreeView<K> {
    type Event = TreeEvent<K>;

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let (width, height) = (canvas.width(), canvas.height());
        if width <= 0 || height <= 0 {
            return;
        }
        // TODO the Ui's focus
        let focused = false;
        let theme = cx.theme();
        canvas.fill(Color::DEFAULT);

        let total = i32::try_from(self.model.rows().len()).unwrap_or(i32::MAX);
        let content = (width - i32::from(self.show_scrollbar)).max(1);
        self.offset = self.offset.clamp(0, self.last_offset(height));
        if total == 0
            && let Some(empty) = &self.empty_text
        {
            let style = TextStyle { fg: theme.get(ThemeRole::Faint), ..TextStyle::default() };
            canvas.text(2, 0, empty, style);
        }

        let accent = theme.get(ThemeRole::Accent);
        let panel = theme.get(ThemeRole::PanelBg);
        // a theme that leaves the background to the terminal still needs a fill for selected rows
        let set_bg = if panel.is_default() { theme.get(ThemeRole::Faint) } else { panel };
        let cursor = self.model.cursor();
        // the depth of the outermost selected folder the row is inside, seen from above the view
        let first = usize::try_from(self.offset).unwrap_or(0);
        let mut inside = match self.model.rows().get(first) {
            Some(&node) if self.mark_descendants => self.model.marked_above(node),
            _ => None,
        };

        let shown = usize::try_from(height).unwrap_or(0);
        for (y, &index) in (0..).zip(self.model.rows().iter().skip(first).take(shown)) {
            let node = self.model.node(index);
            let depth = self.model.depth(index);
            if inside.is_some_and(|folder| depth <= folder) {
                inside = None;
            }
            let selected = node.marked;
            let implied = !selected && inside.is_some();
            if selected && inside.is_none() && self.mark_descendants {
                inside = Some(depth);
            }

            let current = cursor == Some(index);
            let bar = current && (focused || self.cursor_visible_unfocused);
            let bar_bg = if focused { accent } else { theme.get(ThemeRole::Border) };
            let row_bg = if bar {
                bar_bg
            } else if selected {
                set_bg
            } else {
                Color::DEFAULT
            };
            if !row_bg.is_default() {
                canvas.fill_rect(crate::Rect::new(0, y, content, 1), row_bg);
            }
            let indent = depth.saturating_mul(2);
            // the edge marker sits left of the glyph; at depth 0 the glyph is in column 0, so
            // the fill and the accent name carry it alone
            if selected && !bar && depth > 0 {
                canvas.text(0, y, "▌", TextStyle { fg: accent, bg: set_bg, bold: false });
            } else if implied && !bar {
                canvas.text(0, y, "▏", TextStyle { fg: accent, ..TextStyle::default() });
            }

            let (glyph, role) = if node.has_children() {
                (if node.expanded { "▾" } else { "▸" }, ThemeRole::Accent)
            } else {
                (node.glyph.as_deref().unwrap_or("·"), node.glyph_role.unwrap_or(ThemeRole::Faint))
            };
            let fg = if bar {
                DARK
            } else if selected && role == ThemeRole::Faint {
                theme.get(ThemeRole::Dim)
            } else {
                theme.get(role)
            };
            canvas.text(indent, y, glyph, TextStyle { fg, bg: row_bg, bold: false });

            let fg = if bar {
                DARK
            } else if selected {
                accent
            } else {
                let plain = if current { ThemeRole::Title } else { ThemeRole::Text };
                theme.get(node.role.unwrap_or(plain))
            };
            self.detail_text.clear();
            if let Some(detail) = &self.detail {
                detail(cx.app, &node.key, &mut self.detail_text);
            }
            let detail_width = if self.detail_text.is_empty() {
                0
            } else {
                width::of_text(&self.detail_text).saturating_add(1)
            };
            let room = content.saturating_sub(indent).saturating_sub(2 + detail_width).max(0);
            let style = TextStyle { fg, bg: row_bg, bold: current || selected };
            canvas.text_fit(indent.saturating_add(2), y, room, &node.label, style);
            if detail_width > 0 {
                let fg = if bar { DARK } else { theme.get(ThemeRole::Dim) };
                let style = TextStyle { fg, bg: row_bg, bold: false };
                canvas.text(content.saturating_sub(detail_width), y, &self.detail_text, style);
            }
        }

        if self.show_scrollbar {
            let thumb = theme.get(if focused { ThemeRole::Accent } else { ThemeRole::Dim });
            vscroll::draw(
                canvas,
                width - 1,
                Track { top: 0, height },
                Scroll { offset: self.offset, visible: height, total },
                thumb,
                theme.get(ThemeRole::Faint),
                theme.scrollbar,
            );
        }
    }
}

#[cfg(test)]
mod tests;
