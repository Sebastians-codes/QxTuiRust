//! A titled frame around its children, which may fold away.

use std::any::Any;
use std::cell::RefCell;

use super::label::{LabelText, Read};
use crate::core::canvas::{Canvas, Part, PartState, Sign, TITLE};
use crate::core::theme::ThemeRole;
use crate::core::{App, Cx, Flags, Id, Node, Styled, Ui, View, Widget};
use crate::layout::Style;
use crate::render::frame::{self, BoxStyle};
use crate::render::{Shape, TextStyle, text, width};
use crate::terminal::{MouseEvent, MouseKind};
use crate::{Color, Point, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelEvent {
    /// Its chip folded it, or opened it again: an app may move the focus out of a pane that
    /// vanished.
    Folded(bool),
    /// The lead chip was clicked.
    LeadChip,
}

/// How a [`Panel`] marks its edges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PanelFrame {
    /// A rounded box with the title in its top edge.
    #[default]
    Box,
    /// The title and a thin rule across the top: panes read as sections set apart by space.
    Header,
}

/// Which way a [`Panel`] folds: to a column left or right, to a row up or down. The chip sits
/// at the right end for `Left` and at the left end for the others, and points the way the
/// panel folds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CollapseDirection {
    #[default]
    Left,
    Right,
    Up,
    Down,
}

impl CollapseDirection {
    fn upright(self) -> bool {
        matches!(self, Self::Up | Self::Down)
    }

    /// The arrow that folds the panel, and the one that opens it again.
    fn arrows(self) -> (&'static str, &'static str) {
        match self {
            Self::Left => ("‹", "›"),
            Self::Right => ("›", "‹"),
            Self::Up => ("▴", "▾"),
            Self::Down => ("▾", "▴"),
        }
    }
}

enum Title {
    Fixed(String),
    Live { read: RefCell<Read>, write: Write },
}

type Write = Box<dyn Fn(&dyn Any, &mut LabelText<'_>)>;

/// The size and floor an open panel had, along the way it folds.
#[derive(Clone, Copy, Debug, Default)]
struct Saved {
    size: Option<i32>,
    min: Option<i32>,
}

/// A frame with a title; its children are laid out inside it. With [`Panel::collapsible`] it
/// draws a chip on its top edge that folds it to a rail or a strip, which keeps the chip that
/// opens it again. The children stay, and a folded panel is not resized by a right drag.
pub struct Panel {
    title: Title,
    pub border_role: ThemeRole,
    pub title_role: ThemeRole,
    pub frame: PanelFrame,
    pub direction: CollapseDirection,
    /// The frame is drawn in the accent while the focus is inside.
    pub highlight_focus: bool,
    /// Whether the open panel wears its chip; off when the chip is somewhere else of the app's
    /// choosing. The rail keeps it either way.
    pub chip_when_open: bool,
    /// A chip of a cell or two left of the title, for something beside the panel, say a
    /// sidebar. It says [`PanelEvent::LeadChip`].
    pub lead_chip: Option<&'static str>,
    collapsible: bool,
    folded: Option<Saved>,
    chip_hot: bool,
    lead_hot: bool,
}

impl Panel {
    /// A panel titled `title`; none when empty.
    pub fn new(title: impl Into<String>) -> Node<Self> {
        Self::titled(Title::Fixed(title.into()))
    }

    /// A panel whose title `write` reads from the app, painted again when it reads
    /// differently.
    pub fn live<A: App>(write: impl Fn(&A, &mut LabelText<'_>) + 'static) -> Node<Self> {
        let write: Write = Box::new(move |app, out| {
            if let Some(app) = app.downcast_ref::<A>() {
                write(app, out);
            }
        });
        Self::titled(Title::Live { read: RefCell::default(), write })
    }

    fn titled(title: Title) -> Node<Self> {
        let panel = Panel {
            title,
            border_role: ThemeRole::Border,
            title_role: ThemeRole::Title,
            frame: PanelFrame::Box,
            direction: CollapseDirection::Left,
            highlight_focus: false,
            chip_when_open: true,
            lead_chip: None,
            collapsible: false,
            folded: None,
            chip_hot: false,
            lead_hot: false,
        };
        panel.styled(|s| s.child_inset = 1)
    }

    /// Lets it be folded: it wears a chip.
    pub fn collapsible(mut node: Node<Self>) -> Node<Self> {
        node.widget.collapsible = true;
        node
    }

    pub fn is_collapsible(&self) -> bool {
        self.collapsible
    }

    pub fn is_folded(&self) -> bool {
        self.folded.is_some()
    }

    /// Lets the panel be folded, or stops it, opening one that is.
    pub fn set_collapsible<A: App>(ui: &mut Ui<A>, panel: Id<Panel>, on: bool) {
        if ui.get(panel).is_none_or(|widget| widget.collapsible == on) {
            return;
        }
        if !on {
            Self::fold(ui, panel, false);
        }
        if let Some(widget) = ui.get_mut(panel) {
            widget.collapsible = on;
        }
    }

    /// Folds the panel, or opens it. Nothing for one that is not collapsible.
    pub fn fold<A: App>(ui: &mut Ui<A>, panel: Id<Panel>, folded: bool) {
        let rect = ui.rect(panel);
        let Some(mut style) = ui.style(panel).copied() else { return };
        // asked first: `get_mut` alone paints it again
        if ui.get(panel).is_none_or(|w| !w.collapsible || w.is_folded() == folded) {
            return;
        }
        let Some(widget) = ui.get_mut(panel) else { return };
        widget.refold(folded, &mut style, rect);
        if let Some(own) = ui.style_mut(panel) {
            *own = style;
        }
    }

    fn refold(&mut self, folded: bool, style: &mut Style, rect: Rect) {
        let upright = self.direction.upright();
        if folded {
            // the size it has, laid out or set by hand, is what opening gives back
            let (size, extent) =
                if upright { (style.height, rect.h) } else { (style.width, rect.w) };
            self.folded = Some(Saved { size: size.or((extent > 1).then_some(extent)), min: None });
            self.rail(style);
        } else if let Some(saved) = self.folded.take() {
            if upright {
                (style.height, style.min_height) = (saved.size, saved.min);
            } else {
                (style.width, style.min_width) = (saved.size, saved.min);
            }
        }
    }

    /// One column or row. A minimum would hold it open, so it waits for the panel to open.
    fn rail(&mut self, style: &mut Style) {
        let (size, min) = if self.direction.upright() {
            (&mut style.height, &mut style.min_height)
        } else {
            (&mut style.width, &mut style.min_width)
        };
        if let Some(saved) = &mut self.folded
            && min.is_some_and(|min| min > 1)
        {
            saved.min = *min;
        }
        (*size, *min) = (Some(1), None);
    }

    /// The chip's column; it is on the top row.
    fn chip(&self, width: i32) -> i32 {
        match (self.is_folded(), self.direction) {
            (true, _) => 0,
            (false, CollapseDirection::Left) => width.saturating_sub(2),
            (false, _) => 1,
        }
    }

    fn open_chip(&self) -> bool {
        self.collapsible && (self.chip_when_open || self.is_folded())
    }

    fn on_lead_chip(&self, at: Point) -> bool {
        let wide = |chip| width::of_text(chip).max(1);
        !self.is_folded()
            && at.y == 0
            && at.x >= 1
            && self.lead_chip.is_some_and(|chip| at.x < 1 + wide(chip))
    }

    /// The title, then a rule to the edge, with room left for the chips.
    fn header(&self, canvas: &mut Canvas<'_>, title: &str, focused: bool) {
        let theme = canvas.theme();
        let width = canvas.width();
        let lead = self.lead_chip.is_some() && width > 6;
        // a column in at each end, level with the content
        let mut x = if lead { 3 } else { 1 };
        let mut end = width - 1;
        if self.open_chip() {
            if self.direction == CollapseDirection::Left {
                end -= 2;
            } else {
                x += 2;
            }
        }
        if !title.is_empty() && end - x > 4 {
            let fg = if focused { theme.accent } else { theme.get(self.title_role) };
            let style = TextStyle { fg, bg: Color::DEFAULT, bold: true };
            let line = text::ellipsize(title, (end - x - 2).min(width - x));
            // with nothing before it, it is drawn over the content
            let over = x == 1 && canvas.places_texts();
            let by = if over { TITLE - x } else { 0 };
            x += canvas.text_by((x, by as f32), 0, &line, style) + 1;
            if over && x < end {
                // it ends a column later, and the rule begins as far from it as ever
                let (area, stands) = (Rect::new(x, 0, 1, 1), Some(Color::DEFAULT));
                canvas.shape(Shape {
                    area,
                    stands,
                    every: true,
                    fill_alpha: 0,
                    ..Shape::default()
                });
            }
        }
        let fg = if focused { theme.accent } else { theme.faint };
        canvas.hline(x, 0, end - x, fg, '─');
    }
}

impl Styled for Panel {}

impl<A: App> Widget<A> for Panel {
    type Event = PanelEvent;

    fn flags(&self) -> Flags {
        Flags {
            clickable: self.collapsible || self.lead_chip.is_some(),
            keeps_size: self.is_folded(),
            as_painted: true,
            ..Flags::default()
        }
    }

    fn watch(&self, cx: &View<'_, A>) -> u64 {
        match &self.title {
            Title::Fixed(_) => {
                cx.never_watches();
                0
            }
            Title::Live { read, write } => read.borrow_mut().refresh(|out| write(cx.app, out)),
        }
    }

    fn resized(&mut self, cx: &mut Cx<'_, A, PanelEvent>, _from: Rect, to: Rect) {
        // folded before it was ever laid out, or given a size while folded: it learns that
        // size now
        let extent = if self.direction.upright() { to.h } else { to.w };
        let me = cx.ui.me();
        let Some(mut style) = cx.ui.style(me).copied() else { return };
        let size = if self.direction.upright() { style.height } else { style.width };
        let Some(saved) = &mut self.folded else { return };
        if extent > 1 && size != Some(1) {
            saved.size = size.or(Some(extent));
            self.rail(&mut style);
            if let Some(own) = cx.ui.style_mut(me) {
                *own = style;
            }
        }
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        canvas.fill(Color::DEFAULT);
        let theme = canvas.theme();
        let (fold, open) = self.direction.arrows();
        let (width, height) = (canvas.width(), canvas.height());
        let chip_bg = if self.chip_hot { theme.title } else { theme.accent };
        let chip = TextStyle { fg: canvas.ink_on(chip_bg), bg: chip_bg, bold: true };
        // the arrows are drawn, where there is a graphical look
        let arrow = |canvas: &mut Canvas<'_>, x, mark, ink, ground| {
            if let Some(sign) = Sign::of(mark) {
                let part = Part::Mark { sign, ink, ground };
                canvas.part(part, Rect::new(x, 0, 1, 1), PartState::default());
            }
        };
        if self.is_folded() {
            if self.frame == PanelFrame::Header {
                // a quiet rail: the arrow and a faint line along it
                arrow(canvas, 0, open, chip_bg, Color::DEFAULT);
                canvas.text(0, 0, open, TextStyle { fg: chip_bg, bg: Color::DEFAULT, bold: true });
                if self.direction.upright() {
                    canvas.hline(1, 0, width - 1, theme.faint, '─');
                } else {
                    canvas.vline(0, 1, height - 1, theme.faint, '│');
                }
            } else {
                let state = PartState { hover: self.chip_hot, ..PartState::default() };
                canvas.part(Part::Badge(chip_bg), Rect::new(0, 0, 1, 1), state);
                arrow(canvas, 0, open, chip.fg, chip_bg);
                canvas.text(0, 0, open, chip);
            }
            return;
        }
        let focused = self.highlight_focus && cx.has_focus_within();
        if let Title::Live { read, write } = &self.title {
            read.borrow_mut().refresh(|out| write(cx.app, out));
        }
        let read;
        let title = match &self.title {
            Title::Fixed(title) => title.as_str(),
            Title::Live { read: live, .. } => {
                read = live.borrow();
                read.text()
            }
        };
        if self.frame == PanelFrame::Header {
            canvas.part(
                Part::TitleBar(Color::DEFAULT),
                Rect::new(0, 0, width, 1),
                PartState::default(),
            );
            self.header(canvas, title, focused);
        } else {
            let border = if focused { theme.accent } else { theme.get(self.border_role) };
            // over the content, or behind a chip
            let behind = self.lead_chip.is_some() && width > 6
                || self.open_chip() && self.direction != CollapseDirection::Left;
            let at = if behind { frame::TITLE } else { TITLE };
            let title = (!title.is_empty()).then_some((title, at));
            let area = Rect::new(0, 0, width, height);
            let fg = theme.get(self.title_role);
            canvas.frame_from(area, &BoxStyle::ROUNDED, Some(border), title, Some(fg));
        }
        if let Some(lead) = self.lead_chip
            && width > 6
        {
            let bg = if self.lead_hot { theme.title } else { theme.accent };
            let wide = width::of_text(lead).max(1);
            canvas.part(Part::Badge(bg), Rect::new(1, 0, wide, 1), PartState::default());
            canvas.text(1, 0, lead, TextStyle { bg, ..chip });
        }
        if self.open_chip() {
            let style = if self.frame == PanelFrame::Header {
                // no block: a slim arrow, brighter under the pointer
                let fg = if self.chip_hot { theme.accent } else { theme.dim };
                TextStyle { fg, bg: Color::DEFAULT, bold: self.chip_hot }
            } else {
                canvas.part(
                    Part::Badge(chip_bg),
                    Rect::new(self.chip(width), 0, 1, 1),
                    PartState::default(),
                );
                chip
            };
            arrow(canvas, self.chip(width), fold, style.fg, style.bg);
            canvas.text(self.chip(width), 0, fold, style);
        }
    }

    fn mouse(&mut self, cx: &mut Cx<'_, A, PanelEvent>, event: &MouseEvent) -> bool {
        if !matches!(event.kind, MouseKind::Motion | MouseKind::Press) {
            return false;
        }
        let rect = cx.ui.rect();
        let at = Point::new(event.x.saturating_sub(rect.x), event.y.saturating_sub(rect.y));
        let lead = self.on_lead_chip(at);
        // left as it was while there is no chip to be over
        let chip =
            if self.open_chip() { at == Point::new(self.chip(rect.w), 0) } else { self.chip_hot };
        if (lead, chip) != (self.lead_hot, self.chip_hot) {
            (self.lead_hot, self.chip_hot) = (lead, chip);
            cx.ui.repaint();
        }
        // never used: children and drags behave as usual
        false
    }

    fn click(&mut self, cx: &mut Cx<'_, A, PanelEvent>, at: Point) {
        if self.on_lead_chip(at) {
            cx.ui.emit(PanelEvent::LeadChip);
            return;
        }
        let rect = cx.ui.rect();
        if !self.collapsible || !self.open_chip() || at != Point::new(self.chip(rect.w), 0) {
            return;
        }
        let me = cx.ui.me();
        let Some(mut style) = cx.ui.style(me).copied() else { return };
        let folded = !self.is_folded();
        self.refold(folded, &mut style, rect);
        if let Some(own) = cx.ui.style_mut(me) {
            *own = style;
        }
        cx.ui.repaint();
        cx.ui.emit(PanelEvent::Folded(folded));
    }
}

#[cfg(test)]
mod tests;
