//! A flexbox layout tree: constraints in, rects out, in whole cells. No I/O, no global state.
//!
//! After a pass, [`Layout::changed`] tells whether a node moved or resized: one that did not
//! keeps its painted cells.
//!
//! All arithmetic saturates: sizes far past any screen stay far past it instead of coming
//! round to the other side.

mod placement;
#[cfg(test)]
mod tests;

pub use placement::near;

use crate::geom::{Rect, Size};

/// Removes the one `item` of `list`, looking from both ends at once: who empties a long list
/// takes it from one of them, and must not walk past all the others for each.
pub(crate) fn take_out<T: PartialEq>(list: &mut Vec<T>, item: T) {
    let len = list.len();
    for near in 0..len.div_ceil(2) {
        for at in [near, len - 1 - near] {
            if list[at] == item {
                list.remove(at);
                return;
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Direction {
    Row,
    #[default]
    Column,
}

/// Where children sit across the main axis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
    Stretch,
}

/// How children are packed along the main axis when space is left over after growing and the
/// min/max limits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Justify {
    #[default]
    Start,
    Center,
    End,
    SpaceBetween,
    SpaceAround,
}

/// What a node asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    /// Takes precedence over everything.
    pub width: Option<i32>,
    pub height: Option<i32>,
    /// A fraction (0..1) of the available width.
    pub width_percent: Option<f32>,
    pub height_percent: Option<f32>,
    /// Flex grow weight along the parent's main axis (0 = fixed).
    pub grow: f32,
    /// Flex shrink weight along the parent's main axis.
    pub shrink: f32,
    /// Flex basis in cells along the main axis; `None` = from the content.
    pub basis: Option<f32>,
    /// Hard limits in cells, applied after flex distribution: a maximum caps even a growing
    /// child, a minimum floors even a shrinking one. What a capped child gives up goes to the
    /// others once, in one correction pass.
    pub min_width: Option<i32>,
    pub max_width: Option<i32>,
    pub min_height: Option<i32>,
    pub max_height: Option<i32>,
    /// Takes no space, gap or share: a zero rect at the parent's inner origin. The subtree
    /// stays, so its state survives.
    pub collapsed: bool,
    /// How much of its main-axis size it takes, 0 to 1: a panel sliding in or out is laid out
    /// at that share, without its minimum, and the growing siblings take the rest.
    pub reveal: f32,

    pub direction: Direction,
    pub align: Align,
    /// Ignored while any child can still grow.
    pub justify: Justify,
    pub gap: i32,
    /// A border ring: children are laid out inside the rect shrunk by this on every side.
    pub child_inset: i32,
    /// Columns kept free left and right of the children, inside `child_inset`.
    pub pad_x: i32,
    /// Rows kept free above and below the children, inside `child_inset`.
    pub pad_y: i32,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            width: None,
            height: None,
            width_percent: None,
            height_percent: None,
            grow: 0.0,
            shrink: 1.0,
            basis: None,
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            collapsed: false,
            reveal: 1.0,
            direction: Direction::Column,
            align: Align::Start,
            justify: Justify::Start,
            gap: 0,
            child_inset: 0,
            pad_x: 0,
            pad_y: 0,
        }
    }
}

impl Style {
    fn clamp_width(&self, mut w: i32) -> i32 {
        if let Some(min) = self.min_width {
            w = w.max(min);
        }
        if let Some(max) = self.max_width {
            w = w.min(max);
        }
        w
    }

    fn clamp_height(&self, mut h: i32) -> i32 {
        if let Some(min) = self.min_height {
            h = h.max(min);
        }
        if let Some(max) = self.max_height {
            h = h.min(max);
        }
        h
    }

    fn clamp_main(&self, size: i32, row: bool) -> i32 {
        if row { self.clamp_width(size) } else { self.clamp_height(size) }
    }

    /// The size after limits. A node sliding in or out is never pushed back up by its minimum.
    fn limited(&self, size: i32, row: bool) -> i32 {
        if self.collapsed {
            0
        } else if self.reveal < 1.0 {
            size.min(self.clamp_main(size, row))
        } else {
            self.clamp_main(size, row)
        }
    }

    fn at_max(&self, size: i32, row: bool) -> bool {
        let max = if row { self.max_width } else { self.max_height };
        max.is_some_and(|max| size >= max)
    }

    fn at_min(&self, size: i32, row: bool) -> bool {
        let min = if row { self.min_width } else { self.min_height };
        min.is_some_and(|min| size <= min)
    }

    fn grows(&self) -> bool {
        self.grow > 0.0 && !self.collapsed
    }
}

/// How big the content of a node would like to be. The layout asks while it runs.
pub trait Content {
    /// The size of a leaf's content, given what is available. A node that has one is sized by
    /// it; a leaf without one fills its space.
    fn measure(&mut self, _node: NodeId, _available: Size) -> Option<Size> {
        None
    }

    /// Softer than [`Content::measure`]: asked only for the main-axis size of a node that has
    /// no size of its own and does not grow (a label takes its one row, a paragraph the rows
    /// its text wraps to), and for the size of a non-growing container around such nodes. A
    /// growing node still starts from nothing and takes its share, and the cross axis still
    /// fills. A zero means "no opinion".
    fn natural(&mut self, _node: NodeId, _available: Size) -> Option<Size> {
        None
    }
}

/// A tree without content sizes.
impl Content for () {}

/// Names a node of a [`Layout`]. Using one that was removed panics.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeId {
    index: u32,
    generation: u32,
}

impl NodeId {
    /// Small and dense among the nodes of one [`Layout`], for tables beside it; a removed
    /// node's is given out again.
    pub(crate) fn index(self) -> usize {
        self.index as usize
    }
}

#[derive(Debug, Default)]
struct Node {
    style: Style,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
    rect: Rect,
    previous: Rect,
    changed: bool,
    generation: u32,
}

/// The nodes of one or more trees, and the passes over them.
#[derive(Debug, Default)]
pub struct Layout {
    nodes: Vec<Node>,
    free: Vec<u32>,
    /// Main sizes of the containers being laid out, one slice each, innermost last.
    sizes: Vec<i32>,
    stalled: bool,
}

impl Layout {
    pub fn new() -> Self {
        Self::default()
    }

    /// A new node without a parent.
    pub fn add(&mut self, style: Style) -> NodeId {
        if let Some(index) = self.free.pop() {
            let node = &mut self.nodes[index as usize];
            node.style = style;
            return NodeId { index, generation: node.generation };
        }
        let index = u32::try_from(self.nodes.len()).expect("under 4 billion nodes");
        self.nodes.push(Node { style, ..Node::default() });
        NodeId { index, generation: 0 }
    }

    /// A new node as the last child of `parent`.
    pub fn add_child(&mut self, parent: NodeId, style: Style) -> NodeId {
        let child = self.add(style);
        self.append(parent, child);
        child
    }

    /// Makes `child` the last child of `parent`, taking it from the parent it had. `child` must
    /// not be `parent` or above it.
    pub fn append(&mut self, parent: NodeId, child: NodeId) {
        self.detach(child);
        self.node_mut(parent).children.push(child);
        self.node_mut(child).parent = Some(parent);
    }

    /// Takes a node out of its parent; it and its subtree stay.
    pub fn detach(&mut self, id: NodeId) {
        if let Some(parent) = self.node_mut(id).parent.take() {
            let children = &mut self.node_mut(parent).children;
            // a node is under its parent once
            take_out(children, id);
        }
    }

    /// Frees a node and everything under it.
    pub fn remove(&mut self, id: NodeId) {
        self.detach(id);
        self.free_subtree(id);
    }

    /// [`Layout::remove`] that leaves the node's name in its parent's child list, so that many
    /// can go for one walk of the list each: the parent answered is owed a [`Layout::sweep`]
    /// before anything reads its children.
    pub(crate) fn remove_unswept(&mut self, id: NodeId) -> Option<NodeId> {
        let parent = self.node_mut(id).parent.take();
        self.free_subtree(id);
        parent
    }

    /// Drops the freed nodes from a child list. Nothing happens when `parent` is freed itself.
    pub(crate) fn sweep(&mut self, parent: NodeId) {
        if !self.alive(parent) {
            return;
        }
        let mut children = std::mem::take(&mut self.node_mut(parent).children);
        children.retain(|&child| self.alive(child));
        self.node_mut(parent).children = children;
    }

    fn alive(&self, id: NodeId) -> bool {
        self.nodes[id.index()].generation == id.generation
    }

    fn free_subtree(&mut self, id: NodeId) {
        let mut doomed = vec![id];
        while let Some(id) = doomed.pop() {
            // one removed unswept is still listed
            if !self.alive(id) {
                continue;
            }
            let node = self.node_mut(id);
            doomed.append(&mut node.children);
            *node = Node { generation: node.generation.wrapping_add(1), ..Node::default() };
            self.free.push(id.index);
        }
    }

    /// Whether the node is still there.
    pub(crate) fn has(&self, id: NodeId) -> bool {
        self.nodes[id.index as usize].generation == id.generation
    }

    pub fn style(&self, id: NodeId) -> &Style {
        &self.node(id).style
    }

    pub fn style_mut(&mut self, id: NodeId) -> &mut Style {
        &mut self.node_mut(id).style
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.node(id).parent
    }

    pub fn children(&self, id: NodeId) -> &[NodeId] {
        &self.node(id).children
    }

    /// Where the last pass put the node, in screen cells.
    pub fn rect(&self, id: NodeId) -> Rect {
        self.node(id).rect
    }

    /// Where it was before that.
    pub fn previous_rect(&self, id: NodeId) -> Rect {
        self.node(id).previous
    }

    /// True when the last pass that placed the node moved or resized it.
    pub fn changed(&self, id: NodeId) -> bool {
        self.node(id).changed
    }

    /// The nearest sibling after the node that isn't collapsed.
    pub fn next_sibling(&self, id: NodeId) -> Option<NodeId> {
        let (siblings, at) = self.siblings(id)?;
        siblings[at + 1..].iter().copied().find(|&s| !self.style(s).collapsed)
    }

    /// The nearest sibling before the node that isn't collapsed.
    pub fn previous_sibling(&self, id: NodeId) -> Option<NodeId> {
        let (siblings, at) = self.siblings(id)?;
        siblings[..at].iter().rev().copied().find(|&s| !self.style(s).collapsed)
    }

    /// True when a sibling grows, so the flex pass can absorb a change of this node's size.
    pub fn has_grow_sibling(&self, id: NodeId) -> bool {
        self.siblings(id)
            .is_some_and(|(all, _)| all.iter().any(|&s| s != id && self.style(s).grows()))
    }

    fn siblings(&self, id: NodeId) -> Option<(&[NodeId], usize)> {
        let siblings = self.children(self.parent(id)?);
        Some((siblings, siblings.iter().position(|&s| s == id)?))
    }

    /// Appends the nodes of the subtree that the last pass changed, parents first.
    pub fn collect_changed(&self, id: NodeId, into: &mut Vec<NodeId>) {
        if self.changed(id) {
            into.push(id);
        }
        for &child in self.children(id) {
            // most are leaves, settled without a call
            let node = self.node(child);
            if !node.children.is_empty() {
                self.collect_changed(child, into);
            } else if node.changed {
                into.push(child);
            }
        }
    }

    /// True when the last [`Layout::compute`] or [`Layout::place`] met growing children that
    /// had all reached their maximum while cells were still to be handed out, and left them.
    pub fn stalled(&self) -> bool {
        self.stalled
    }

    /// Sizes the root within the viewport and lays out its whole subtree with absolute rects.
    /// The same tree and viewport always give the same rects.
    pub fn compute(&mut self, root: NodeId, width: i32, height: i32, content: &mut impl Content) {
        self.stalled = false;
        let available = Size::new(width, height);
        let style = self.node(root).style;
        let w = style.clamp_width(
            own_width(&style, available)
                .unwrap_or_else(|| intrinsic(content.measure(root, available), available).w),
        );
        let h = style.clamp_height(
            own_height(&style, available)
                .unwrap_or_else(|| intrinsic(content.measure(root, available), available).h),
        );
        let at = root.index as usize;
        self.set_rect(at, Rect::new(0, 0, w.min(width).max(0), h.min(height).max(0)));
        self.layout_children(at, content);
    }

    /// Puts a node at a hand-chosen rect and lays out its children: for what lives outside the
    /// flexbox pass, such as a window placed where the user dragged it.
    pub fn place(&mut self, id: NodeId, rect: Rect, content: &mut impl Content) {
        self.stalled = false;
        let node = self.node(id);
        if node.rect == rect && !node.changed {
            return;
        }
        let at = id.index as usize;
        self.set_rect(at, rect);
        self.layout_children(at, content);
    }

    /// [`Layout::place`] even when the rect is the one it had: for when what is under it may
    /// have changed.
    pub fn fill(&mut self, id: NodeId, rect: Rect, content: &mut impl Content) {
        self.stalled = false;
        self.node(id);
        let at = id.index as usize;
        self.set_rect(at, rect);
        self.layout_children(at, content);
    }

    /// Puts a node at a rect and leaves its children to be placed one by one.
    pub fn pin(&mut self, id: NodeId, rect: Rect) {
        self.node(id);
        self.set_rect(id.index as usize, rect);
    }

    /// How tall the node wants to be at a width: its own height, else what its children add up
    /// to, else its natural size. What a scroll view gives its content.
    pub fn natural_height(&self, id: NodeId, width: i32, content: &mut impl Content) -> i32 {
        let node = self.node(id);
        let h = match node.style.height {
            Some(h) => h,
            None if !node.children.is_empty() => {
                sum_intrinsic(&self.nodes, id.index as usize, false, width, true, content)
            }
            None => content.natural(id, Size::new(width, i32::MAX / 4)).map_or(0, |s| s.h),
        };
        node.style.clamp_height(h)
    }

    /// How wide the node wants to be at a height.
    pub fn natural_width(&self, id: NodeId, height: i32, content: &mut impl Content) -> i32 {
        let node = self.node(id);
        let w = match node.style.width {
            Some(w) => w,
            None if !node.children.is_empty() => {
                sum_intrinsic(&self.nodes, id.index as usize, true, height, true, content)
            }
            None => content.natural(id, Size::new(i32::MAX / 4, height)).map_or(0, |s| s.w),
        };
        node.style.clamp_width(w)
    }

    fn node(&self, id: NodeId) -> &Node {
        let node = &self.nodes[id.index as usize];
        assert_eq!(node.generation, id.generation, "a removed layout node");
        node
    }

    fn node_mut(&mut self, id: NodeId) -> &mut Node {
        let node = &mut self.nodes[id.index as usize];
        assert_eq!(node.generation, id.generation, "a removed layout node");
        node
    }

    fn set_rect(&mut self, at: usize, rect: Rect) {
        let node = &mut self.nodes[at];
        node.previous = node.rect;
        node.rect = rect;
        node.changed = rect != node.previous;
    }

    fn child(&self, at: usize, i: usize) -> usize {
        self.nodes[at].children[i].index as usize
    }

    fn child_style(&self, at: usize, i: usize) -> &Style {
        &self.nodes[self.child(at, i)].style
    }

    /// Each child's style beside its size.
    fn sized<'a>(
        nodes: &'a [Node],
        kids: &'a [NodeId],
        sizes: &'a mut [i32],
    ) -> impl Iterator<Item = (&'a Style, &'a mut i32)> {
        kids.iter().map(|id| &nodes[id.index as usize].style).zip(sizes)
    }

    fn layout_children(&mut self, at: usize, content: &mut impl Content) {
        let n = self.nodes[at].children.len();
        if n == 0 {
            return;
        }
        let (style, rect) = (self.nodes[at].style, self.nodes[at].rect);
        let row = style.direction == Direction::Row;
        let inset_x = style.child_inset.saturating_add(style.pad_x);
        let inset_y = style.child_inset.saturating_add(style.pad_y);
        let inner_x = rect.x.saturating_add(inset_x);
        let inner_y = rect.y.saturating_add(inset_y);
        let inner_w = rect.w.saturating_sub(inset_x.saturating_mul(2)).max(0);
        let inner_h = rect.h.saturating_sub(inset_y.saturating_mul(2)).max(0);
        let (main_room, cross_room) = if row { (inner_w, inner_h) } else { (inner_h, inner_w) };

        let mut live = 0;
        for i in 0..n {
            if self.child_style(at, i).collapsed {
                let child = self.child(at, i);
                self.set_rect(child, Rect::new(inner_x, inner_y, 0, 0));
                self.layout_children(child, content);
            } else {
                live += 1;
            }
        }

        let base = self.sizes.len();
        let grow_sum = self.hypothetical_sizes(at, row, main_room, cross_room, content);
        let gaps = i32::max(0, live - 1);
        let total_gap = style.gap.saturating_mul(gaps);
        self.flex(at, row, main_room, total_gap, grow_sum);

        // hard limits, then one correction pass for what the limited ones gave up
        let mut used = self.limit(at, base, row, total_gap);
        let left = main_room.saturating_sub(used);
        // a limit holds what it has limited: with nothing shared out there is no second round
        if left != 0 && self.redistribute(at, base, row, left) {
            used = self.limit(at, base, row, total_gap);
        }

        // what growing and the limits left over is packed
        let free = main_room.saturating_sub(used).max(0);
        let mut lead = 0;
        // the extra each gap gets: `between`, and one more for the first `odd` gaps
        let (mut between, mut odd) = (0, 0);
        if free > 0 {
            match style.justify {
                Justify::Start => {}
                Justify::Center => lead = free / 2,
                Justify::End => lead = free,
                Justify::SpaceBetween if gaps > 0 => (between, odd) = (free / gaps, free % gaps),
                Justify::SpaceBetween => {}
                // among those that take a share; with none there is nothing to place
                Justify::SpaceAround if live > 0 => {
                    between = free / live;
                    lead = free.saturating_sub(between.saturating_mul(gaps)) / 2;
                }
                Justify::SpaceAround => {}
            }
        }

        let mut offset = lead;
        let mut gap_index = 0;
        for i in 0..n {
            let id = self.nodes[at].children[i];
            let child = id.index as usize;
            let s = &self.nodes[child].style;
            if s.collapsed {
                continue;
            }
            let main = self.sizes[base + i].min(main_room.saturating_sub(offset).max(0));

            // across: fixed, percent, stretch, content, then the same limits
            let (fixed, percent) =
                if row { (s.height, s.height_percent) } else { (s.width, s.width_percent) };
            let cross = if let Some(c) = fixed {
                c
            } else if let Some(p) = percent {
                fraction(p, cross_room)
            } else if style.align == Align::Stretch {
                cross_room
            } else {
                let available =
                    if row { Size::new(main, cross_room) } else { Size::new(cross_room, main) };
                let size = intrinsic(content.measure(id, available), available);
                if row { size.h } else { size.w }
            };
            let cross = if row { s.clamp_height(cross) } else { s.clamp_width(cross) };
            let cross = cross.min(cross_room).max(0);

            let cross_offset = match style.align {
                Align::Center => cross_room.saturating_sub(cross) / 2,
                Align::End => cross_room.saturating_sub(cross),
                Align::Start | Align::Stretch => 0,
            };
            // children that overflow are held at the parent's edge
            let pos = offset.min(main_room.max(0));
            let placed = if row {
                Rect::new(
                    inner_x.saturating_add(pos),
                    inner_y.saturating_add(cross_offset),
                    main,
                    cross,
                )
            } else {
                Rect::new(
                    inner_x.saturating_add(cross_offset),
                    inner_y.saturating_add(pos),
                    cross,
                    main,
                )
            };
            self.set_rect(child, placed);
            self.layout_children(child, content);

            let extra = if gap_index < gaps { between + i32::from(gap_index < odd) } else { 0 };
            offset = offset.saturating_add(main.saturating_add(style.gap).saturating_add(extra));
            gap_index += 1;
        }
        self.sizes.truncate(base);
    }

    /// Pushes each child's size before flexing (fixed, basis, percent, content, in that order)
    /// and answers the sum of the grow weights.
    fn hypothetical_sizes(
        &mut self,
        at: usize,
        row: bool,
        main_room: i32,
        cross_room: i32,
        content: &mut impl Content,
    ) -> f32 {
        let available =
            if row { Size::new(main_room, cross_room) } else { Size::new(cross_room, main_room) };
        let along = |s: Size| if row { s.w } else { s.h };
        let mut grow_sum = 0.0;
        for &id in &self.nodes[at].children {
            let node = &self.nodes[id.index as usize];
            let s = &node.style;
            if s.collapsed {
                self.sizes.push(0);
                continue;
            }
            let (fixed, percent) =
                if row { (s.width, s.width_percent) } else { (s.height, s.height_percent) };
            let mut size = if let Some(f) = fixed {
                f
            } else if let Some(b) = s.basis {
                (b as i32).max(0)
            } else if let Some(p) = percent {
                fraction(p, main_room)
            } else if let Some(m) = content.measure(id, available) {
                along(m).min(main_room).max(0)
            } else if !node.children.is_empty() {
                // a container shrinks to fit what is in it
                let at = id.index as usize;
                sum_intrinsic(&self.nodes, at, row, cross_room, s.grow <= 0.0, content)
            } else if s.grow <= 0.0
                && let Some(n) = content.natural(id, available)
            {
                along(n).min(main_room).max(0)
            } else {
                0
            };
            if s.reveal < 1.0 {
                size = revealed(s.reveal, s.clamp_main(size, row));
            }
            self.sizes.push(size);
            grow_sum += s.grow;
        }
        grow_sum
    }

    fn used(&self, base: usize, total_gap: i32) -> i32 {
        self.sizes[base..].iter().fold(total_gap, |sum, &s| sum.saturating_add(s))
    }

    /// Hands free space to the growing children, or takes what is too much from the
    /// shrinking ones.
    fn flex(&mut self, at: usize, row: bool, main_room: i32, total_gap: i32, grow_sum: f32) {
        let n = self.nodes[at].children.len();
        let base = self.sizes.len() - n;
        let free = main_room.saturating_sub(self.used(base, total_gap));
        if free > 0 && grow_sum > 0.0 {
            self.grow::<false>(at, free, grow_sum, row);
        } else if free < 0 {
            let mut shrink_sum = 0.0;
            for (s, &mut size) in
                Self::sized(&self.nodes, &self.nodes[at].children, &mut self.sizes[base..])
            {
                shrink_sum += s.shrink * size as f32;
            }
            self.shrink(at, free.saturating_neg(), shrink_sum, |_, _| true);
        }
        // a deficit left after this overflows the parent and is clipped
    }

    /// Holds each size to its limits and answers what they take with the gaps.
    fn limit(&mut self, at: usize, base: usize, row: bool, total_gap: i32) -> i32 {
        let mut used = total_gap;
        for (size, id) in self.sizes[base..].iter_mut().zip(&self.nodes[at].children) {
            *size = self.nodes[id.index as usize].style.limited(*size, row);
            used = used.saturating_add(*size);
        }
        used
    }

    /// Shares out what the limits left `free`; false when no size can have moved.
    fn redistribute(&mut self, at: usize, base: usize, row: bool, free: i32) -> bool {
        if free > 0 {
            let open = |s: &Style, size: i32| s.grows() && !s.at_max(size, row);
            let mut grow_sum = 0.0;
            for (s, &mut size) in
                Self::sized(&self.nodes, &self.nodes[at].children, &mut self.sizes[base..])
            {
                if open(s, size) {
                    grow_sum += s.grow;
                }
            }
            if grow_sum > 0.0 {
                self.grow::<true>(at, free, grow_sum, row);
                return true;
            }
            false
        } else {
            let open = |s: &Style, size: i32| !s.collapsed && !s.at_min(size, row);
            let mut shrink_sum = 0.0;
            for (s, &mut size) in
                Self::sized(&self.nodes, &self.nodes[at].children, &mut self.sizes[base..])
            {
                if open(s, size) {
                    shrink_sum += s.shrink * size as f32;
                }
            }
            self.shrink(at, free.saturating_neg(), shrink_sum, open);
            shrink_sum > 0.0
        }
    }

    /// Shares `free` cells by grow weight among the children `open` lets in; the cells the
    /// rounding left go one each to the earliest of them.
    /// With `LIMITED` a child at its maximum takes no more.
    fn grow<const LIMITED: bool>(&mut self, at: usize, free: i32, grow_sum: f32, row: bool) {
        let open = |s: &Style, size: i32| s.grows() && !(LIMITED && s.at_max(size, row));
        let n = self.nodes[at].children.len();
        let base = self.sizes.len() - n;
        let mut rest = free;
        for (s, size) in Self::sized(&self.nodes, &self.nodes[at].children, &mut self.sizes[base..])
        {
            if open(s, *size) {
                let share = (free as f32 * (s.grow / grow_sum)) as i32;
                *size = size.saturating_add(share);
                rest = rest.saturating_sub(share);
            }
        }
        // more than one round of cells: the whole rounds at once, however many they are
        if rest > n as i32 {
            rest -= self.rounds(at, rest, row, LIMITED);
        }
        let mut i = 0;
        let mut passed_over = 0;
        while rest > 0 {
            if open(self.child_style(at, i), self.sizes[base + i]) {
                self.sizes[base + i] = self.sizes[base + i].saturating_add(1);
                rest -= 1;
                passed_over = 0;
            } else {
                passed_over += 1;
                if passed_over == n {
                    self.stalled = true;
                    break;
                }
            }
            i = (i + 1) % n;
        }
    }

    /// Gives every open child the cells that as many whole rounds of one each as `rest` pays
    /// for would, and answers how many those were.
    fn rounds(&mut self, at: usize, rest: i32, row: bool, limited: bool) -> i32 {
        let base = self.sizes.len() - self.nodes[at].children.len();
        let kids = &self.nodes[at].children;
        // how many cells a child takes before it is closed
        let room = |s: &Style, size: i32| {
            let max = if row { s.max_width } else { s.max_height };
            match max.filter(|_| limited) {
                _ if !s.grows() => 0,
                Some(max) => (i64::from(max) - i64::from(size)).max(0),
                None => i64::MAX,
            }
        };
        let taken = |sizes: &mut [i32], rounds: i64| {
            Self::sized(&self.nodes, kids, sizes)
                .map(|(s, size)| room(s, *size).min(rounds))
                .sum::<i64>()
        };
        let rest = i64::from(rest);
        let (mut rounds, mut above) = (0, rest);
        while rounds < above {
            let middle = above - (above - rounds) / 2;
            if taken(&mut self.sizes[base..], middle) <= rest {
                rounds = middle;
            } else {
                above = middle - 1;
            }
        }
        let mut given = 0;
        for (s, size) in Self::sized(&self.nodes, kids, &mut self.sizes[base..]) {
            let cells = room(s, *size).min(rounds);
            *size = size.saturating_add(cells as i32);
            given += cells;
        }
        given as i32
    }

    /// Takes `deficit` cells from the children `open` lets in, by shrink weight times size.
    fn shrink(
        &mut self,
        at: usize,
        deficit: i32,
        shrink_sum: f32,
        open: impl Fn(&Style, i32) -> bool,
    ) {
        if shrink_sum.is_nan() || shrink_sum <= 0.0 {
            return;
        }
        let kids = &self.nodes[at].children;
        let base = self.sizes.len() - kids.len();
        for (s, size) in Self::sized(&self.nodes, kids, &mut self.sizes[base..]) {
            if open(s, *size) {
                let cut = (deficit as f32 * (s.shrink * *size as f32 / shrink_sum)) as i32;
                *size = size.saturating_sub(cut).max(0);
            }
        }
    }
}

/// The width a style gives by itself.
fn own_width(style: &Style, available: Size) -> Option<i32> {
    style.width.or_else(|| style.width_percent.map(|p| fraction(p, available.w)))
}

fn own_height(style: &Style, available: Size) -> Option<i32> {
    style.height.or_else(|| style.height_percent.map(|p| fraction(p, available.h)))
}

/// The size of a node that says nothing: its content's, or all there is.
fn intrinsic(measured: Option<Size>, available: Size) -> Size {
    measured.map_or(available, |m| Size::new(m.w.min(available.w), m.h.min(available.h)))
}

fn fraction(of: f32, room: i32) -> i32 {
    ((of * room as f32) as i32).max(0)
}

fn revealed(reveal: f32, size: i32) -> i32 {
    ((size as f32 * reveal.clamp(0.0, 1.0)).round_ties_even() as i32).max(0)
}

/// The size a container without one of its own has along its parent's main axis: its children
/// summed (with gaps) when its own axis is that one, else the largest; frames and padding
/// included.
fn sum_intrinsic(
    nodes: &[Node],
    at: usize,
    parent_row: bool,
    cross_room: i32,
    natural: bool,
    content: &mut impl Content,
) -> i32 {
    let node = &nodes[at];
    let s = &node.style;
    let (pad_along, pad_across) = if parent_row { (s.pad_x, s.pad_y) } else { (s.pad_y, s.pad_x) };
    let frame = s.child_inset.saturating_add(pad_along).saturating_mul(2);
    if node.children.is_empty() {
        return frame;
    }
    let kid_cross = cross_room
        .saturating_sub(s.child_inset.saturating_add(pad_across).saturating_mul(2))
        .max(0);

    let aligned = (s.direction == Direction::Row) == parent_row;
    // counted only where there is a gap to multiply: this runs for every node below every
    // container without a size of its own
    let mut sum = 0;
    if aligned && s.gap != 0 {
        let live = node.children.iter().filter(|c| !nodes[c.index as usize].style.collapsed);
        sum = s.gap.saturating_mul((live.count() as i32 - 1).max(0));
    }
    let mut max = 0;
    for &kid in &node.children {
        if nodes[kid.index as usize].style.collapsed {
            continue;
        }
        let room = if natural { kid_cross } else { cross_room };
        let v = intrinsic_along(nodes, kid, parent_row, room, natural, content);
        if aligned {
            sum = sum.saturating_add(v);
        } else {
            max = max.max(v);
        }
    }
    (if aligned { sum } else { max }).saturating_add(frame)
}

/// One child's size along an axis: fixed, basis (only along the child's own main axis),
/// content, what is in it, natural.
fn intrinsic_along(
    nodes: &[Node],
    id: NodeId,
    along_row: bool,
    cross_room: i32,
    natural: bool,
    content: &mut impl Content,
) -> i32 {
    let node = &nodes[id.index as usize];
    let s = &node.style;
    let along = |size: Size| if along_row { size.w } else { size.h };
    if let Some(fixed) = if along_row { s.width } else { s.height } {
        return fixed;
    }
    let aligned = (s.direction == Direction::Row) == along_row;
    if aligned && let Some(basis) = s.basis {
        return (basis as i32).max(0);
    }
    if let Some(m) = content.measure(id, Size::new(cross_room, cross_room)) {
        return along(m);
    }
    if !node.children.is_empty() {
        let at = id.index as usize;
        return sum_intrinsic(nodes, at, along_row, cross_room, natural, content);
    }
    if natural {
        // the child's own cross size, when it has one, is the width its text wraps in
        let cross = if along_row { s.height } else { s.width }.unwrap_or(cross_room);
        let available =
            if along_row { Size::new(cross_room, cross) } else { Size::new(cross, cross_room) };
        if let Some(n) = content.natural(id, available) {
            return along(n);
        }
    }
    0
}
