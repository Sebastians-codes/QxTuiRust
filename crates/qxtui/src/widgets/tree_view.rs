//! A tree of nodes that open and close, with a cursor, a selection of several and a scrollbar.
//!
//! The app names each node with a key of its own. The rows in view are kept as a list that
//! opening, closing and loading change in place, so that painting and scrolling cost what is on
//! screen and not what the tree holds. The cursor and the selection are nodes, and stay on them
//! whatever happens to the rows above.

mod model;

use crate::core::canvas::{Part, PartState, lit};
use std::any::Any;
use std::hash::Hash;
use std::time::Duration;

use crate::anim::AnimId;
use crate::core::canvas::Canvas;
use crate::core::theme::ThemeRole;
use crate::core::{App, Cx, Drag, DragData, DropEffect, Flags, Lift, Styled, View, Widget};
use crate::render::{TextStyle, width};
use crate::terminal::keys::{Key, KeyEvent};
use crate::terminal::{MouseEvent, MouseKind};
use crate::widgets::vscroll::{self, Grab, Scroll, Track};
use crate::{Color, Point, Rect};
use model::Model;
pub use model::TreeItem;

/// How long a drag rests on a closed folder before it opens.
const REST: Duration = Duration::from_millis(600);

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
    /// Nodes of a tree with this key were dropped `onto` a node, or below the last row. A
    /// drag of anything else is for [`TreeView::on_drop`].
    Dropped { keys: Vec<K>, onto: Option<K>, effect: DropEffect },
}

type Detail<K> = Box<dyn Fn(&dyn Any, &K, &mut String)>;
type Source<K> = Box<dyn Fn(&dyn Any, &[K]) -> Option<DragData>>;
type Over<K> = Box<dyn Fn(&dyn Any, &Drag, Option<&K>) -> DropEffect>;
type Take<K> = Box<dyn Fn(&mut dyn Any, &Drag, Option<&K>, DropEffect)>;

/// See the module.
pub struct TreeView<K> {
    model: Model<K>,
    /// The first row shown.
    offset: i32,
    detail: Option<Detail<K>>,
    source: Option<Source<K>>,
    over: Option<Over<K>>,
    take: Option<Take<K>>,
    /// The node a drop would land on now.
    drop: Option<K>,
    /// The node a drag is over, and the timer that opens it if it is a closed folder.
    resting: Option<K>,
    rest_timer: Option<AnimId>,
    /// The press a drag may yet come of, in cells.
    armed: Option<Point>,
    /// A node pressed among several selected, to be left alone selected if no drag comes.
    collapse_to: Option<K>,
    /// The scrollbar's thumb, while the button holds it.
    grab: Option<Grab>,
    /// The pointer was on the scrollbar at the last paint.
    on_bar: bool,
    /// Whether the folder arrows were last painted as shapes, which reach into the column
    /// after their own.
    drawn: bool,
    /// The row the last paint lit under the pointer.
    lit: Option<i32>,
    /// The row the light was on before.
    left: Option<i32>,
    /// The first row the last paint showed.
    painted_offset: i32,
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
    /// The row under the pointer is softly lit.
    pub highlight_hover_row: bool,
    /// A closed folder a drag rests on this long opens, so a drop can reach inside. Zero
    /// leaves it shut.
    pub drag_expand_delay: Duration,
}

impl<K: Clone + Eq + Hash + 'static> TreeView<K> {
    pub fn new(root: TreeItem<K>) -> Self {
        Self {
            model: Model::new(root, true),
            offset: 0,
            detail: None,
            source: None,
            over: None,
            take: None,
            drop: None,
            resting: None,
            rest_timer: None,
            armed: None,
            collapse_to: None,
            grab: None,
            on_bar: false,
            drawn: false,
            lit: None,
            left: None,
            painted_offset: 0,
            detail_text: String::new(),
            show_scrollbar: true,
            mark_descendants: true,
            space_toggles: true,
            cursor_visible_unfocused: false,
            empty_text: None,
            scroll_off: 0,
            sticky_selection: false,
            highlight_hover_row: true,
            drag_expand_delay: REST,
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

    /// Lets its nodes be dragged: `data` says what a drag of these, the selected ones without
    /// what lies inside one another, carries, or `None` to refuse it.
    pub fn drag_source<A: 'static>(
        mut self,
        data: impl Fn(&A, &[K]) -> Option<DragData> + 'static,
    ) -> Self {
        self.source = Some(Box::new(move |app: &dyn Any, keys: &[K]| {
            app.downcast_ref::<A>().and_then(|app| data(app, keys))
        }));
        self
    }

    /// What dropping a drag on a node, or below the last row, would do.
    pub fn accept_drop<A: 'static>(
        mut self,
        effect: impl Fn(&A, &Drag, Option<&K>) -> DropEffect + 'static,
    ) -> Self {
        self.over = Some(Box::new(move |app: &dyn Any, drag: &Drag, onto: Option<&K>| {
            app.downcast_ref::<A>().map_or(DropEffect::None, |app| effect(app, drag, onto))
        }));
        self
    }

    /// Takes what [`TreeView::accept_drop`] accepted, whatever it carries, in place of
    /// [`TreeEvent::Dropped`].
    pub fn on_drop<A: 'static>(
        mut self,
        take: impl Fn(&mut A, &Drag, Option<&K>, DropEffect) + 'static,
    ) -> Self {
        self.take = Some(Box::new(move |app: &mut dyn Any, drag, onto, effect| {
            if let Some(app) = app.downcast_mut::<A>() {
                take(app, drag, onto, effect);
            }
        }));
        self
    }

    /// A new tree in place of the old: cursor, selection and scroll start over.
    pub fn set_root(&mut self, root: TreeItem<K>) {
        self.model.replace(root);
        self.offset = 0;
        // what a press or a drag began belongs to the old tree, whose keys the new one may share
        self.collapse_to = None;
        self.armed = None;
        self.drop = None;
        self.resting = None;
        self.grab = None;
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
        if cx.ui.focused() != Some(cx.ui.me()) {
            return false;
        }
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

    /// The row, counted from the top of the view, that a pointer at `at` lights.
    fn lit_by(&self, rect: Rect, at: Point) -> Option<i32> {
        let (x, y) = (at.x.wrapping_sub(rect.x), at.y.wrapping_sub(rect.y));
        let content = (rect.w - i32::from(self.show_scrollbar)).max(1);
        let total = i32::try_from(self.model.rows().len()).unwrap_or(i32::MAX);
        let shown = rect.h.min(total.saturating_sub(self.offset));
        (self.highlight_hover_row && (0..content).contains(&x) && (0..shown).contains(&y))
            .then_some(y)
    }

    /// Whether a pointer at `at` is on a scrollbar that shows.
    fn over_bar(&self, rect: Rect, at: Point) -> bool {
        let Scroll { visible, total, .. } = self.scroll(rect.h);
        let bar = Rect::new(rect.right() - 1, rect.y, 1, rect.h);
        self.show_scrollbar && total > visible && bar.contains(at.x, at.y)
    }

    fn scroll(&self, height: i32) -> Scroll {
        let total = i32::try_from(self.model.rows().len()).unwrap_or(i32::MAX);
        Scroll { offset: self.offset, visible: height, total }
    }

    /// Where the columns of the rows end, on screen.
    fn rows_right(&self, rect: Rect) -> i32 {
        rect.right().saturating_sub(i32::from(self.show_scrollbar))
    }

    /// The node in view at a row of the widget, past the last column of the rows none.
    fn node_in_row(&self, at: Point, width: i32) -> Option<u32> {
        let row = usize::try_from(self.offset.checked_add(at.y)?).ok()?;
        let inside = at.x < width - i32::from(self.show_scrollbar);
        self.model.rows().get(row).copied().filter(|_| inside)
    }

    fn drag_thumb<A: App>(&mut self, cx: &mut Cx<'_, A, TreeEvent<K>>, event: &MouseEvent) {
        let Some(grab) = self.grab else { return };
        let rect = cx.ui.rect();
        let track = Track { top: rect.y, height: rect.h };
        let to = track.drag(pointer(event), cx.ui.cell_pixels().h, grab, self.scroll(rect.h));
        self.scroll_to(cx, to);
    }

    /// A drag is over `node` now. A closed folder starts its wait; staying on it goes on
    /// waiting.
    fn rest_on<A: App>(&mut self, cx: &mut Cx<'_, A, TreeEvent<K>>, node: Option<u32>) {
        if node.map(|node| self.model.key(node)) == self.resting.as_ref() {
            return;
        }
        if let Some(timer) = self.rest_timer.take() {
            cx.ui.cancel(timer);
        }
        self.resting = node.map(|node| self.model.key(node).clone());
        let closed = node.is_some_and(|node| {
            let node = self.model.node(node);
            node.has_children() && !node.expanded
        });
        if closed && !self.drag_expand_delay.is_zero() {
            self.rest_timer = Some(cx.ui.after(0, self.drag_expand_delay));
        }
    }

    /// The selection gesture is the press's: only it has the modifiers.
    fn press<A: App>(&mut self, cx: &mut Cx<'_, A, TreeEvent<K>>, event: &MouseEvent) {
        let rect = cx.ui.rect();
        self.collapse_to = None;
        self.armed = None;
        let Some(row) = event
            .y
            .checked_sub(rect.y)
            .and_then(|y| self.offset.checked_add(y))
            .and_then(|row| usize::try_from(row).ok())
            .filter(|&row| row < self.model.rows().len() && event.x < self.rows_right(rect))
        else {
            return;
        };
        let moved = if event.ctrl {
            self.model.press_toggle(row)
        } else if event.shift {
            self.model.press_range(row)
        } else {
            let (moved, keep) = self.model.press_plain(row);
            if keep {
                self.collapse_to = Some(self.model.key(self.model.rows()[row]).clone());
            }
            moved
        };
        if let Some(node) = moved {
            cx.ui.emit(TreeEvent::SelectionChanged(self.model.key(node).clone()));
            self.ensure_visible(cx);
        }
        self.armed = self.source.is_some().then_some(Point::new(event.x, event.y));
        cx.ui.repaint();
    }

    fn begin_drag<A: App>(&mut self, cx: &mut Cx<'_, A, TreeEvent<K>>, grab: Point, at: Point) {
        let roots = self.model.selected_roots();
        let data = self.source.as_ref().and_then(|source| source(&*cx.app, &roots));
        if let Some(mut data) = data {
            data.count = data.count.max(roots.len());
            // the row that was pressed travels, without the scrollbar beside it
            let rect = cx.ui.rect();
            let w = (rect.w - i32::from(self.show_scrollbar)).max(1);
            data.lift.get_or_insert(Lift { area: Rect::new(rect.x, grab.y, w, 1), grab });
            let me = cx.ui.me();
            cx.ui.begin_drag(me, data, at);
        }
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

    fn flags(&self) -> Flags {
        // the mouse is held so that the thumb and a drag's start are followed off the tree
        Flags {
            focusable: true,
            clickable: true,
            captures_mouse: true,
            as_painted: true,
            ..Flags::default()
        }
    }

    fn key(&mut self, cx: &mut Cx<'_, A, TreeEvent<K>>, key: &KeyEvent) -> bool {
        self.handle_key(cx, key)
    }

    fn drag_auto_scroll(&mut self, cx: &mut Cx<'_, A, TreeEvent<K>>, dir: i32) -> bool {
        let before = self.offset;
        self.scroll_by(cx, dir);
        self.offset != before
    }

    // a hint is about one node: it starts over on the next, and there is none below the last
    fn hover_item(&self, cx: &View<'_, A>, _x: i32, y: i32) -> Option<u64> {
        let row = usize::try_from(y.checked_sub(cx.rect().y)?).ok()?;
        let at = row.checked_add(usize::try_from(self.offset).ok()?)?;
        self.model.rows().get(at).map(|&node| u64::from(self.model.node(node).serial))
    }

    fn mouse(&mut self, cx: &mut Cx<'_, A, TreeEvent<K>>, event: &MouseEvent) -> bool {
        if event.kind == MouseKind::Motion && {
            let (rect, at) = (cx.ui.rect(), Point::new(event.x, event.y));
            self.lit_by(rect, at) != self.lit || self.over_bar(rect, at) != self.on_bar
        } {
            cx.ui.repaint();
        }
        match event.kind {
            MouseKind::WheelUp => {
                self.scroll_by(cx, -3);
                true
            }
            MouseKind::WheelDown => {
                self.scroll_by(cx, 3);
                true
            }
            MouseKind::Press => {
                let rect = cx.ui.rect();
                if self.show_scrollbar && event.x >= rect.right() - 1 {
                    let track = Track { top: rect.y, height: rect.h };
                    let cell = cx.ui.cell_pixels().h;
                    self.grab = Some(track.grab(pointer(event), cell, self.scroll(rect.h)));
                    self.drag_thumb(cx, event);
                    return true;
                }
                self.press(cx, event);
                false
            }
            MouseKind::Motion => {
                if let Some(from) = self.armed
                    && event.button == 0
                    && Point::new(event.x, event.y) != from
                {
                    self.armed = None;
                    self.collapse_to = None;
                    self.begin_drag(cx, from, Point::new(event.x, event.y));
                    return true;
                }
                self.drag_thumb(cx, event);
                self.grab.is_some()
            }
            MouseKind::Release => {
                // the graphical look has the bar in another colour while it is held
                if self.grab.take().is_some() {
                    cx.ui.repaint();
                }
                self.armed = None;
                if let Some(key) = self.collapse_to.take()
                    && !event.is_lost_release()
                {
                    self.model.select_only_key(&key);
                    cx.ui.repaint();
                }
                false
            }
            MouseKind::WheelLeft | MouseKind::WheelRight => false,
        }
    }

    /// A click on a node's own mark, as far as it is seen, opens or closes it.
    fn click(&mut self, cx: &mut Cx<'_, A, TreeEvent<K>>, at: Point) {
        let width = cx.ui.rect().w;
        if let Some(node) = self.node_in_row(at, width)
            && let own = self.model.depth(node).saturating_mul(2)
            && (at.x == own || (self.drawn && at.x == own.saturating_add(1)))
        {
            self.toggle(cx, node);
        }
    }

    fn click_element(&self, _cx: &View<'_, A>, at: Point) -> u64 {
        let row = self.offset.checked_add(at.y).and_then(|row| usize::try_from(row).ok());
        row.and_then(|row| self.model.rows().get(row))
            .map_or(u64::MAX, |&node| u64::from(self.model.node(node).serial))
    }

    fn double_click(&mut self, cx: &mut Cx<'_, A, TreeEvent<K>>, _at: Point) {
        let Some(node) = self.model.cursor() else { return };
        cx.ui.emit(TreeEvent::DoubleClicked(self.model.key(node).clone()));
        if !self.model.node(node).has_children() {
            cx.ui.emit(TreeEvent::Activated(self.model.key(node).clone()));
        }
    }

    fn drag_over(
        &mut self,
        cx: &mut Cx<'_, A, TreeEvent<K>>,
        drag: &mut Drag,
        at: Point,
    ) -> DropEffect {
        let node = self.node_in_row(at, cx.ui.rect().w);
        self.rest_on(cx, node);
        let onto = node.map(|node| self.model.key(node));
        let effect = self.over.as_ref().map_or(DropEffect::None, |over| over(&*cx.app, drag, onto));
        let lit = onto.filter(|_| effect != DropEffect::None);
        if self.drop.as_ref() != lit {
            self.drop = lit.cloned();
            cx.ui.repaint();
        }
        effect
    }

    fn drag_leave(&mut self, cx: &mut Cx<'_, A, TreeEvent<K>>, _drag: &Drag) {
        self.rest_on(cx, None);
        if self.drop.take().is_some() {
            cx.ui.repaint();
        }
    }

    fn dropped(
        &mut self,
        cx: &mut Cx<'_, A, TreeEvent<K>>,
        drag: &Drag,
        at: Point,
        effect: DropEffect,
    ) {
        let node = self.node_in_row(at, cx.ui.rect().w);
        let onto = node.map(|node| self.model.key(node).clone());
        if let Some(take) = &self.take {
            take(&mut *cx.app, drag, onto.as_ref(), effect);
        } else if let Some(keys) = drag.payload().downcast_ref::<Vec<K>>() {
            cx.ui.emit(TreeEvent::Dropped { keys: keys.clone(), onto, effect });
        }
    }

    fn tick(&mut self, cx: &mut Cx<'_, A, TreeEvent<K>>, _key: u32, _cycle: i64) {
        self.rest_timer = None;
        let Some(key) = &self.resting else { return };
        if cx.ui.drag().is_some() && self.model.set_expanded(key, true) {
            cx.ui.emit(TreeEvent::Toggled(key.clone()));
        }
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let (width, height) = (canvas.width(), canvas.height());
        if width <= 0 || height <= 0 {
            return;
        }
        let focused = cx.focused();
        // the rows lifted by a drag in flight fade
        let dragged_from = cx.drag().is_some_and(|drag| drag.source() == cx.me());
        let theme = cx.theme();
        canvas.fill(Color::DEFAULT);

        let total = i32::try_from(self.model.rows().len()).unwrap_or(i32::MAX);
        let content = (width - i32::from(self.show_scrollbar)).max(1);
        self.offset = self.offset.clamp(0, self.last_offset(height));
        let scrolled = self.offset != self.painted_offset;
        canvas.scrolls(Rect::new(0, 0, content, height), self.offset);
        self.painted_offset = self.offset;
        if total == 0
            && let Some(empty) = &self.empty_text
        {
            let style = TextStyle { fg: theme.get(ThemeRole::Faint), ..TextStyle::default() };
            canvas.text(2, 0, empty, style);
        }

        let accent = theme.get(ThemeRole::Accent);
        let panel = theme.get(ThemeRole::PanelBg);
        // a theme that leaves the background to the terminal still needs a fill for selected rows
        // and so does the graphical look, where the panel's own shows nothing
        let bare = panel.is_default() || canvas.has_shapes();
        let set_bg = if bare { theme.get(ThemeRole::Faint) } else { panel };
        let cursor = self.model.cursor();
        // the depth of the outermost selected folder the row is inside, seen from above the view
        let first = usize::try_from(self.offset).unwrap_or(0);
        let mut inside = match self.model.rows().get(first) {
            Some(&node) if self.mark_descendants => self.model.marked_above(node),
            _ => None,
        };

        // the row under the pointer, softly lit
        let lit_now = cx
            .pointer()
            .filter(|_| cx.hovered())
            .and_then(|pointer| self.lit_by(cx.rect(), pointer));
        // the row the light left stays in the list, so that a graphical look can fade it out
        if scrolled {
            self.left = None;
        } else if lit_now != self.lit {
            self.left = self.lit;
        }
        self.lit = lit_now;
        let pointer = cx.pointer().filter(|_| cx.hovered());
        self.on_bar = pointer.is_some_and(|at| self.over_bar(cx.rect(), at));
        let shown = usize::try_from(height).unwrap_or(0);
        // a rimmed row shows its own light: greyed cells would cover what stands for them
        let mut band = lit_now;
        self.drawn = canvas.has_shapes();
        for (y, &index) in (0..).zip(self.model.rows().iter().skip(first).take(shown)) {
            let node = self.model.node(index);
            let depth = self.model.depth(index);
            if inside.is_some_and(|folder| depth <= folder) {
                inside = None;
            }
            let selected = node.is_marked();
            let implied = !selected && inside.is_some();
            if selected && inside.is_none() && self.mark_descendants {
                inside = Some(depth);
            }

            let current = cursor == Some(index);
            let bar = current && (focused || self.cursor_visible_unfocused);
            let bar_bg = if focused { accent } else { theme.get(ThemeRole::Border) };
            // a drop target is as loud as the cursor's bar
            let drop_here = self.drop.as_ref() == Some(&node.key);
            let bar = bar || drop_here;
            // in the graphical look the rim says where the keyboard is, on a dark row
            let rimmed = bar && (focused || drop_here) && canvas.has_shapes();
            let row_bg = if rimmed {
                Color::DEFAULT
            } else if drop_here {
                theme.get(ThemeRole::Title)
            } else if bar {
                bar_bg
            } else if selected {
                set_bg
            } else {
                Color::DEFAULT
            };
            let hover = self.lit == Some(y);
            if hover && rimmed {
                band = None;
            }
            // what the cells will have, the pointer's light included
            let ground = if hover && !rimmed { lit(theme, row_bg) } else { row_bg };
            let on_bar = (bar && !rimmed).then(|| match cx.original_look() {
                true => Color::palette(232),
                false => canvas.ink_on(row_bg),
            });
            if current || bar || hover || self.left == Some(y) || !row_bg.is_default() {
                let state = PartState { hover, current: bar, focus: focused, ..Default::default() };
                // the glyph of the outermost stands where the row's mark would
                let row = if depth == 0 { Part::BareRow(ground) } else { Part::Row(ground) };
                canvas.part(row, Rect::new(0, y, content, 1), state);
            }
            if !row_bg.is_default() {
                canvas.fill_rect(Rect::new(0, y, content, 1), row_bg);
            }
            let indent = depth.saturating_mul(2);
            // the edge marker sits left of the glyph; at depth 0 the glyph is in column 0, so
            // the fill and the accent name carry it alone
            if selected && !bar && depth > 0 {
                let part = Part::Strip { ink: accent, ground };
                canvas.part(part, Rect::new(0, y, 1, 1), PartState::default());
                canvas.text(0, y, "▌", TextStyle { fg: accent, bg: set_bg, bold: false });
            } else if implied && !bar {
                let under = inside.unwrap_or(0).saturating_mul(2);
                let part = Part::Guide { ink: accent, ground };
                canvas.part(
                    part,
                    Rect::new(0, y, under.saturating_add(2), 1),
                    PartState::default(),
                );
                canvas.text(0, y, "▏", TextStyle { fg: accent, ..TextStyle::default() });
            }

            let (glyph, role) = if node.has_children() {
                (if node.expanded { "▾" } else { "▸" }, ThemeRole::Accent)
            } else {
                (node.glyph.as_deref().unwrap_or("·"), node.glyph_role.unwrap_or(ThemeRole::Faint))
            };
            let fg = if let Some(ink) = on_bar {
                ink
            } else if selected && role == ThemeRole::Faint {
                theme.get(ThemeRole::Dim)
            } else {
                theme.get(role)
            };
            if node.has_children() {
                let part = Part::Folder { open: node.expanded, ink: fg, ground };
                canvas.part(part, Rect::new(indent, y, 2, 1), PartState::default());
            }
            canvas.text(indent, y, glyph, TextStyle { fg, bg: row_bg, bold: false });

            let lifted = selected && !drop_here && dragged_from;
            let fg = if let Some(ink) = on_bar {
                ink
            } else if lifted {
                theme.get(ThemeRole::Dim)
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
            let style = TextStyle { fg, bg: row_bg, bold: current || selected && !lifted };
            canvas.text_fit(indent.saturating_add(2), y, room, &node.label, style);
            if detail_width > 0 {
                let fg = on_bar.unwrap_or_else(|| theme.get(ThemeRole::Dim));
                let style = TextStyle { fg, bg: row_bg, bold: false };
                let at = content.saturating_sub(detail_width);
                // a name cut short runs up to the digits
                let tight = width::of_text(&node.label) >= room;
                let free = i32::from(!tight);
                let pill = Rect::new(at - free, y, detail_width + free, 1);
                let state = PartState { current: bar, hover, ..Default::default() };
                canvas.part(Part::Count { ground, tight, own: false }, pill, state);
                canvas.text(at, y, &self.detail_text, style);
            }
        }

        if let Some(y) = band {
            canvas.hover_band(Rect::new(0, y, content, 1));
        }

        if self.show_scrollbar {
            let state = PartState {
                hover: self.on_bar,
                pressed: self.grab.is_some(),
                ..PartState::default()
            };
            let thumb = theme.get(if focused { ThemeRole::Accent } else { ThemeRole::Dim });
            vscroll::draw(
                canvas,
                width - 1,
                Track { top: 0, height },
                Scroll { offset: self.offset, visible: height, total },
                thumb,
                theme.get(ThemeRole::Faint),
                theme.scrollbar,
                state,
            );
        }
    }
}

/// Where a report points, to the pixel where the terminal says.
fn pointer(event: &MouseEvent) -> vscroll::Point {
    vscroll::Point { y: event.y, pixel: (event.py >= 0).then_some(event.py) }
}

#[cfg(test)]
mod tests;
