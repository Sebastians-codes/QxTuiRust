//! The nodes of a tree and the rows of the open ones, apart from anything on screen.
//!
//! The cursor, the anchor of a range and the selected nodes are always among the rows.

use std::cell::Cell;
use std::collections::HashMap;
use std::hash::Hash;
use std::ops::Range;

use crate::core::theme::ThemeRole;

const NONE: u32 = u32::MAX;

/// A node as the app hands it in.
#[derive(Clone, Debug)]
pub struct TreeItem<K> {
    pub key: K,
    pub label: String,
    /// The label's colour, where the usual one should not be.
    pub role: Option<ThemeRole>,
    /// A leaf's mark, where "·" should not be.
    pub glyph: Option<String>,
    pub glyph_role: Option<ThemeRole>,
    pub expanded: bool,
    pub children: Vec<TreeItem<K>>,
}

impl<K> TreeItem<K> {
    pub fn new(key: K, label: impl Into<String>) -> Self {
        Self {
            key,
            label: label.into(),
            role: None,
            glyph: None,
            glyph_role: None,
            expanded: true,
            children: Vec::new(),
        }
    }

    pub fn child(mut self, item: TreeItem<K>) -> Self {
        self.children.push(item);
        self
    }

    pub fn collapsed(mut self) -> Self {
        self.expanded = false;
        self
    }

    pub fn role(mut self, role: ThemeRole) -> Self {
        self.role = Some(role);
        self
    }

    /// A mark of one cell in place of a leaf's "·".
    pub fn glyph(mut self, glyph: impl Into<String>) -> Self {
        self.glyph = Some(glyph.into());
        self
    }

    /// The colour of a leaf's mark.
    pub fn glyph_role(mut self, role: ThemeRole) -> Self {
        self.glyph_role = Some(role);
        self
    }
}

pub(super) struct Node<K> {
    pub key: K,
    pub label: String,
    pub role: Option<ThemeRole>,
    pub glyph: Option<String>,
    pub glyph_role: Option<ThemeRole>,
    pub expanded: bool,
    /// Where it stands in the list of the selected, or `NONE`.
    mark: u32,
    /// Which node made by this tree it is: none before or after it has the same.
    pub serial: u32,
    parent: u32,
    /// Below the root, which is at 0.
    level: i32,
    children: Vec<u32>,
}

impl<K> Node<K> {
    pub fn is_marked(&self) -> bool {
        self.mark != NONE
    }

    pub fn has_children(&self) -> bool {
        !self.children.is_empty()
    }
}

pub(super) struct Model<K> {
    nodes: Vec<Node<K>>,
    free: Vec<u32>,
    by_key: HashMap<K, u32>,
    rows: Vec<u32>,
    show_root: bool,
    cursor: u32,
    anchor: u32,
    /// The selected, in no order.
    marked: Vec<u32>,
    /// Nodes made so far, this tree and the ones it replaced.
    made: u32,
    /// Where the cursor's row was last found.
    cursor_hint: Cell<usize>,
}

const ROOT: u32 = 0;

impl<K: Clone + Eq + Hash> Model<K> {
    pub fn new(root: TreeItem<K>, show_root: bool) -> Self {
        Self::after(0, root, show_root)
    }

    fn after(made: u32, root: TreeItem<K>, show_root: bool) -> Self {
        let mut model = Self {
            nodes: Vec::new(),
            free: Vec::new(),
            by_key: HashMap::new(),
            rows: Vec::new(),
            show_root,
            cursor: NONE,
            anchor: NONE,
            marked: Vec::new(),
            made,
            cursor_hint: Cell::new(0),
        };
        model.make(root, NONE, 0);
        model.lay_rows();
        model
    }

    /// Another tree in this one's place, cursor and selection starting over.
    pub fn replace(&mut self, root: TreeItem<K>) {
        let made = self.made;
        *self = Self::after(made, root, self.show_root);
    }

    pub fn set_show_root(&mut self, show: bool) {
        self.show_root = show;
        if !show {
            self.mark(ROOT, false);
            for at in [&mut self.cursor, &mut self.anchor] {
                if *at == ROOT {
                    *at = NONE;
                }
            }
        }
        self.lay_rows();
    }

    pub fn rows(&self) -> &[u32] {
        &self.rows
    }

    pub fn node(&self, node: u32) -> &Node<K> {
        &self.nodes[node as usize]
    }

    pub fn key(&self, node: u32) -> &K {
        &self.node(node).key
    }

    /// The steps a row stands in from the left.
    pub fn depth(&self, node: u32) -> i32 {
        self.node(node).level - i32::from(!self.show_root)
    }

    /// The row of the parent of the node in `row`, if the parent has one.
    pub fn parent_row(&self, row: usize) -> Option<usize> {
        let above = self.depth(*self.rows.get(row)?) - 1;
        self.rows[..row].iter().rposition(|&node| self.depth(node) == above)
    }

    pub fn cursor(&self) -> Option<u32> {
        (self.cursor != NONE).then_some(self.cursor)
    }

    pub fn cursor_row(&self) -> Option<usize> {
        let cursor = self.cursor()?;
        let hint = self.cursor_hint.get();
        if self.rows.get(hint) == Some(&cursor) {
            return Some(hint);
        }
        let row = self.row_of(cursor)?;
        self.cursor_hint.set(row);
        Some(row)
    }

    fn row_of(&self, node: u32) -> Option<usize> {
        self.rows.iter().position(|&at| at == node)
    }

    fn find(&self, key: &K) -> Option<u32> {
        self.by_key.get(key).copied()
    }

    /// Whether every node above it is open.
    fn visible(&self, node: u32) -> bool {
        if node == ROOT {
            return self.show_root;
        }
        let mut at = self.node(node).parent;
        while at != NONE {
            if !self.node(at).expanded && (at != ROOT || self.show_root) {
                return false;
            }
            at = self.node(at).parent;
        }
        true
    }

    fn make(&mut self, item: TreeItem<K>, parent: u32, level: i32) -> u32 {
        let node = Node {
            key: item.key,
            label: item.label,
            role: item.role,
            glyph: item.glyph,
            glyph_role: item.glyph_role,
            expanded: item.expanded,
            mark: NONE,
            serial: self.made,
            parent,
            level,
            children: Vec::new(),
        };
        self.made = self.made.wrapping_add(1);
        let key = node.key.clone();
        let at = match self.free.pop() {
            Some(at) => {
                self.nodes[at as usize] = node;
                at
            }
            None => {
                self.nodes.push(node);
                u32::try_from(self.nodes.len() - 1).unwrap_or(NONE)
            }
        };
        self.by_key.insert(key, at);
        let children: Vec<u32> = item
            .children
            .into_iter()
            .map(|child| self.make(child, at, level.saturating_add(1)))
            .collect();
        self.nodes[at as usize].children = children;
        at
    }

    /// Gives back a node and all under it.
    fn release(&mut self, node: u32) {
        let mut stack = vec![node];
        while let Some(at) = stack.pop() {
            stack.append(&mut self.nodes[at as usize].children);
            let key = &self.nodes[at as usize].key;
            if self.by_key.get(key) == Some(&at) {
                self.by_key.remove(key);
            }
            self.free.push(at);
        }
    }

    /// The rows under `node`, were it open.
    fn open_under(&self, node: u32, into: &mut Vec<u32>) {
        let mut stack: Vec<u32> = self.node(node).children.iter().rev().copied().collect();
        while let Some(at) = stack.pop() {
            into.push(at);
            let node = self.node(at);
            if node.expanded {
                stack.extend(node.children.iter().rev().copied());
            }
        }
    }

    fn lay_rows(&mut self) {
        let mut rows = std::mem::take(&mut self.rows);
        rows.clear();
        if self.show_root {
            rows.push(ROOT);
        }
        if !self.show_root || self.node(ROOT).expanded {
            self.open_under(ROOT, &mut rows);
        }
        self.rows = rows;
        self.settle();
    }

    /// The rows that hang under `node` now; `None` when it has no row of its own to hang from.
    fn block(&self, node: u32) -> Option<Range<usize>> {
        let start = if node == ROOT && !self.show_root { 0 } else { self.row_of(node)? + 1 };
        let level = self.node(node).level;
        let under = self.rows[start..].iter().take_while(|&&at| self.node(at).level > level);
        Some(start..start + under.count())
    }

    /// The cursor and the anchor are on a row whenever there is one.
    fn settle(&mut self) {
        let first = self.rows.first().copied().unwrap_or(NONE);
        if self.cursor == NONE || first == NONE {
            self.cursor = first;
        }
        if self.anchor == NONE || first == NONE {
            self.anchor = first;
        }
    }

    pub fn set_label(&mut self, key: &K, label: &str) {
        if let Some(node) = self.find(key) {
            let text = &mut self.nodes[node as usize].label;
            text.clear();
            text.push_str(label);
        }
    }

    pub fn is_expanded(&self, key: &K) -> Option<bool> {
        self.find(key).map(|node| self.node(node).expanded)
    }

    pub fn set_expanded(&mut self, key: &K, expanded: bool) -> bool {
        self.find(key).is_some_and(|node| self.expand(node, expanded))
    }

    pub fn expand(&mut self, node: u32, expanded: bool) -> bool {
        if self.node(node).expanded == expanded {
            return false;
        }
        self.nodes[node as usize].expanded = expanded;
        // the hidden root's children are shown whatever it says
        if node == ROOT && !self.show_root {
            return true;
        }
        let Some(block) = self.block(node) else { return true };
        if expanded {
            let mut under = Vec::new();
            self.open_under(node, &mut under);
            self.rows.splice(block, under);
            return true;
        }
        let hidden: Vec<u32> = self.rows.drain(block).collect();
        let mut took = false;
        for &at in &hidden {
            took |= self.node(at).is_marked();
            self.mark(at, false);
            if self.cursor == at {
                self.cursor = node;
            }
            if self.anchor == at {
                self.anchor = node;
            }
        }
        if took && self.marked.is_empty() {
            self.mark(node, true);
        }
        true
    }

    /// The keys that can hold the place of `node`, which is under `top`, once `top` has new
    /// children: its own, then those to take its place, the nearest first.
    fn stand_ins(&self, node: u32, top: u32) -> Vec<K> {
        let mut keys = vec![self.key(node).clone()];
        let mut at = node;
        while at != top && at != NONE {
            let parent = self.node(at).parent;
            if parent == NONE {
                break;
            }
            let siblings = &self.node(parent).children;
            let place = siblings.iter().position(|&s| s == at).unwrap_or(0);
            keys.extend(siblings[place + 1..].iter().map(|&s| self.key(s).clone()));
            keys.extend(siblings[..place].iter().rev().map(|&s| self.key(s).clone()));
            keys.push(self.key(parent).clone());
            at = parent;
        }
        keys
    }

    fn under(&self, mut node: u32, top: u32) -> bool {
        while node != NONE {
            node = self.node(node).parent;
            if node == top {
                return true;
            }
        }
        false
    }

    /// The first of the stand-ins that is in the tree, or the nearest node above it that
    /// shows.
    fn take_place(&self, stand_ins: &[K]) -> u32 {
        let found = stand_ins.iter().find_map(|key| self.find(key));
        let mut at = found.unwrap_or(NONE);
        while at != NONE && !self.visible(at) {
            at = self.node(at).parent;
        }
        at
    }

    pub fn set_children(&mut self, key: &K, items: impl IntoIterator<Item = TreeItem<K>>) {
        let Some(top) = self.find(key) else { return };
        let block = self.block(top);
        let moved = |at: u32| at != NONE && self.under(at, top);
        let cursor = moved(self.cursor).then(|| self.stand_ins(self.cursor, top));
        let anchor = moved(self.anchor).then(|| self.stand_ins(self.anchor, top));
        let gone: Vec<u32> =
            self.marked.iter().copied().filter(|&at| self.under(at, top)).collect();
        let marked: Vec<K> = gone.iter().map(|&at| self.key(at).clone()).collect();
        for at in gone {
            self.mark(at, false);
        }

        for old in std::mem::take(&mut self.nodes[top as usize].children) {
            self.release(old);
        }
        let level = self.node(top).level.saturating_add(1);
        let children: Vec<u32> =
            items.into_iter().map(|item| self.make(item, top, level)).collect();
        self.nodes[top as usize].children = children;

        if let Some(block) = block {
            let mut under = Vec::new();
            if self.node(top).expanded || (top == ROOT && !self.show_root) {
                self.open_under(top, &mut under);
            }
            self.rows.splice(block, under);
        }
        if let Some(stand_ins) = cursor {
            self.cursor = self.take_place(&stand_ins);
        }
        if let Some(stand_ins) = anchor {
            self.anchor = self.take_place(&stand_ins);
        }
        let mut hidden = NONE;
        for key in marked {
            let Some(node) = self.find(&key) else { continue };
            if self.visible(node) {
                self.mark(node, true);
            } else {
                hidden = node;
            }
        }
        if hidden != NONE && self.marked.is_empty() {
            while hidden != NONE && !self.visible(hidden) {
                hidden = self.node(hidden).parent;
            }
            if hidden != NONE {
                self.mark(hidden, true);
            }
        }
        self.settle();
    }

    fn mark(&mut self, node: u32, marked: bool) {
        let at = self.nodes[node as usize].mark;
        if marked == (at != NONE) {
            return;
        }
        if marked {
            self.nodes[node as usize].mark = u32::try_from(self.marked.len()).unwrap_or(NONE);
            self.marked.push(node);
        } else {
            self.nodes[node as usize].mark = NONE;
            self.marked.swap_remove(at as usize);
            if let Some(&moved) = self.marked.get(at as usize) {
                self.nodes[moved as usize].mark = at;
            }
        }
    }

    pub fn set_marked(&mut self, key: &K, marked: bool) {
        if let Some(node) = self.find(key).filter(|&node| self.visible(node)) {
            self.mark(node, marked);
        }
    }

    pub fn is_marked(&self, key: &K) -> bool {
        self.find(key).is_some_and(|node| self.node(node).is_marked())
    }

    pub fn clear_selection(&mut self) {
        self.unmark_all();
        self.anchor = self.cursor;
    }

    fn unmark_all(&mut self) {
        for at in self.marked.drain(..) {
            self.nodes[at as usize].mark = NONE;
        }
    }

    pub fn select_nodes<'a>(&mut self, keys: impl IntoIterator<Item = &'a K>)
    where
        K: 'a,
    {
        self.unmark_all();
        let mut last = NONE;
        for key in keys {
            last = self.find(key).filter(|&node| self.visible(node)).unwrap_or(NONE);
            if last != NONE {
                self.mark(last, true);
            }
        }
        if last != NONE {
            (self.cursor, self.anchor) = (last, last);
        }
    }

    /// Moves the cursor to a node in view and selects it alone; its row.
    pub fn move_to_key(&mut self, key: &K) -> Option<usize> {
        let node = self.find(key).filter(|&node| self.visible(node))?;
        self.select_only(node);
        self.cursor = node;
        self.cursor_row()
    }

    fn select_only(&mut self, node: u32) {
        self.unmark_all();
        self.mark(node, true);
        self.anchor = node;
    }

    /// Moves the cursor to a row, held inside the rows; the node it came to, if it moved.
    pub fn move_to_row(&mut self, row: i64, select: bool) -> Option<u32> {
        let last = self.rows.len().checked_sub(1)?;
        let row = usize::try_from(row.max(0)).unwrap_or(usize::MAX).min(last);
        let node = self.rows[row];
        if node == self.cursor {
            return None;
        }
        self.cursor = node;
        self.cursor_hint.set(row);
        if select {
            self.select_only(node);
        }
        Some(node)
    }

    /// A press on `row` with Ctrl: the cursor comes to it and it goes in or out of the
    /// selection. The node, if the cursor moved.
    pub fn press_toggle(&mut self, row: usize) -> Option<u32> {
        let moved = self.move_to_row(row as i64, false);
        let node = *self.rows.get(row)?;
        let marked = self.node(node).is_marked();
        self.mark(node, !marked);
        self.anchor = node;
        moved
    }

    /// A press on `row` with Shift: all from the anchor to it is the selection.
    pub fn press_range(&mut self, row: usize) -> Option<u32> {
        if row >= self.rows.len() {
            return None;
        }
        let from = self.row_of(self.anchor).unwrap_or(row);
        self.unmark_all();
        for at in from.min(row)..=from.max(row) {
            self.mark(self.rows[at], true);
        }
        self.move_to_row(row as i64, false)
    }

    /// A plain press on `row`. On one of several selected they all stay, for they may be
    /// about to be dragged: `true`, and letting go without a drag selects it alone.
    pub fn press_plain(&mut self, row: usize) -> (Option<u32>, bool) {
        let Some(&node) = self.rows.get(row) else { return (None, false) };
        let keep = self.node(node).is_marked() && self.marked.len() > 1;
        if !keep {
            self.select_only(node);
        }
        (self.move_to_row(row as i64, false), keep)
    }

    /// Selects a node in view alone, the cursor staying.
    pub fn select_only_key(&mut self, key: &K) {
        if let Some(node) = self.find(key).filter(|&node| self.visible(node)) {
            self.select_only(node);
        }
    }

    pub fn selection_is_the_cursor(&self) -> bool {
        self.marked.is_empty() || self.marked == [self.cursor]
    }

    /// The level of the outermost selected node above this one.
    pub fn marked_above(&self, node: u32) -> Option<i32> {
        if self.marked.is_empty() {
            return None;
        }
        let mut found = None;
        let mut at = self.node(node).parent;
        while at != NONE {
            if self.node(at).is_marked() {
                found = Some(self.depth(at));
            }
            at = self.node(at).parent;
        }
        found
    }

    pub fn selected_roots(&self) -> Vec<K> {
        let mut roots = Vec::new();
        let mut covered = None;
        if !self.marked.is_empty() {
            for &at in &self.rows {
                let node = self.node(at);
                if covered.is_some_and(|level| node.level > level) {
                    continue;
                }
                covered = None;
                if node.is_marked() {
                    roots.push(node.key.clone());
                    covered = Some(node.level);
                }
            }
        }
        if roots.is_empty() {
            roots.extend(self.cursor().map(|at| self.key(at).clone()));
        }
        roots
    }

    pub fn selected_nodes(&self) -> Vec<K> {
        let mut all = Vec::new();
        if self.marked.is_empty() {
            return all;
        }
        let mut seen = vec![false; self.nodes.len()];
        let mut stack = Vec::new();
        for &at in &self.rows {
            if !self.node(at).is_marked() {
                continue;
            }
            stack.push(at);
            while let Some(at) = stack.pop() {
                if std::mem::replace(&mut seen[at as usize], true) {
                    continue;
                }
                let node = self.node(at);
                all.push(node.key.clone());
                stack.extend(node.children.iter().rev().copied());
            }
        }
        all
    }
}
