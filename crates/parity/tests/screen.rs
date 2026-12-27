//! A whole app driven by a script, against `Screens.cs`: what happened, the bytes and the
//! cells of every frame.

use std::collections::HashMap;
use std::time::Duration;

use parity::dump;
use parity::{Line, Oracle, Reply, Rng, Script, assert_replies};
use qxtui::core::canvas::Canvas;
use qxtui::core::theme::ThemeRole;
use qxtui::core::{App, Id, Node, Styled, Ui, View, Widget, WidgetId};
use qxtui::layout::{Direction, Style};
use qxtui::widgets::{Container, LiveLabel, TextField, TreeItem, TreeView};

const ROLES: [ThemeRole; 11] = [
    ThemeRole::Border,
    ThemeRole::Title,
    ThemeRole::Text,
    ThemeRole::Dim,
    ThemeRole::Faint,
    ThemeRole::Accent,
    ThemeRole::Success,
    ThemeRole::Warning,
    ThemeRole::Danger,
    ThemeRole::PanelBg,
    ThemeRole::Field,
];

#[derive(Default)]
struct Texts {
    /// Each widget's, by its number.
    texts: Vec<String>,
    /// Each tree node's, by its key.
    details: HashMap<i32, String>,
}

/// The widgets a script reaches into.
#[derive(Default)]
struct Typed {
    trees: HashMap<usize, Id<TreeView<i32>>>,
    fields: HashMap<usize, Id<TextField>>,
}

/// Paints nothing; the widget the script's messages and timers are about.
struct Probe;

impl Widget<Texts> for Probe {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Texts>, _canvas: &mut Canvas<'_>) {}
}

impl App for Texts {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, (): ()) {}
}

fn id(l: &mut Line) -> usize {
    l.int() as usize
}

fn size(style: &mut Style, l: &mut Line) {
    let given = |v: i32| (v >= 0).then_some(v);
    style.width = given(l.int());
    style.height = given(l.int());
    style.grow = l.int() as f32;
    style.gap = l.int();
}

fn add(ui: &mut Ui<Texts>, app: &mut Texts, ids: &mut Vec<WidgetId>, l: &mut Line) {
    let (new, parent, kind) = (id(l), id(l), l.int());
    let mut style = Style::default();
    size(&mut style, l);
    style.pad_x = l.int();
    let fg = ROLES[id(l)];
    let bg = l.int();
    let inset = l.int();
    assert_eq!((new, app.texts.len()), (ids.len(), ids.len()));
    app.texts.push(l.text().to_owned());
    let parent = ids[parent];
    let added = if kind == 2 {
        let mut label =
            LiveLabel::new(move |app: &Texts, out: &mut qxtui::widgets::LabelText<'_>| {
                out.push_str(&app.texts[new]);
            })
            .fg(fg)
            .inset(inset);
        if bg >= 0 {
            label = label.bg(ROLES[bg as usize]);
        }
        ui.add(parent, label.styled(|s| *s = style)).raw()
    } else if kind == 3 {
        style.direction = Direction::Row;
        ui.add(parent, Node { widget: Probe, style }).raw()
    } else {
        let flex: Node<Container> = if kind == 0 { Container::row() } else { Container::column() };
        let flex = flex.styled(|s| *s = Style { direction: s.direction, ..style });
        ui.add(parent, flex).raw()
    };
    ids.push(added);
}

/// The next node of a script and how deep it is.
fn node(app: &mut Texts, l: &mut Line) -> (usize, TreeItem<i32>) {
    let depth = id(l);
    let key = l.int();
    let open = l.bool();
    let role = l.int();
    let glyph = l.text().to_owned();
    let glyph_role = l.int();
    let mut item = TreeItem::new(key, l.text());
    let detail = l.text();
    if !detail.is_empty() {
        app.details.insert(key, detail.to_owned());
    }
    item.expanded = open;
    item.role = (role >= 0).then(|| ROLES[role as usize]);
    item.glyph = (!glyph.is_empty()).then_some(glyph);
    item.glyph_role = (glyph_role >= 0).then(|| ROLES[glyph_role as usize]);
    (depth, item)
}

/// The items of `count` nodes in preorder, those at depth 1 and what is under them.
fn items(app: &mut Texts, l: &mut Line, count: usize) -> Vec<TreeItem<i32>> {
    // the open ancestors, the outermost first, under one that holds the answer
    let mut path = vec![TreeItem::new(0, "")];
    let close = |path: &mut Vec<TreeItem<i32>>, depth: usize| {
        while path.len() > depth {
            let done = path.pop().expect("deeper than the holder");
            path.last_mut().expect("the holder stays").children.push(done);
        }
    };
    for _ in 0..count {
        let (depth, item) = node(app, l);
        close(&mut path, depth);
        path.push(item);
    }
    close(&mut path, 1);
    path.pop().expect("the holder").children
}

/// A `field` or `tree` line.
fn add_typed(
    ui: &mut Ui<Texts>,
    app: &mut Texts,
    ids: &mut Vec<WidgetId>,
    typed: &mut Typed,
    verb: &str,
    l: &mut Line,
) {
    let (new, parent) = (id(l), id(l));
    let mut style = Style::default();
    let given = |v: i32| (v >= 0).then_some(v);
    style.width = given(l.int());
    style.height = given(l.int());
    style.grow = l.int() as f32;
    assert_eq!((new, app.texts.len()), (ids.len(), ids.len()));
    app.texts.push(String::new());
    let parent = ids[parent];
    if verb == "field" {
        let multiline = l.bool();
        let mask = l.text().chars().next();
        let hint = l.text();
        let mut field = TextField::new();
        if multiline {
            field = field.multiline();
        }
        if let Some(mask) = mask {
            field = field.mask(mask);
        }
        if !hint.is_empty() {
            field = field.placeholder(hint);
        }
        let added = ui.add(parent, field.styled(|s| *s = style));
        typed.fields.insert(new, added);
        ids.push(added.raw());
        return;
    }
    let (root_shown, descend, bar, unfocused) = (l.bool(), l.bool(), l.bool(), l.bool());
    let scroll_off = l.int();
    let empty = l.text().to_owned();
    let count = id(l);
    let (_, mut root) = node(app, l);
    root.children = items(app, l, count - 1);
    let mut tree = TreeView::new(root).detail(|app: &Texts, key, out| {
        if let Some(detail) = app.details.get(key) {
            out.push_str(detail);
        }
    });
    if !root_shown {
        tree = tree.without_root();
    }
    tree.mark_descendants = descend;
    tree.show_scrollbar = bar;
    tree.cursor_visible_unfocused = unfocused;
    tree.scroll_off = scroll_off;
    tree.empty_text = (!empty.is_empty()).then_some(empty);
    let added = ui.add(parent, tree.styled(|s| *s = style));
    typed.trees.insert(new, added);
    ids.push(added.raw());
}

/// What a script does to a tree or a field.
fn drive(ui: &mut Ui<Texts>, app: &mut Texts, typed: &Typed, verb: &str, l: &mut Line) {
    let at = id(l);
    if verb == "value" || verb == "range" {
        let field = ui.get_mut(typed.fields[&at]).expect("a live field");
        if verb == "value" {
            field.set_text(l.text());
        } else {
            let (start, length) = (id(l), id(l));
            let byte = |text: &str, chars: usize| {
                text.char_indices().nth(chars).map_or(text.len(), |(at, _)| at)
            };
            let from = byte(field.text(), start);
            let to = byte(field.text(), start + length);
            field.select(from, to - from);
        }
        return;
    }
    let tree = typed.trees[&at];
    match verb {
        "kids" => {
            let key = l.int();
            let count = id(l);
            let items = items(app, l, count);
            ui.get_mut(tree).expect("a live tree").set_children(&key, items);
        }
        "open" => {
            let key = l.int();
            ui.get_mut(tree).expect("a live tree").set_expanded(&key, l.bool());
        }
        "label" => {
            let key = l.int();
            ui.get_mut(tree).expect("a live tree").set_label(&key, l.text());
        }
        "top" => ui
            .with(app, tree, |view, cx| {
                let first = view.visible().next().copied();
                match first {
                    Some(first) => view.select_nodes([&first]),
                    None => view.clear_selection(),
                }
                view.scroll_to(cx, 0);
            })
            .expect("a live tree"),
        "pick" => {
            let keys: Vec<i32> = (0..l.int()).map(|_| l.int()).collect();
            ui.get_mut(tree).expect("a live tree").select_nodes(&keys);
        }
        "mark" => {
            let key = l.int();
            ui.get_mut(tree).expect("a live tree").set_marked(&key, l.bool());
        }
        "clear" => ui.get_mut(tree).expect("a live tree").clear_selection(),
        "goto" => {
            let key = l.int();
            ui.with(app, tree, |view, cx| view.scroll_to_node(cx, &key)).expect("a live tree");
        }
        "scroll" => {
            let rows = l.int();
            ui.with(app, tree, |view, cx| view.scroll_by(cx, rows)).expect("a live tree");
        }
        "move" => {
            let rows = l.int();
            ui.with(app, tree, |view, cx| view.move_cursor_by(cx, rows)).expect("a live tree");
        }
        verb => panic!("no verb {verb}"),
    }
}

/// The C# parks the cursor a different number of times (parity/DIVERGENCES.md).
fn unparked(mut bytes: Vec<u8>) -> Vec<u8> {
    let (park, end) = (b"\x1b[1;1H", b"\x1b[?2026l");
    if bytes.ends_with(end) && bytes[..bytes.len() - end.len()].ends_with(park) {
        let at = bytes.len() - end.len() - park.len();
        bytes.drain(at..at + park.len());
    }
    bytes
}

fn port(script: &Script) -> Reply {
    let mut app = Texts::default();
    let mut ui: Ui<Texts> = Ui::new(1, 1);
    let mut ids: Vec<WidgetId> = Vec::new();
    let mut typed = Typed::default();
    let mut reply = Reply::new();
    for line in script.lines() {
        let mut l = Line::new(line);
        let verb = l.verb().to_owned();
        match verb.as_str() {
            "new" => {
                ui = Ui::new(l.int(), l.int());
                ui.set_clock(qxtui::anim::Clock::Virtual(Duration::ZERO));
                ids.clear();
                ids.push(ui.root(Container::column()).raw());
                app = Texts::default();
                app.texts.push(String::new());
                typed = Typed::default();
            }
            "add" => add(&mut ui, &mut app, &mut ids, &mut l),
            "remove" => ui.remove(ids[id(&mut l)]),
            "detach" => ui.detach(ids[id(&mut l)]),
            "attach" => {
                let parent = ids[id(&mut l)];
                ui.attach(parent, ids[id(&mut l)]);
            }
            "text" => {
                let at = id(&mut l);
                l.text().clone_into(&mut app.texts[at]);
            }
            "style" => {
                let at = ids[id(&mut l)];
                size(ui.style_mut(at).expect("a live widget"), &mut l);
            }
            "collapse" => {
                let at = ids[id(&mut l)];
                ui.set_collapsed(at, l.bool());
            }
            "enable" => {
                let at = ids[id(&mut l)];
                ui.set_enabled(at, l.bool());
            }
            "resize" => ui.resize(l.int(), l.int()),
            "tick" => ui.clock_mut().advance(Duration::from_millis(l.int() as u64)),
            "frame" => {
                let mut out = Vec::new();
                ui.frame(&mut app, &mut out);
                // nothing to report yet: no timers, nothing animating
                reply.push("next - animating 0\n".into());
                reply.push(unparked(out));
                reply.push(dump(ui.screen()).into_bytes());
            }
            "field" | "tree" => add_typed(&mut ui, &mut app, &mut ids, &mut typed, &verb, &mut l),
            verb => drive(&mut ui, &mut app, &typed, verb, &mut l),
        }
    }
    reply
}

/// The kinds of `add`, and the two that have verbs of their own.
const LABEL: i32 = 2;
const FIELD: i32 = 4;
const TREE: i32 = 5;

struct Made {
    parent: Option<usize>,
    kind: i32,
    gone: bool,
    tree: Tree,
}

impl Made {
    fn new(parent: Option<usize>, kind: i32) -> Self {
        Self { parent, kind, gone: false, tree: Tree::default() }
    }

    fn holds(&self) -> bool {
        !matches!(self.kind, LABEL | FIELD | TREE)
    }
}

/// What the generator knows of a tree: the nodes it has, in preorder.
#[derive(Default)]
struct Tree {
    nodes: Vec<Seen>,
    /// Selected folders mark their rows, which the C# gets wrong once the folder is above the
    /// view or inside another selected one: such a tree has one node selected, in view
    /// (parity/DIVERGENCES.md).
    descend: bool,
}

#[derive(Clone, Copy)]
struct Seen {
    key: i32,
    depth: usize,
}

struct Gen {
    rng: Rng,
    made: Vec<Made>,
    size: (i32, i32),
    /// The last key given to a tree's node.
    keys: i32,
}

impl Gen {
    fn pick(&mut self, want: impl Fn(&Made) -> bool) -> Option<usize> {
        let fit: Vec<usize> =
            (0..self.made.len()).filter(|&i| !self.made[i].gone && want(&self.made[i])).collect();
        (!fit.is_empty()).then(|| *self.rng.pick(&fit))
    }

    /// Whether `at` is in the tree. Nothing is added to, removed from, detached from or
    /// attached under a subtree off it: there the C# differs (parity/DIVERGENCES.md).
    fn shown(&self, at: usize) -> bool {
        !self.made[at].gone && self.under(at, 0)
    }

    fn under(&self, mut at: usize, top: usize) -> bool {
        loop {
            if at == top {
                return true;
            }
            let Some(up) = self.made[at].parent else { return false };
            at = up;
        }
    }

    fn text(&mut self) -> String {
        const CHARS: &[char] = &['a', 'b', 'c', ' ', ' ', 'é', '…', '你', '好', '-'];
        let most = *self.rng.pick(&[1, 4, 8, 20]);
        (0..self.rng.below(most)).map(|_| *self.rng.pick(CHARS)).collect()
    }

    fn size(&mut self) -> String {
        let width = if self.rng.one_in(3) { self.rng.below(14) } else { -1 };
        let height = if self.rng.one_in(3) { self.rng.below(4) } else { -1 };
        let grow = self.rng.pick(&[0, 0, 1, 1, 2]);
        let gap = if self.rng.one_in(5) { self.rng.below(3) } else { 0 };
        format!("{width} {height} {grow} {gap}")
    }

    /// A widget of the tree that `want` takes.
    fn pick_shown(&mut self, want: impl Fn(&Made) -> bool) -> Option<usize> {
        let fit: Vec<usize> =
            (0..self.made.len()).filter(|&i| self.shown(i) && want(&self.made[i])).collect();
        (!fit.is_empty()).then(|| *self.rng.pick(&fit))
    }

    /// The fields of one node of a tree at `depth`.
    fn node(&mut self, depth: usize, nodes: &mut Vec<Seen>) -> String {
        self.keys += 1;
        let key = self.keys;
        nodes.push(Seen { key, depth });
        let open = u8::from(!self.rng.one_in(4));
        let roles = ROLES.len() as i32;
        let role = if self.rng.one_in(5) { self.rng.below(roles) } else { -1 };
        let glyph = if self.rng.one_in(6) { *self.rng.pick(&["*", "M", "好"]) } else { "" };
        let glyph_role = if self.rng.one_in(6) { self.rng.below(roles) } else { -1 };
        let label = self.text();
        let detail = if self.rng.one_in(5) { self.text() } else { String::new() };
        format!(
            "{depth} {key} {open} {role} {} {glyph_role} {} {}",
            Script::quote(glyph),
            Script::quote(&label),
            Script::quote(&detail)
        )
    }

    /// `count` nodes in preorder, none above depth `top`.
    fn nodes(&mut self, top: usize, count: i32, nodes: &mut Vec<Seen>) -> String {
        let mut line = String::new();
        let mut depth = top;
        for i in 0..count {
            if i > 0 {
                depth = match self.rng.below(5) {
                    0 | 1 => depth + 1,
                    2 | 3 => depth,
                    _ => top + self.rng.below((depth - top) as i32 + 1) as usize,
                };
            }
            line.push(' ');
            line.push_str(&self.node(depth, nodes));
        }
        line
    }

    fn value(&mut self) -> String {
        const CHARS: &[char] = &['a', 'b', 'c', ' ', ' ', 'é', '…', '你', '好', '-', '\n'];
        let most = *self.rng.pick(&[1, 4, 12, 40]);
        (0..self.rng.below(most)).map(|_| *self.rng.pick(CHARS)).collect()
    }

    /// A new field or tree.
    fn add_typed(&mut self, kind: i32) -> String {
        let parent = self.pick_shown(Made::holds).expect("the root stays");
        let width = if self.rng.one_in(3) { self.rng.below(20) } else { -1 };
        let height = if self.rng.one_in(3) { self.rng.below(7) } else { -1 };
        let grow = *self.rng.pick(&[0, 1, 1, 2]);
        let id = self.made.len();
        let mut made = Made::new(Some(parent), kind);
        let line = if kind == FIELD {
            let multiline = u8::from(self.rng.one_in(2));
            let mask = if self.rng.one_in(6) { "•" } else { "" };
            let hint = if self.rng.one_in(2) { self.text() } else { String::new() };
            format!(
                "field {id} {parent} {width} {height} {grow} {multiline} {} {}",
                Script::quote(mask),
                Script::quote(&hint)
            )
        } else {
            let root_shown = u8::from(!self.rng.one_in(3));
            made.tree.descend = self.rng.one_in(2);
            let bar = u8::from(!self.rng.one_in(4));
            let unfocused = u8::from(self.rng.one_in(2));
            let scroll_off = if self.rng.one_in(4) { self.rng.below(4) } else { 0 };
            let empty = if self.rng.one_in(2) { "nothing" } else { "" };
            let most = *self.rng.pick(&[1, 4, 12, 30]);
            let below = self.rng.below(most);
            let mut nodes = Vec::new();
            let root = self.node(0, &mut nodes);
            let rest = self.nodes(1, below, &mut nodes);
            made.tree.nodes = nodes;
            format!(
                "tree {id} {parent} {width} {height} {grow} {root_shown} {} {bar} {unfocused} \
                 {scroll_off} {} {} {root}{rest}",
                u8::from(made.tree.descend),
                Script::quote(empty),
                below + 1
            )
        };
        self.made.push(made);
        line
    }

    fn drive_field(&mut self) -> Option<String> {
        let at = self.pick(|m| m.kind == FIELD)?;
        Some(if self.rng.one_in(3) {
            format!("range {at} {} {}", self.rng.below(30), self.rng.below(20))
        } else {
            format!("value {at} {}", Script::quote(&self.value()))
        })
    }

    /// A node of the tree `at`, the near ones more often.
    fn key(&mut self, at: usize) -> i32 {
        let count = self.made[at].tree.nodes.len() as i32;
        let near = if self.rng.one_in(2) { count.min(5) } else { count };
        let i = self.rng.below(near) as usize;
        self.made[at].tree.nodes[i].key
    }

    fn drive_tree(&mut self) -> Option<String> {
        let at = self.pick(|m| m.kind == TREE)?;
        let descend = self.made[at].tree.descend;
        Some(match self.rng.below(if descend { 6 } else { 11 }) {
            // rows change only under the first row, the one selected
            0 => format!("top {at}\nopen {at} {} {}\ntop {at}", self.key(at), self.rng.below(2)),
            1 => {
                let key = self.key(at);
                let nodes = &self.made[at].tree.nodes;
                let i = nodes.iter().position(|n| n.key == key).expect("a node of the tree");
                let depth = nodes[i].depth;
                let under = nodes[i + 1..].iter().take_while(|n| n.depth > depth).count();
                let count = self.rng.below(7);
                let mut new = Vec::new();
                // their depths are counted from the node
                let line = self.nodes(1, count, &mut new);
                for seen in &mut new {
                    seen.depth += depth;
                }
                self.made[at].tree.nodes.splice(i + 1..i + 1 + under, new);
                format!("top {at}\nkids {at} {key} {count}{line}\ntop {at}")
            }
            2 => format!("label {at} {} {}", self.key(at), Script::quote(&self.text())),
            3 => format!("top {at}"),
            4 => format!("clear {at}"),
            5 => format!("goto {at} {}", self.key(at)),
            6 => {
                let count = self.rng.below(4);
                let keys: String = (0..count).map(|_| format!(" {}", self.key(at))).collect();
                format!("pick {at} {count}{keys}")
            }
            7 => format!("mark {at} {} {}", self.key(at), self.rng.below(2)),
            8 | 9 => format!("scroll {at} {}", self.rng.range(-8, 8)),
            _ => format!("move {at} {}", self.rng.range(-8, 8)),
        })
    }

    fn add(&mut self) -> String {
        if self.rng.one_in(4) {
            let kind = if self.rng.one_in(2) { FIELD } else { TREE };
            return self.add_typed(kind);
        }
        let parent = self.pick_shown(Made::holds).expect("the root stays");
        let kind = self.rng.pick(&[0, 1, 2, 2, 2, 3]);
        let kind = *kind;
        let size = self.size();
        let pad = if self.rng.one_in(6) { self.rng.below(3) } else { 0 };
        let fg = self.rng.below(ROLES.len() as i32);
        let bg = if self.rng.one_in(3) { self.rng.below(ROLES.len() as i32) } else { -1 };
        let inset = self.rng.pick(&[0, 1, 1, 2]);
        let inset = *inset;
        let text = self.text();
        let id = self.made.len();
        self.made.push(Made::new(Some(parent), kind));
        format!("add {id} {parent} {kind} {size} {pad} {fg} {bg} {inset} {}", Script::quote(&text))
    }

    fn step(&mut self) -> Option<String> {
        Some(match self.rng.below(32) {
            24..=28 => return self.drive_tree(),
            29..=31 => return self.drive_field(),
            0..=4 => self.add(),
            5 => {
                let at = self.pick_shown(|m| m.parent.is_some())?;
                for i in 0..self.made.len() {
                    if self.under(i, at) {
                        self.made[i].gone = true;
                    }
                }
                format!("remove {at}")
            }
            6 => {
                let at = self.pick_shown(|m| m.parent.is_some())?;
                self.made[at].parent = None;
                format!("detach {at}")
            }
            7 | 8 => {
                let at = self.pick(|_| true).filter(|&at| at != 0)?;
                let to = self.pick_shown(Made::holds)?;
                // on screen, or all of what was taken off
                if self.under(to, at) || !self.shown(at) && self.made[at].parent.is_some() {
                    return None;
                }
                self.made[at].parent = Some(to);
                format!("attach {to} {at}")
            }
            9..=13 => {
                let at = self.pick(|m| m.kind == LABEL)?;
                format!("text {at} {}", Script::quote(&self.text()))
            }
            14 => {
                let at = self.pick(|_| true)?;
                format!("style {at} {}", self.size())
            }
            15 => {
                let at = self.pick(|_| true)?;
                format!("collapse {at} {}", u8::from(self.rng.one_in(2)))
            }
            16 | 17 => {
                let at = self.pick(|_| true)?;
                format!("enable {at} {}", u8::from(self.rng.one_in(2)))
            }
            18 => {
                let size = (self.rng.range(1, 40), self.rng.range(1, 12));
                // back to the size before, and the size it has, are resizes too
                let before = self.size;
                match self.rng.below(4) {
                    0 => format!("resize {} {}\nresize {} {}", size.0, size.1, before.0, before.1),
                    1 => format!("resize {} {}", before.0, before.1),
                    _ => {
                        self.size = size;
                        format!("resize {} {}\nframe", size.0, size.1)
                    }
                }
            }
            19 => format!("tick {}", self.rng.pick(&[1, 60, 119, 120, 500])),
            _ => "frame".into(),
        })
    }
}

#[test]
fn a_whole_app_shows_and_writes_what_the_csharp_one_does() {
    let mut oracle = Oracle::start();
    let mut g = Gen { rng: Rng::new(0x0c1b), made: Vec::new(), size: (0, 0), keys: 0 };
    for _ in 0..2500 {
        g.made = vec![Made::new(None, 1)];
        g.size = (g.rng.range(1, 40), g.rng.range(1, 12));
        let mut script = Script::new("screen");
        script.push(format!("new {} {}", g.size.0, g.size.1));
        for _ in 0..g.rng.range(1, 8) {
            let line = g.add();
            script.push(line);
        }
        script.push("frame");
        for _ in 0..30 {
            if let Some(lines) = g.step() {
                for line in lines.split('\n') {
                    script.push(line);
                }
            }
        }
        script.push("frame");
        // the middle one of each frame's three parts is its bytes
        let mut want: Reply = oracle.ask(&script);
        for bytes in want.iter_mut().skip(1).step_by(3) {
            *bytes = unparked(std::mem::take(bytes));
        }
        assert_replies(&script, &want, &port(&script));
    }
}
