use super::{Align, Content, Direction, Justify, Layout, NodeId, Style};
use crate::geom::{Rect, Size};

fn column() -> Style {
    Style::default()
}

fn row() -> Style {
    Style { direction: Direction::Row, ..Style::default() }
}

fn leaf(width: Option<i32>, height: Option<i32>) -> Style {
    Style { width, height, ..Style::default() }
}

fn tall(h: i32) -> Style {
    leaf(None, Some(h))
}

fn wide(w: i32) -> Style {
    leaf(Some(w), None)
}

fn grow(weight: f32) -> Style {
    Style { grow: weight, ..Style::default() }
}

/// A root with these children, computed for a viewport.
fn laid_out<const N: usize>(
    root: Style,
    children: [Style; N],
    w: i32,
    h: i32,
) -> (Layout, NodeId, [NodeId; N]) {
    let mut tree = Layout::new();
    let root = tree.add(root);
    let ids = children.map(|c| tree.add_child(root, c));
    tree.compute(root, w, h, &mut ());
    (tree, root, ids)
}

#[test]
fn column_stacks_fixed_heights() {
    let (tree, _, [a, b]) = laid_out(column(), [tall(3), tall(5)], 20, 24);
    assert_eq!(tree.rect(a), Rect::new(0, 0, 20, 3));
    assert_eq!(tree.rect(b), Rect::new(0, 3, 20, 5));
}

#[test]
fn row_places_fixed_widths_with_a_gap() {
    let root = Style { gap: 2, height: Some(5), ..row() };
    let (tree, _, [a, b]) = laid_out(root, [wide(10), wide(15)], 80, 24);
    assert_eq!(tree.rect(a), Rect::new(0, 0, 10, 5));
    assert_eq!(tree.rect(b), Rect::new(12, 0, 15, 5));
}

#[test]
fn grow_shares_free_space_and_the_remainder_goes_to_the_earliest() {
    let (tree, _, [fixed, a, b]) = laid_out(column(), [tall(4), grow(1.0), grow(2.0)], 20, 24);
    assert_eq!(tree.rect(fixed), Rect::new(0, 0, 20, 4));
    assert_eq!(tree.rect(a), Rect::new(0, 4, 20, 7));
    assert_eq!(tree.rect(b), Rect::new(0, 11, 20, 13));
}

#[test]
fn grow_remainder_is_deterministic() {
    let once = || {
        let (tree, _, ids) = laid_out(column(), [grow(1.0); 3], 17, 20);
        ids.map(|id| tree.rect(id))
    };
    let first = once();
    for _ in 0..10 {
        assert_eq!(once(), first);
    }
    assert_eq!(first.map(|r| r.h), [7, 7, 6]);
}

#[test]
fn percent_sizes_against_the_parent() {
    let root = Style { height: Some(10), ..row() };
    let half = Style { width_percent: Some(0.5), ..Style::default() };
    let (tree, _, [a]) = laid_out(root, [half], 81, 24);
    assert_eq!((tree.rect(a).w, tree.rect(a).h), (40, 10));
}

#[test]
fn a_row_nests_in_a_column() {
    let mut tree = Layout::new();
    let root = tree.add(column());
    let header = tree.add_child(root, tall(2));
    let line = tree.add_child(root, Style { height: Some(5), gap: 1, ..row() });
    let left = tree.add_child(line, wide(12));
    let right = tree.add_child(line, grow(1.0));
    tree.compute(root, 40, 20, &mut ());
    assert_eq!(tree.rect(header), Rect::new(0, 0, 40, 2));
    assert_eq!(tree.rect(left), Rect::new(0, 2, 12, 5));
    assert_eq!(tree.rect(right), Rect::new(13, 2, 27, 5));
}

#[test]
fn centre_alignment_works_across_the_axis() {
    let root = Style { height: Some(10), align: Align::Center, ..row() };
    let (tree, _, [child]) = laid_out(root, [leaf(Some(10), Some(2))], 40, 24);
    assert_eq!((tree.rect(child).y, tree.rect(child).h), (4, 2));
}

#[test]
fn stretch_fills_across_the_axis() {
    let root = Style { height: Some(10), align: Align::Stretch, ..row() };
    let (tree, _, [child]) = laid_out(root, [wide(10)], 40, 24);
    assert_eq!(tree.rect(child).h, 10);
}

struct Sizes(Size);

impl Content for Sizes {
    fn measure(&mut self, _: NodeId, _: Size) -> Option<Size> {
        Some(self.0)
    }
}

#[test]
fn a_measured_leaf_takes_its_content_size() {
    let mut tree = Layout::new();
    let root = tree.add(Style { height: Some(3), ..row() });
    let label = tree.add_child(root, Style::default());
    // only the leaf has content
    struct Leaf(NodeId);
    impl Content for Leaf {
        fn measure(&mut self, node: NodeId, _: Size) -> Option<Size> {
            (node == self.0).then_some(Size::new(7, 1))
        }
    }
    tree.compute(root, 40, 24, &mut Leaf(label));
    assert_eq!(tree.rect(label).w, 7);
}

#[test]
fn a_measured_root_takes_its_content_size() {
    let mut tree = Layout::new();
    let root = tree.add(Style::default());
    tree.compute(root, 40, 24, &mut Sizes(Size::new(7, 30)));
    assert_eq!(tree.rect(root), Rect::new(0, 0, 7, 24));
}

#[test]
fn nothing_changes_when_computed_again() {
    let (mut tree, root, [child]) = laid_out(column(), [tall(3)], 20, 24);
    tree.compute(root, 20, 24, &mut ());
    assert!(!tree.changed(child));
    assert!(!tree.changed(root));
}

#[test]
fn a_taller_window_leaves_a_fixed_top_child_unchanged() {
    let (mut tree, root, [top, bottom]) = laid_out(column(), [tall(3), grow(1.0)], 20, 24);
    assert!(tree.changed(top));
    tree.compute(root, 20, 30, &mut ());
    assert!(!tree.changed(top));
    assert_eq!(tree.rect(top), Rect::new(0, 0, 20, 3));
    assert!(tree.changed(bottom));
    assert_eq!(tree.previous_rect(bottom), Rect::new(0, 3, 20, 21));
    assert_eq!(tree.rect(bottom), Rect::new(0, 3, 20, 27));
}

#[test]
fn collect_changed_answers_only_moved_nodes() {
    let (mut tree, root, [top, bottom]) = laid_out(column(), [tall(3), grow(1.0)], 20, 24);
    tree.compute(root, 20, 30, &mut ());
    let mut changed = Vec::new();
    tree.collect_changed(root, &mut changed);
    assert_eq!(changed, [root, bottom]);
    assert!(!changed.contains(&top));
}

#[test]
fn an_extreme_shrink_keeps_every_rect_in_the_viewport() {
    let mut tree = Layout::new();
    let root = tree.add(Style { gap: 1, ..column() });
    let line = tree.add_child(root, Style { height: Some(9), gap: 1, ..row() });
    let spinner = tree.add_child(line, wide(14));
    let middle = tree.add_child(line, grow(1.0));
    let stats = tree.add_child(line, Style { width_percent: Some(0.25), ..Style::default() });
    let progress = tree.add_child(root, tall(1));
    let particles = tree.add_child(root, grow(1.0));
    let help = tree.add_child(root, tall(1));
    for (w, h) in [(3, 1), (5, 2), (8, 3), (20, 4), (1, 1)] {
        tree.compute(root, w, h, &mut ());
        for id in [line, spinner, middle, stats, progress, particles, help, root] {
            let r = tree.rect(id);
            assert!(r.x >= 0 && r.y >= 0, "{w}x{h}: negative origin {r:?}");
            assert!(r.right() <= w && r.bottom() <= h, "{w}x{h}: {r:?} escapes");
        }
    }
}

#[test]
fn overflow_never_gives_a_negative_height() {
    let (tree, _, [a, b]) = laid_out(column(), [tall(10), tall(10)], 20, 12);
    assert!(tree.rect(a).h >= 0 && tree.rect(b).h >= 0);
}

#[test]
fn a_minimum_floors_a_percent_child_and_grow_takes_the_rest() {
    let a = Style { width_percent: Some(0.2), min_width: Some(30), ..Style::default() };
    let (tree, _, [a, b]) = laid_out(row(), [a, grow(1.0)], 100, 10);
    assert_eq!((tree.rect(a).w, tree.rect(b).w), (30, 70));
}

#[test]
fn a_maximum_caps_a_growing_child_and_the_sibling_gets_the_surplus() {
    let a = Style { max_width: Some(40), ..grow(1.0) };
    let (tree, _, [a, b]) = laid_out(row(), [a, grow(1.0)], 100, 10);
    assert_eq!((tree.rect(a).w, tree.rect(b).w), (40, 60));
}

#[test]
fn limits_hold_across_the_axis() {
    let root = Style { align: Align::Stretch, ..row() };
    let (tree, _, [a]) = laid_out(root, [Style::default()], 10, 8);
    assert_eq!(tree.rect(a).h, 8);
    let capped = Style { max_height: Some(2), ..Style::default() };
    let (tree, _, [b]) = laid_out(root, [capped], 10, 8);
    assert_eq!(tree.rect(b).h, 2);
}

#[test]
fn space_between_packs_the_edges() {
    let root = Style { justify: Justify::SpaceBetween, ..row() };
    let (tree, _, [a, b]) = laid_out(root, [wide(4); 2], 20, 5);
    assert_eq!(tree.rect(a), Rect::new(0, 0, 4, 5));
    assert_eq!(tree.rect(b), Rect::new(16, 0, 4, 5));
}

#[test]
fn centre_and_end_place_exactly() {
    let at = |justify| {
        let (tree, _, ids) = laid_out(Style { justify, ..row() }, [wide(4); 2], 20, 5);
        ids.map(|id| tree.rect(id).x)
    };
    assert_eq!(at(Justify::Center), [6, 10]);
    assert_eq!(at(Justify::End), [12, 16]);
}

#[test]
fn space_around_keeps_half_edges() {
    let root = Style { justify: Justify::SpaceAround, ..row() };
    let (tree, _, [a, b]) = laid_out(root, [wide(4); 2], 20, 5);
    assert_eq!((tree.rect(a).x, tree.rect(b).x), (3, 13));
}

#[test]
fn remainder_cells_go_to_the_earliest_gaps() {
    let root = Style { justify: Justify::SpaceBetween, ..row() };
    let (tree, _, ids) = laid_out(root, [wide(4); 3], 21, 5);
    assert_eq!(ids.map(|id| tree.rect(id).x), [0, 9, 17]);
}

#[test]
fn justify_is_ignored_when_grow_takes_the_free_space() {
    let root = Style { justify: Justify::Center, ..row() };
    let (tree, _, [a, g]) = laid_out(root, [wide(4), grow(1.0)], 20, 5);
    assert_eq!((tree.rect(a).x, tree.rect(g).w), (0, 16));
}

#[test]
fn the_root_is_limited_against_the_viewport() {
    let root = Style { max_width: Some(12), ..column() };
    let (tree, root, _) = laid_out(root, [tall(2)], 20, 10);
    assert_eq!(tree.rect(root).w, 12);
}

#[test]
fn a_child_inset_keeps_children_inside_the_border() {
    let root = Style { child_inset: 1, ..column() };
    let (tree, _, [child]) = laid_out(root, [grow(1.0)], 20, 10);
    assert_eq!(tree.rect(child), Rect::new(1, 1, 18, 8));
}

#[test]
fn without_an_inset_children_own_the_whole_rect() {
    let (tree, _, [child]) = laid_out(column(), [grow(1.0)], 20, 10);
    assert_eq!(tree.rect(child), Rect::new(0, 0, 20, 10));
}

#[test]
fn a_row_in_a_column_reports_its_height_not_its_childrens_widths() {
    let mut tree = Layout::new();
    let root = tree.add(column());
    let top = tree.add_child(root, tall(1));
    let line = tree.add_child(root, Style { grow: 3.0, ..row() });
    tree.add_child(line, wide(200));
    let after = tree.add_child(root, grow(2.0));
    let bottom = tree.add_child(root, tall(1));
    tree.compute(root, 100, 34, &mut ());
    let h = |id| tree.rect(id).h;
    assert_eq!((h(top), h(bottom)), (1, 1));
    assert_eq!(h(top) + h(line) + h(after) + h(bottom), 34);
    assert!(h(line) > h(after));
    assert_eq!(tree.rect(bottom).bottom(), 34);
}

#[test]
fn a_nested_containers_size_includes_its_inset() {
    let mut tree = Layout::new();
    let root = tree.add(column());
    let panel = tree.add_child(root, Style { child_inset: 1, ..column() });
    tree.add_child(panel, tall(3));
    let after = tree.add_child(root, tall(2));
    tree.compute(root, 20, 20, &mut ());
    assert_eq!((tree.rect(panel).h, tree.rect(after).h), (5, 2));
}

#[test]
fn a_collapsed_child_takes_no_space_or_gap_and_stays_mounted() {
    let mut tree = Layout::new();
    let root = tree.add(Style { gap: 1, ..column() });
    let a = tree.add_child(root, tall(3));
    let b = tree.add_child(root, Style { collapsed: true, ..tall(5) });
    let grand = tree.add_child(b, tall(2));
    let c = tree.add_child(root, tall(2));
    tree.compute(root, 20, 20, &mut ());
    assert_eq!(tree.rect(a).h, 3);
    assert_eq!((tree.rect(b).w, tree.rect(b).h, tree.rect(grand).h), (0, 0, 0));
    assert_eq!((tree.rect(c).y, tree.rect(c).h), (4, 2));
}

/// Nested rows and columns made as one expression lay out like any tree.
#[test]
fn a_nested_tree_with_gaps() {
    let mut tree = Layout::new();
    let root = tree.add(Style { gap: 1, ..column() });
    let a = tree.add_child(root, tall(3));
    let line = tree.add_child(root, Style { gap: 2, ..row() });
    let b = tree.add_child(line, grow(1.0));
    let c = tree.add_child(line, Style { width_percent: Some(0.25), ..Style::default() });
    let rest = tree.add_child(root, grow(1.0));
    tree.compute(root, 40, 20, &mut ());
    assert_eq!(tree.rect(a), Rect::new(0, 0, 40, 3));
    assert_eq!(tree.rect(line), Rect::new(0, 4, 40, 0));
    assert_eq!(tree.rect(rest), Rect::new(0, 5, 40, 15));
    assert_eq!((tree.rect(b).w, tree.rect(c).w), (28, 10));
}

#[test]
fn growers_that_all_reach_their_maximum_leave_the_rest() {
    let capped = |max| Style { max_width: Some(max), ..grow(1.0) };
    let (tree, root, ids) = laid_out(row(), [capped(14), capped(14), capped(4)], 33, 1);
    assert_eq!(ids.map(|id| tree.rect(id).w), [14, 14, 4]);
    assert!(tree.stalled());
    assert_eq!(tree.rect(root).w, 33);
}

#[test]
fn a_huge_leftover_costs_no_time_and_is_shared_evenly() {
    // neither grower's share of the weight is a number: all of it is leftover
    let kids = [wide(i32::MIN), grow(f32::INFINITY), grow(1.0)];
    let (tree, _, [_, a, b]) = laid_out(row(), kids, 20, 1);
    assert_eq!((tree.rect(a).w, tree.rect(b).w), (1_073_741_835, 1_073_741_833));
    assert!(!tree.stalled());
}

#[test]
fn whole_rounds_of_leftover_stop_at_each_maximum() {
    let capped = |max| Style { max_width: Some(max), ..grow(f32::INFINITY) };
    let kids = [capped(3), grow(f32::INFINITY), capped(10), grow(f32::INFINITY)];
    let (tree, _, ids) = laid_out(row(), kids, 100, 1);
    assert_eq!(ids.map(|id| tree.rect(id).w), [3, 44, 10, 43]);
    assert!(!tree.stalled());
    // all at their maximum with cells over
    let (tree, _, ids) = laid_out(row(), [capped(14), capped(14), capped(4)], 33, 1);
    assert_eq!(ids.map(|id| tree.rect(id).w), [14, 14, 4]);
    assert!(tree.stalled());
}

#[test]
fn a_removed_node_leaves_its_parent_and_its_name_is_dead() {
    let (mut tree, root, [a, b]) = laid_out(column(), [tall(1), tall(1)], 10, 10);
    tree.remove(a);
    assert_eq!(tree.children(root), [b]);
    let again = tree.add_child(root, tall(1));
    assert_ne!(again, a);
    let asked = std::panic::AssertUnwindSafe(|| tree.rect(a));
    assert!(std::panic::catch_unwind(asked).is_err());
}

#[test]
fn sizes_past_an_i32_do_not_come_round() {
    let root = Style { justify: Justify::End, height: Some(1), ..row() };
    let (tree, _, ids) = laid_out(root, [wide(i32::MAX); 2], 100, 1);
    // summed with wrapping the two are -2 cells, and packing to the end pushes both out
    assert_eq!((tree.rect(ids[0]).x, tree.rect(ids[0]).w), (0, 100));
}

#[test]
fn a_negative_viewport_gives_an_empty_root() {
    let (tree, root, _) = laid_out(column(), [tall(2)], -1, 5);
    assert_eq!(tree.rect(root), Rect::new(0, 0, 0, 5));
    let screen = Rect::new(0, 0, -3, -3);
    let at = super::near(crate::geom::Point::new(1, 1), Size::new(4, 4), screen, 1, false);
    assert_eq!((at.w, at.h), (0, 0));
}

#[test]
fn a_box_goes_under_its_anchor_or_above_when_there_is_no_room() {
    let screen = Rect::new(0, 0, 80, 24);
    let near = |x, y, screen, gap, above| {
        super::near(crate::geom::Point::new(x, y), Size::new(20, 5), screen, gap, above)
    };
    assert_eq!(near(10, 5, screen, 1, false), Rect::new(10, 6, 20, 5));
    // above: its last row is the row over the anchor
    assert_eq!(near(10, 20, screen, 1, false), Rect::new(10, 15, 20, 5));
    assert_eq!(near(75, 5, screen, 1, false), Rect::new(60, 6, 20, 5));
    // cut to what is left
    assert_eq!(near(10, 0, Rect::new(0, 0, 80, 4), 2, false), Rect::new(10, 2, 20, 2));
    assert_eq!(near(10, 5, screen, 1, true), Rect::new(10, 0, 20, 5));
}

#[test]
fn space_around_shares_among_the_children_that_show() {
    let root = Style { justify: Justify::SpaceAround, ..row() };
    let hidden = Style { collapsed: true, ..wide(4) };
    let (tree, _, ids) = laid_out(root, [wide(4), wide(4), hidden], 20, 1);
    assert_eq!((tree.rect(ids[0]).x, tree.rect(ids[1]).x), (3, 13));
}

#[test]
fn append_moves_a_child_and_detach_forgets_its_parent() {
    let mut tree = Layout::new();
    let (a, b) = (tree.add(row()), tree.add(row()));
    let child = tree.add_child(a, wide(1));
    tree.append(b, child);
    assert_eq!((tree.children(a), tree.children(b)), (&[][..], &[child][..]));
    assert_eq!(tree.parent(child), Some(b));
    tree.detach(child);
    assert_eq!((tree.children(b), tree.parent(child)), (&[][..], None));
}

#[test]
fn an_item_is_taken_out_from_wherever_it_stands() {
    for gone in 0..5 {
        let mut list = vec![0, 1, 2, 3, 4];
        super::take_out(&mut list, gone);
        assert_eq!(list, (0..5).filter(|&n| n != gone).collect::<Vec<_>>());
    }
    let mut none: Vec<i32> = Vec::new();
    super::take_out(&mut none, 1);
    assert!(none.is_empty());
}

/// Natural sizes by node, some of them wrapping, and how often one was asked for.
#[derive(Default)]
struct Texts {
    lengths: Vec<(NodeId, i32)>,
    asked: usize,
}

impl Content for Texts {
    fn natural(&mut self, node: NodeId, room: Size) -> Option<Size> {
        self.asked += 1;
        let &(_, length) = self.lengths.iter().rev().find(|(id, _)| *id == node)?;
        Some(Size::new(length, (length - 1) / room.w.max(1) + 1))
    }
}

/// Small numbers from a seed.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: u64) -> i32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n) as i32
    }

    fn style(&mut self) -> Style {
        let some = |v: i32| (v < 9).then_some(v);
        Style {
            direction: if self.below(2) == 0 { Direction::Row } else { Direction::Column },
            align: [Align::Start, Align::Center, Align::End, Align::Stretch, Align::Stretch]
                [self.below(5) as usize],
            justify: [Justify::Start, Justify::Center, Justify::SpaceBetween]
                [self.below(3) as usize],
            gap: self.below(3) / 2,
            pad_x: self.below(3) / 2,
            child_inset: self.below(4) / 3,
            collapsed: self.below(12) == 0,
            width: some(self.below(20)),
            height: some(self.below(20)),
            width_percent: (self.below(8) == 0).then_some(0.5),
            grow: (self.below(5) - 2).max(0) as f32,
            max_height: some(self.below(30)),
            ..Style::default()
        }
    }
}

#[test]
fn what_was_not_touched_is_kept_as_a_whole_pass_would_have_it() {
    let mut kept_some = 0;
    for seed in 1..=400 {
        let mut dice = Dice(seed * 0x9E37_79B9);
        // the same tree twice: one keeps what it can, the other starts over in every pass
        let mut trees = [Layout::new(), Layout::new()];
        let mut texts = [Texts::default(), Texts::default()];
        let [root, _] = trees.each_mut().map(|t| t.add(column()));
        let mut nodes = vec![root];
        let (mut w, mut h) = (40, 24);
        for step in 0..60 {
            let edits = if step == 0 { 25 } else { dice.below(3) };
            for _ in 0..edits {
                let id = nodes[dice.below(nodes.len() as u64) as usize];
                match dice.below(if step == 0 { 1 } else { 9 }) {
                    0 | 1 => {
                        let (style, length) = (dice.style(), dice.below(60));
                        let [new, same] = trees.each_mut().map(|t| t.add_child(id, style));
                        assert_eq!(new, same);
                        nodes.push(new);
                        texts.iter_mut().for_each(|t| t.lengths.push((new, length)));
                    }
                    2 | 3 => {
                        let style = dice.style();
                        trees.iter_mut().for_each(|t| *t.style_mut(id) = style);
                    }
                    4 => {
                        let length = dice.below(60);
                        texts.iter_mut().for_each(|t| t.lengths.push((id, length)));
                        trees[0].content_changed(id);
                    }
                    5 if id != root => {
                        // under another node, unless that is below it
                        let to = nodes[dice.below(nodes.len() as u64) as usize];
                        let mut above = Some(to);
                        while above.is_some_and(|a| a != id) {
                            above = above.and_then(|a| trees[0].parent(a));
                        }
                        if above.is_none() {
                            trees.iter_mut().for_each(|t| t.append(to, id));
                        }
                    }
                    6 if id != root => {
                        let rect = Rect::new(dice.below(9), dice.below(9), 12, 7);
                        trees[1].all_content_changed();
                        for (t, texts) in trees.iter_mut().zip(&mut texts) {
                            t.place(id, rect, texts);
                        }
                    }
                    7 if id != root && trees[0].children(id).is_empty() => {
                        trees.iter_mut().for_each(|t| t.remove(id));
                        nodes.retain(|&n| n != id);
                    }
                    _ => (w, h) = (20 + dice.below(40), 10 + dice.below(30)),
                }
            }
            trees[1].all_content_changed();
            texts.iter_mut().for_each(|t| t.asked = 0);
            for (t, texts) in trees.iter_mut().zip(&mut texts) {
                t.compute(root, w, h, texts);
            }
            kept_some += usize::from(texts[0].asked < texts[1].asked);
            let seen = |t: &Layout| {
                let mut changed = Vec::new();
                t.collect_changed(root, &mut changed);
                let of = |&id: &NodeId| (t.rect(id), t.previous_rect(id), t.changed(id));
                (nodes.iter().map(of).collect::<Vec<_>>(), changed)
            };
            assert_eq!(seen(&trees[0]), seen(&trees[1]), "seed {seed}, step {step}");
            let room = dice.below(50);
            let [a, b] = [0, 1].map(|i| {
                let id = nodes[nodes.len() / 2];
                let t = &trees[i];
                (
                    t.natural_width(id, room, &mut texts[i]),
                    t.natural_height(id, room, &mut texts[i]),
                )
            });
            assert_eq!(a, b, "seed {seed}, step {step}");
        }
    }
    assert!(kept_some > 10_000, "{kept_some}");
}

#[test]
fn a_pass_asks_only_beside_what_was_touched() {
    let mut tree = Layout::new();
    let root = tree.add(column());
    let mut texts = Texts::default();
    let mut leaves = Vec::new();
    for _ in 0..10 {
        let line = tree.add_child(root, Style { height: Some(1), ..row() });
        for _ in 0..10 {
            let leaf = tree.add_child(line, Style::default());
            texts.lengths.push((leaf, 4));
            leaves.push(leaf);
        }
    }
    let asked = |tree: &mut Layout, texts: &mut Texts| {
        texts.asked = 0;
        tree.compute(root, 80, 24, texts);
        texts.asked
    };
    assert_eq!(asked(&mut tree, &mut texts), 100);
    assert_eq!(asked(&mut tree, &mut texts), 0);
    texts.lengths.push((leaves[42], 9));
    tree.content_changed(leaves[42]);
    assert_eq!(asked(&mut tree, &mut texts), 10);
    assert_eq!((tree.rect(leaves[42]).w, tree.rect(leaves[43]).x), (9, 17));
    tree.all_content_changed();
    assert_eq!(asked(&mut tree, &mut texts), 100);
}

#[test]
fn a_node_pinned_elsewhere_is_laid_out_again_where_it_belongs() {
    let mut tree = Layout::new();
    let root = tree.add(column());
    let child = tree.add_child(root, tall(1));
    let mut texts = Texts::default();
    tree.compute(root, 20, 10, &mut texts);
    // its children stay where they were, so they must not go along with it on the way back
    tree.pin(root, Rect::new(5, 2, 20, 10));
    tree.compute(root, 20, 10, &mut texts);
    assert_eq!(tree.rect(child), Rect::new(0, 0, 20, 1));
}
