//! Random trees and constraints: every rect, what changed after a second pass, and the queries
//! the widgets ask.

use std::collections::HashMap;

use parity::{Line, Oracle, Reply, Rng, Script, assert_same};
use qxtui::geom::{Point, Rect, Size};
use qxtui::layout::{Align, Content, Direction, Justify, Layout, NodeId, Style, near};

/// A content size as data, "kind,a,b", the same as the oracle's.
#[derive(Clone, Copy)]
struct Spec(i32, i32, i32);

impl Spec {
    fn size(self, room: Size) -> Size {
        let Spec(kind, a, b) = self;
        match kind {
            0 => Size::new(a, b),
            1 => Size::new(
                a.min(room.w.max(0)),
                if a <= 0 { 0 } else { (a - 1) / room.w.max(1) + 1 },
            ),
            _ => Size::new(room.w.wrapping_sub(a), room.h.wrapping_sub(b)),
        }
    }
}

#[derive(Default)]
struct Specs {
    measure: HashMap<NodeId, Spec>,
    natural: HashMap<NodeId, Spec>,
}

impl Content for Specs {
    fn measure(&mut self, node: NodeId, room: Size) -> Option<Size> {
        self.measure.get(&node).map(|s| s.size(room))
    }

    fn natural(&mut self, node: NodeId, room: Size) -> Option<Size> {
        self.natural.get(&node).map(|s| s.size(room))
    }
}

#[derive(Default)]
struct Port {
    tree: Layout,
    /// The script's numbers for the nodes.
    ids: Vec<NodeId>,
    numbers: HashMap<NodeId, usize>,
    specs: Specs,
    /// The script reached a place where the C# is wrong (parity/DIVERGENCES.md).
    left_out: bool,
}

impl Port {
    fn set(&mut self, id: NodeId, l: &mut Line) {
        while l.more() {
            let word = l.text().to_owned();
            let (key, v) = word.split_once('=').expect("key=value");
            let int = || (v != "-").then(|| v.parse::<i32>().expect("a whole number"));
            let float = || (v != "-").then(|| v.parse::<f32>().expect("a number"));
            let must = || int().expect("a value");
            let spec = || {
                (v != "-").then(|| {
                    let mut p = v.split(',').map(|n| n.parse().expect("a number"));
                    let mut next = || p.next().expect("three parts");
                    Spec(next(), next(), next())
                })
            };
            let s: &mut Style = self.tree.style_mut(id);
            match key {
                "dir" => s.direction = [Direction::Row, Direction::Column][must() as usize],
                "align" => {
                    s.align =
                        [Align::Start, Align::Center, Align::End, Align::Stretch][must() as usize];
                }
                "just" => {
                    s.justify = [
                        Justify::Start,
                        Justify::Center,
                        Justify::End,
                        Justify::SpaceBetween,
                        Justify::SpaceAround,
                    ][must() as usize];
                }
                "gap" => s.gap = must(),
                "inset" => s.child_inset = must(),
                "padx" => s.pad_x = must(),
                "pady" => s.pad_y = must(),
                "col" => s.collapsed = must() != 0,
                "w" => s.width = int(),
                "h" => s.height = int(),
                "wp" => s.width_percent = float(),
                "hp" => s.height_percent = float(),
                "grow" => s.grow = float().expect("a value"),
                "shrink" => s.shrink = float().expect("a value"),
                "basis" => s.basis = float(),
                "reveal" => s.reveal = float().expect("a value"),
                "minw" => s.min_width = int(),
                "maxw" => s.max_width = int(),
                "minh" => s.min_height = int(),
                "maxh" => s.max_height = int(),
                "meas" => match spec() {
                    Some(spec) => _ = self.specs.measure.insert(id, spec),
                    None => _ = self.specs.measure.remove(&id),
                },
                "nat" => match spec() {
                    Some(spec) => _ = self.specs.natural.insert(id, spec),
                    None => _ = self.specs.natural.remove(&id),
                },
                key => panic!("no key {key}"),
            }
        }
    }

    /// Whether a node under `id` spaced cells around children of which some are collapsed.
    fn spread_over_hidden(&self, id: NodeId) -> bool {
        let style = self.tree.style(id);
        let kids = self.tree.children(id);
        let shown: Vec<_> =
            kids.iter().copied().filter(|&k| !self.tree.style(k).collapsed).collect();
        if style.justify == Justify::SpaceAround && !shown.is_empty() && shown.len() < kids.len() {
            let row = style.direction == Direction::Row;
            let main = |r: Rect| if row { r.w } else { r.h };
            let pad = if row { style.pad_x } else { style.pad_y };
            let room = main(self.tree.rect(id))
                .saturating_sub(style.child_inset.saturating_add(pad).saturating_mul(2))
                .max(0);
            let gaps = style.gap.saturating_mul(shown.len() as i32 - 1);
            let used = shown.iter().fold(gaps, |u, &k| u.saturating_add(main(self.tree.rect(k))));
            if room > used {
                return true;
            }
        }
        kids.iter().any(|&k| self.spread_over_hidden(k))
    }

    fn name(&self, id: Option<NodeId>) -> String {
        id.map_or("-".to_owned(), |id| self.numbers[&id].to_string())
    }

    fn line(&mut self, l: &mut Line, reply: &mut Reply) {
        let show = |r: Rect| format!("{},{},{},{}", r.x, r.y, r.w, r.h);
        let verb = l.verb().to_owned();
        match verb.as_str() {
            "node" => {
                let parent = l.int();
                let id = self.tree.add(Style::default());
                self.numbers.insert(id, self.ids.len());
                self.ids.push(id);
                self.set(id, l);
                if parent >= 0 {
                    self.tree.append(self.ids[parent as usize], id);
                }
            }
            "set" => {
                let id = self.ids[l.int() as usize];
                self.set(id, l);
            }
            "detach" => self.tree.detach(self.ids[l.int() as usize]),
            "drop" => {
                // the slot may be given out again, which must not bring the old content along
                let mut doomed = vec![self.ids[l.int() as usize]];
                let top = doomed[0];
                while let Some(id) = doomed.pop() {
                    doomed.extend(self.tree.children(id));
                    self.specs.measure.remove(&id);
                    self.specs.natural.remove(&id);
                }
                self.tree.remove(top);
            }
            "append" => {
                let parent = self.ids[l.int() as usize];
                self.tree.append(parent, self.ids[l.int() as usize]);
            }
            "compute" => {
                let root = self.ids[l.int() as usize];
                self.tree.compute(root, l.int(), l.int(), &mut self.specs);
                self.left_out |= self.tree.stalled() || self.spread_over_hidden(root);
            }
            "place" => {
                let id = self.ids[l.int() as usize];
                let rect = Rect::new(l.int(), l.int(), l.int(), l.int());
                self.tree.place(id, rect, &mut self.specs);
                self.left_out |= self.tree.stalled() || self.spread_over_hidden(id);
            }
            "rects" => {
                let mut s = String::new();
                while l.more() {
                    let n = l.int() as usize;
                    let id = self.ids[n];
                    s += &format!(
                        "{n}: {} was {} {}; ",
                        show(self.tree.rect(id)),
                        show(self.tree.previous_rect(id)),
                        i32::from(self.tree.changed(id)),
                    );
                }
                reply.push(s.into_bytes());
            }
            "changed" => {
                let mut changed = Vec::new();
                self.tree.collect_changed(self.ids[l.int() as usize], &mut changed);
                let names: Vec<String> = changed.iter().map(|&id| self.name(Some(id))).collect();
                reply.push(names.join(" ").into_bytes());
            }
            "natural" => {
                let id = self.ids[l.int() as usize];
                let room = l.int();
                let w = self.tree.natural_width(id, room, &mut self.specs);
                let h = self.tree.natural_height(id, room, &mut self.specs);
                reply.push(format!("{w} {h}").into_bytes());
            }
            "sib" => {
                let id = self.ids[l.int() as usize];
                let answer = format!(
                    "{} {} {}",
                    self.name(self.tree.next_sibling(id)),
                    self.name(self.tree.previous_sibling(id)),
                    i32::from(self.tree.has_grow_sibling(id)),
                );
                reply.push(answer.into_bytes());
            }
            "near" => {
                let anchor = Point::new(l.int(), l.int());
                let size = Size::new(l.int(), l.int());
                let screen = Rect::new(l.int(), l.int(), l.int(), l.int());
                let at = near(anchor, size, screen, l.int(), l.bool());
                reply.push(show(at).into_bytes());
            }
            verb => panic!("no verb {verb}"),
        }
    }
}

fn run(script: &Script) -> (Reply, bool) {
    let mut port = Port::default();
    let mut reply = Reply::new();
    for line in script.lines() {
        port.line(&mut Line::new(line), &mut reply);
    }
    (reply, port.left_out)
}

/// Mostly the sizes screens have, sometimes none, less than none, or far past any screen. Sizes
/// whose sums pass an `i32` are left out: there the C# comes round to the other side
/// (parity/DIVERGENCES.md).
fn cells(rng: &mut Rng) -> i32 {
    match rng.below(40) {
        0 => rng.range(-5, 0),
        1 => 0,
        2 => 1,
        3 => rng.range(1000, 100_000),
        5..=20 => rng.range(0, 8),
        _ => rng.range(0, 60),
    }
}

fn small(rng: &mut Rng) -> i32 {
    match rng.below(20) {
        0 => rng.range(-3, 0),
        1 => rng.range(5, 40),
        _ => rng.range(0, 4),
    }
}

fn fraction(rng: &mut Rng) -> String {
    match rng.below(24) {
        0 => "NaN".to_owned(),
        2 => "-0.5".to_owned(),
        3 => "1.5".to_owned(),
        4..=12 => rng.pick(&["0", "0.1", "0.25", "0.33", "0.5", "0.75", "1"]).to_string(),
        _ => (rng.below(65) as f32 / 64.0).to_string(),
    }
}

fn weight(rng: &mut Rng) -> String {
    match rng.below(16) {
        0 => "NaN".to_owned(),
        1 => "-1".to_owned(),
        12 => "Infinity".to_owned(),
        2..=5 => "0".to_owned(),
        6..=9 => "1".to_owned(),
        10 | 11 => rng.pick(&["2", "3", "0.5", "0.1", "0.3", "7"]).to_string(),
        _ => (rng.below(100) as f32 / 16.0).to_string(),
    }
}

/// A few things about a node, each either set or cleared.
fn style(rng: &mut Rng, words: i32) -> String {
    let mut s = String::new();
    for _ in 0..words {
        let key = *rng.pick(&[
            "dir", "align", "just", "gap", "inset", "padx", "pady", "col", "w", "h", "wp", "hp",
            "grow", "grow", "grow", "shrink", "basis", "reveal", "minw", "maxw", "minh", "maxh",
            "meas", "nat",
        ]);
        let cleared = rng.one_in(10);
        let value = match key {
            "dir" => rng.below(2).to_string(),
            "align" => rng.below(4).to_string(),
            "just" => rng.below(5).to_string(),
            "gap" | "inset" | "padx" | "pady" => small(rng).to_string(),
            "col" => i32::from(rng.one_in(3)).to_string(),
            "grow" | "shrink" => weight(rng),
            "reveal" => {
                if rng.one_in(2) {
                    "1".to_owned()
                } else {
                    fraction(rng)
                }
            }
            _ if cleared => "-".to_owned(),
            "wp" | "hp" => fraction(rng),
            "basis" => match rng.below(10) {
                0 => "NaN".to_owned(),
                _ => (rng.range(-8, 200) as f32 / 4.0).to_string(),
            },
            "meas" | "nat" => {
                let kind = rng.below(3);
                let a = if kind == 2 { rng.range(-3, 12) } else { cells(rng).clamp(-5, 100_000) };
                format!("{kind},{a},{}", rng.range(-2, 12))
            }
            _ => cells(rng).to_string(),
        };
        s += &format!(" {key}={value}");
    }
    s
}

fn viewport(rng: &mut Rng) -> (i32, i32) {
    let side = |rng: &mut Rng, to| match rng.below(12) {
        0 => 0,
        1 => 1,
        2 => rng.range(0, 8),
        _ => rng.range(0, to),
    };
    (side(rng, 200), side(rng, 70))
}

/// Which nodes there are and where each hangs, as the script leaves them.
#[derive(Default)]
struct Model {
    parent: Vec<Option<usize>>,
    dead: Vec<bool>,
}

impl Model {
    fn live(&self, rng: &mut Rng) -> usize {
        loop {
            let n = rng.below(self.dead.len() as i32) as usize;
            if !self.dead[n] {
                return n;
            }
        }
    }

    fn under(&self, mut node: usize, top: usize) -> bool {
        loop {
            if node == top {
                return true;
            }
            match self.parent[node] {
                Some(p) => node = p,
                None => return false,
            }
        }
    }

    fn add(&mut self, script: &mut Script, rng: &mut Rng, parent: Option<usize>) {
        let words = rng.range(0, 7);
        let p = parent.map_or(-1, |p| p as i32);
        script.push(format!("node {p}{}", style(rng, words)));
        self.parent.push(parent);
        self.dead.push(false);
    }

    fn rects(&self, script: &mut Script) {
        let live: Vec<String> =
            (0..self.dead.len()).filter(|&n| !self.dead[n]).map(|n| n.to_string()).collect();
        script.push(format!("rects {}", live.join(" ")));
        script.push("changed 0");
    }
}

fn scenario(rng: &mut Rng) -> Script {
    let mut script = Script::new("layout");
    let mut model = Model::default();
    model.add(&mut script, rng, None);
    let nodes = if rng.one_in(50) { rng.range(60, 90) } else { rng.range(1, 14) };
    let flat = rng.one_in(3);
    for _ in 1..nodes {
        let parent = if flat && !rng.one_in(4) { 0 } else { model.live(rng) };
        model.add(&mut script, rng, Some(parent));
    }
    let (mut w, mut h) = viewport(rng);
    script.push(format!("compute 0 {w} {h}"));
    model.rects(&mut script);

    for _ in 0..rng.range(1, 6) {
        for _ in 0..rng.below(4) {
            let n = model.live(rng);
            match rng.below(12) {
                0 if n != 0 => {
                    script.push(format!("detach {n}"));
                    model.parent[n] = None;
                }
                1 => {
                    let to = model.live(rng);
                    if n != 0 && !model.under(to, n) {
                        script.push(format!("append {to} {n}"));
                        model.parent[n] = Some(to);
                    }
                }
                2 if n != 0 => {
                    script.push(format!("drop {n}"));
                    for m in 0..model.dead.len() {
                        model.dead[m] |= model.under(m, n);
                    }
                    model.parent[n] = None;
                }
                3 => {
                    model.add(&mut script, rng, Some(n));
                }
                _ => {
                    let words = rng.range(1, 3);
                    script.push(format!("set {n}{}", style(rng, words)));
                }
            }
        }
        if !rng.one_in(3) {
            (w, h) = viewport(rng);
        }
        script.push(format!("compute 0 {w} {h}"));
        model.rects(&mut script);
        let n = model.live(rng);
        script.push(format!("natural {n} {}", rng.range(0, 80)));
        script.push(format!("sib {n}"));
        if rng.one_in(3) {
            let n = model.live(rng);
            let at = format!(
                "{} {} {} {}",
                rng.range(-10, 100),
                rng.range(-10, 40),
                rng.range(-2, 80),
                rng.range(-2, 30)
            );
            // twice: the second finds the rect as it left it
            script.push(format!("place {n} {at}"));
            model.rects(&mut script);
            if rng.one_in(2) {
                script.push(format!("place {n} {at}"));
                model.rects(&mut script);
            }
        }
    }
    script
}

#[test]
fn trees_lay_out_as_in_csharp() {
    let mut oracle = Oracle::start();
    let mut rng = Rng::new(2);
    let (mut run_count, mut skipped) = (0, 0);
    while run_count < 4000 {
        let script = scenario(&mut rng);
        // where growers all reach their maximum with cells left over the C# never returns, and
        // it spaces around collapsed children wrongly: nothing to compare with
        if run(&script).1 {
            skipped += 1;
            continue;
        }
        run_count += 1;
        assert_same(&mut oracle, &script, |s| run(s).0);
    }
    assert!(skipped < 400, "{skipped} scenarios left out");
}

#[test]
fn floating_boxes_are_placed_as_in_csharp() {
    let mut rng = Rng::new(3);
    let mut script = Script::new("layout");
    for _ in 0..30_000 {
        let v: [i32; 9] = [
            rng.range(-20, 100),
            rng.range(-20, 50),
            rng.range(-4, 90),
            rng.range(-4, 40),
            rng.range(-10, 20),
            rng.range(-10, 10),
            rng.range(0, 90),
            rng.range(0, 40),
            rng.range(-3, 6),
        ];
        let words = v.map(|n| n.to_string()).join(" ");
        script.push(format!("near {words} {}", i32::from(rng.one_in(2))));
    }
    assert_same(&mut Oracle::start(), &script, |s| run(s).0);
}
