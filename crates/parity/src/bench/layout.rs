//! Layout: a deep tree and a wide one, a resize and an animated change:
//! parity/oracle/BenchLayout.cs.

use qxtui::Rect;
use qxtui::layout::{Direction, Layout, NodeId, Style};

use super::{Build, kept, named, put};

struct Tree {
    layout: Layout,
    root: NodeId,
    nodes: Vec<NodeId>,
    changed: Vec<NodeId>,
}

impl Tree {
    fn new() -> Self {
        let mut layout = Layout::new();
        let root = layout.add(Style::default());
        Self { layout, root, nodes: vec![root], changed: Vec::with_capacity(4096) }
    }

    fn child(&mut self, parent: NodeId, style: Style) -> NodeId {
        let id = self.layout.add_child(parent, style);
        self.nodes.push(id);
        id
    }

    fn compute(&mut self, width: i32, height: i32) {
        self.layout.compute(self.root, width, height, &mut ());
        self.changed.clear();
        self.layout.collect_changed(self.root, &mut self.changed);
    }
}

/// A chain of 60 containers, each beside a leaf of its own.
fn deep() -> Tree {
    let mut t = Tree::new();
    let mut at = t.root;
    for d in 0..60 {
        t.child(at, Style { width: Some(2), height: Some(1), ..Style::default() });
        let direction = if d % 2 == 0 { Direction::Row } else { Direction::Column };
        let style = Style { direction, grow: 1.0, pad_x: d % 2, ..Style::default() };
        at = t.child(at, style);
    }
    t
}

/// A column of 100 rows of ten cells each, sized every way there is.
fn wide() -> Tree {
    let mut t = Tree::new();
    for r in 0..100 {
        let row = Style {
            direction: Direction::Row,
            gap: 1,
            height: (r % 3 == 0).then_some(1),
            grow: f32::from(u8::from(r % 3 != 0)),
            ..Style::default()
        };
        let row = t.child(t.root, row);
        for c in 0..10 {
            let style = match c % 5 {
                0 => Style { width: Some(10), height: Some(1), ..Style::default() },
                1 => Style { grow: 1.0, ..Style::default() },
                2 => Style { width_percent: Some(12.5), ..Style::default() },
                3 => Style { basis: Some(5.0), grow: 2.0, ..Style::default() },
                _ => {
                    Style { grow: 1.0, min_width: Some(4), max_width: Some(9), ..Style::default() }
                }
            };
            t.child(row, style);
        }
    }
    t
}

fn show(t: &mut Tree, out: &mut Vec<u8>) {
    put(out, t.changed.len() as i32);
    for &id in &t.nodes {
        let Rect { x, y, w, h } = t.layout.rect(id);
        for v in [x, y, w, h] {
            put(out, v);
        }
    }
}

fn still(t: &mut Tree, _: i32) {
    t.compute(200, 60);
}

fn resize(t: &mut Tree, frame: i32) {
    t.compute(120 + frame * 7 % 130, 40 + frame * 3 % 50);
}

/// One row opening and one cell widening, as an animation would have it.
fn animate(t: &mut Tree, frame: i32) {
    let row = t.nodes[1 + 11 * 40];
    t.layout.style_mut(row).reveal = (frame % 20) as f32 / 20.0;
    let cell = t.nodes[1 + 11 * 60 + 1];
    t.layout.style_mut(cell).width = Some(10 + frame % 30);
    t.compute(200, 60);
}

pub(super) fn scenes() -> Vec<(String, Build)> {
    named(&[
        ("layout-deep", || kept(deep(), still, show)),
        ("layout-wide", || kept(wide(), still, show)),
        ("layout-resize", || kept(wide(), resize, show)),
        ("layout-animate", || kept(wide(), animate, show)),
    ])
}
