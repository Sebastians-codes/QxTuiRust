use std::time::Duration;

use super::{CollapseDirection, Panel, PanelEvent, PanelFrame};
use crate::anim::Clock;
use crate::core::{App, Id, Node, Resizable, Styled, Ui, WidgetId};
use crate::terminal::{MouseEvent, MouseKind};
use crate::widgets::{Container, Label};
use crate::{Color, Rect};

#[derive(Default)]
struct Mine {
    events: Vec<PanelEvent>,
    side: bool,
    /// What the lead chip hides.
    hides: Option<WidgetId>,
}

impl App for Mine {
    type Msg = PanelEvent;

    fn update(&mut self, ui: &mut Ui<Self>, event: PanelEvent) {
        self.events.push(event);
        if event == PanelEvent::LeadChip {
            self.side = !self.side;
            if let Some(side) = self.hides {
                ui.set_collapsed(side, self.side);
            }
        }
    }
}

struct Desk {
    ui: Ui<Mine>,
    app: Mine,
    panel: Id<Panel>,
    out: Vec<u8>,
}

impl Desk {
    /// The panel in a row or a column of its own.
    fn new(panel: Node<Panel>, column: bool, width: i32, height: i32) -> Self {
        let mut ui = Ui::new(width, height);
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        let root = ui.root(if column { Container::column() } else { Container::row() });
        let panel = ui.add(root, panel);
        ui.on(panel, Some);
        let mut desk = Self { ui, app: Mine::default(), panel, out: Vec::new() };
        desk.frame();
        desk
    }

    fn frame(&mut self) {
        for _ in 0..2 {
            self.ui.frame(&mut self.app, &mut self.out);
        }
    }

    fn click(&mut self, x: i32, y: i32) {
        for kind in [MouseKind::Press, MouseKind::Release] {
            let (px, py, shift, ctrl, alt) = (-1, -1, false, false, false);
            let event = MouseEvent { x, y, button: 0, kind, px, py, shift, ctrl, alt };
            self.ui.dispatch_mouse(&mut self.app, &event);
        }
        self.frame();
    }

    fn fold(&mut self, folded: bool) {
        Panel::fold(&mut self.ui, self.panel, folded);
        self.frame();
    }

    fn cell(&self, x: i32, y: i32) -> char {
        self.ui.screen().get(x, y).unwrap().ch()
    }

    fn rect(&self) -> Rect {
        self.ui.rect(self.panel)
    }
}

fn header(title: &str, direction: CollapseDirection) -> Node<Panel> {
    let mut node = Panel::collapsible(Panel::new(title));
    node.widget.frame = PanelFrame::Header;
    node.widget.direction = direction;
    node
}

#[test]
fn an_open_panel_told_to_wear_no_chip_takes_no_click_for_one_and_its_rail_has_it() {
    let mut node = header("side", CollapseDirection::Left).width(20);
    node.widget.chip_when_open = false;
    let mut desk = Desk::new(node, false, 40, 12);
    assert_eq!(desk.cell(18, 0), '─');
    desk.click(18, 0);
    assert!(!desk.ui.get(desk.panel).unwrap().is_folded());
    desk.fold(true);
    assert_eq!(desk.cell(0, 0), '›');
}

#[test]
fn folding_left_keeps_a_rail_and_gives_the_width_back() {
    let mut desk = Desk::new(header("side", CollapseDirection::Left).width(20), false, 40, 12);
    assert_eq!(desk.rect().w, 20);
    assert_eq!(desk.cell(18, 0), '‹');
    desk.fold(true);
    assert_eq!((desk.rect().w, desk.cell(0, 0), desk.cell(0, 1)), (1, '›', '│'));
    desk.fold(false);
    assert_eq!(desk.rect().w, 20);
}

#[test]
fn folding_right_has_the_chip_on_the_left() {
    let mut desk = Desk::new(header("bar", CollapseDirection::Right).width(20), false, 40, 12);
    assert_eq!(desk.cell(1, 0), '›');
    desk.fold(true);
    assert_eq!((desk.rect().w, desk.cell(0, 0), desk.cell(0, 1)), (1, '‹', '│'));
    desk.fold(false);
    assert_eq!(desk.rect().w, 20);
}

#[test]
fn folding_down_leaves_a_strip() {
    let node = header("bar", CollapseDirection::Down).width(20).height(6);
    let mut desk = Desk::new(node, true, 40, 12);
    assert_eq!((desk.rect().h, desk.cell(1, 0)), (6, '▾'));
    desk.fold(true);
    assert_eq!((desk.rect().h, desk.cell(0, 0), desk.cell(1, 0)), (1, '▴', '─'));
    desk.fold(false);
    assert_eq!(desk.rect().h, 6);
}

#[test]
fn a_click_on_the_chip_folds_and_opens_and_says_so() {
    let node = header("bar", CollapseDirection::Down).width(20).height(6);
    let mut desk = Desk::new(node, true, 40, 12);
    desk.click(1, 0);
    assert_eq!(desk.rect().h, 1);
    desk.click(0, 0);
    assert_eq!(desk.rect().h, 6);
    assert_eq!(desk.app.events, [PanelEvent::Folded(true), PanelEvent::Folded(false)]);
}

#[test]
fn a_panel_is_not_collapsible_unless_it_says_so() {
    let mut desk = Desk::new(Panel::new("pane").width(12), false, 30, 8);
    desk.click(10, 0);
    assert_eq!(desk.rect().w, 12);
    desk.fold(true);
    assert_eq!(desk.rect().w, 12);
}

#[test]
fn taking_the_fold_away_opens_a_folded_panel() {
    let mut node = Panel::collapsible(Panel::new("pane")).width(12);
    node.style.min_width = Some(5);
    let mut desk = Desk::new(node, false, 30, 8);
    desk.fold(true);
    assert_eq!(desk.rect().w, 1);
    Panel::set_collapsible(&mut desk.ui, desk.panel, false);
    desk.frame();
    assert_eq!(desk.rect().w, 12);
    assert_eq!(desk.ui.style(desk.panel).unwrap().min_width, Some(5));
}

#[test]
fn one_folded_before_it_was_laid_out_opens_to_what_its_style_said() {
    let mut ui: Ui<Mine> = Ui::new(30, 8);
    let root = ui.root(Container::row());
    let panel = ui.add(root, Panel::collapsible(Panel::new("pane")).grow(1.0));
    Panel::fold(&mut ui, panel, true);
    ui.frame(&mut Mine::default(), &mut Vec::new());
    Panel::fold(&mut ui, panel, false);
    ui.frame(&mut Mine::default(), &mut Vec::new());
    assert_eq!(ui.rect(panel).w, 30);
}

#[test]
fn one_folded_before_it_had_a_size_opens_again() {
    let mut ui: Ui<Mine> = Ui::new(30, 8);
    let root = ui.root(Container::row());
    let panel = ui.add(root, Panel::collapsible(Panel::new("pane")));
    ui.add(panel, Label::new("something"));
    Panel::fold(&mut ui, panel, true);
    ui.frame(&mut Mine::default(), &mut Vec::new());
    assert_eq!(ui.rect(panel).w, 1);
    Panel::fold(&mut ui, panel, false);
    ui.frame(&mut Mine::default(), &mut Vec::new());
    assert!(ui.rect(panel).w > 1);
}

#[test]
fn a_lead_chip_outlives_the_fold_being_taken_away() {
    let mut node = Panel::collapsible(Panel::new("chat")).width(20);
    node.widget.lead_chip = Some("<");
    let mut desk = Desk::new(node, false, 40, 8);
    Panel::set_collapsible(&mut desk.ui, desk.panel, false);
    desk.frame();
    desk.click(1, 0);
    assert_eq!(desk.app.events, [PanelEvent::LeadChip]);
}

#[test]
fn the_lead_chip_is_clicked_for_something_beside_the_panel() {
    let mut ui = Ui::new(60, 10);
    ui.set_clock(Clock::Virtual(Duration::ZERO));
    let root = ui.root(Container::row());
    let side = ui.add(root, Container::column().width(20));
    ui.add(side, Panel::new("side").grow(1.0));
    let mut node = Panel::new("chat").grow(1.0);
    node.widget.lead_chip = Some("<");
    let panel = ui.add(root, node);
    ui.add(panel, Label::new("hi"));
    ui.on(panel, Some);
    let app = Mine { hides: Some(side.into()), ..Mine::default() };
    let mut desk = Desk { ui, app, panel, out: Vec::new() };
    desk.frame();
    assert_eq!((desk.rect().w, desk.cell(21, 0)), (40, '<'));
    desk.click(21, 0);
    assert_eq!((desk.rect().w, desk.cell(1, 0)), (60, '<'));
}

#[test]
fn children_live_inside_the_ring_and_the_title_is_drawn() {
    let mut desk = Desk::new(Panel::new("settings").grow(1.0), true, 40, 12);
    let inner = desk.ui.add(desk.panel, Container::column().grow(1.0));
    desk.frame();
    assert_eq!(desk.ui.rect(inner), Rect::new(1, 1, 38, 10));
    let top: String = (0..40).map(|x| desk.cell(x, 0)).collect();
    assert!(top.contains("settings"), "{top}");
}

#[test]
fn padding_keeps_children_off_the_frame() {
    let mut node = Panel::new("p").grow(1.0);
    (node.style.pad_x, node.style.pad_y) = (2, 1);
    let mut desk = Desk::new(node, true, 12, 6);
    let label = desk.ui.add(desk.panel, Label::new("x").styled(|s| s.height = Some(1)));
    desk.frame();
    let rect = desk.ui.rect(label);
    assert_eq!((rect.x, rect.y, rect.w), (3, 2, 6));
}

#[test]
fn the_header_frame_draws_a_title_and_a_rule_and_a_slim_arrow() {
    let mut node = Panel::new("files").grow(1.0);
    node.widget.frame = PanelFrame::Header;
    let desk = Desk::new(node, true, 20, 6);
    assert_eq!((desk.cell(1, 0), desk.cell(10, 0)), ('f', '─'));
    assert_ne!(desk.cell(0, 2), '│');
    assert_ne!(desk.cell(0, 5), '╰');

    let desk = Desk::new(header("files", CollapseDirection::Left).width(20), false, 30, 6);
    assert_eq!(desk.cell(18, 0), '‹');
    assert_eq!(desk.ui.screen().get(18, 0).unwrap().bg, Color::DEFAULT);
}

#[test]
fn a_title_read_from_the_app_is_painted_again_when_it_changes() {
    let mut ui: Ui<Mine> = Ui::new(20, 3);
    let title = |app: &Mine, out: &mut crate::widgets::LabelText<'_>| {
        out.push_str(if app.side { "two" } else { "one" });
    };
    let panel = ui.root(Panel::live(title));
    let mut app = Mine::default();
    ui.frame(&mut app, &mut Vec::new());
    let top =
        |ui: &Ui<Mine>| -> String { (0..8).map(|x| ui.screen().get(x, 0).unwrap().ch()).collect() };
    assert!(top(&ui).contains("one"));
    app.side = true;
    ui.frame(&mut app, &mut Vec::new());
    assert!(top(&ui).contains("two"));
    assert!(ui.rect(panel).w == 20);
}

#[test]
fn the_frame_lights_up_while_the_focus_is_inside() {
    let mut node = Panel::new("p").height(4);
    node.widget.highlight_focus = true;
    let mut desk = Desk::new(node, true, 40, 16);
    let field = desk.ui.add(desk.panel, crate::widgets::TextField::new());
    desk.frame();
    let edge = |desk: &Desk| desk.ui.screen().get(0, 1).unwrap().fg;
    let (accent, border) = (desk.ui.theme().accent, desk.ui.theme().border);
    desk.ui.focus(field);
    desk.frame();
    assert_eq!(edge(&desk), accent);
    desk.ui.blur();
    desk.frame();
    assert_eq!(edge(&desk), border);
}

#[test]
fn a_folded_panel_is_not_taken_hold_of_to_resize_it() {
    let mut ui: Ui<Mine> = Ui::new(30, 8);
    ui.set_clock(Clock::Virtual(Duration::ZERO));
    let root = ui.root(Container::row());
    let panel = ui.add(root, Panel::collapsible(Panel::new("pane")).width(12));
    ui.set_resizable(panel, Resizable::Both);
    Panel::fold(&mut ui, panel, true);
    let mut app = Mine::default();
    ui.frame(&mut app, &mut Vec::new());
    assert_eq!(ui.rect(panel).w, 1);
    for (kind, x) in [(MouseKind::Press, 0), (MouseKind::Motion, 9), (MouseKind::Release, 9)] {
        let (px, py, shift, ctrl, alt) = (-1, -1, false, false, false);
        let event = MouseEvent { x, y: 0, button: 2, kind, px, py, shift, ctrl, alt };
        ui.dispatch_mouse(&mut app, &event);
        ui.frame(&mut app, &mut Vec::new());
    }
    assert_eq!(ui.rect(panel).w, 1);
}
