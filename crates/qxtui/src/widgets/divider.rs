//! A line the user drags to size the widget beside it.

use crate::core::canvas::Canvas;
use crate::core::canvas::{Part, PartState};
use crate::core::theme::ThemeRole;
use crate::core::{App, Cx, Flags, Id, Node, Styled, Ui, View, Widget, WidgetId};
use crate::render::TextStyle;
use crate::terminal::{Key, KeyEvent, MouseEvent, MouseKind};
use crate::{Color, Point};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DividerEvent {
    /// The user sized the pane: it has this many cells now.
    Resized(i32),
}

/// A one-cell line beside a sidebar or a bottom panel. It sizes the sibling added just before
/// it, or with [`Divider::after`] the one added just after: its width, or its height when
/// [`Divider::stacked`]. A double click puts the pane back to the size it started with.
///
/// Where [`crate::widgets::Split`] owns two panes, a divider sits in any row or column, so a
/// layout can have bars on both sides, or hide one by collapsing it and its divider.
#[derive(Debug)]
pub struct Divider {
    /// Fewest cells the pane keeps.
    pub min: i32,
    /// Most cells the pane takes.
    pub max: i32,
    /// The line's background; the terminal's own when `None`.
    pub background: Option<ThemeRole>,
    /// Takes the keyboard, and the arrows size the pane.
    pub focusable: bool,
    stacked: bool,
    after: bool,
    size: i32,
    home: i32,
    /// Where the line was taken, and the pane's size then.
    drag: Option<(i32, i32)>,
    /// The pointer left that cell: a drag, not a click.
    moved: bool,
    /// The click before was a drag's end.
    after_drag: bool,
    /// The pane that was given a size, and which.
    applied: Option<(WidgetId, i32)>,
}

impl Divider {
    /// A vertical line that sizes the width of the pane, `size` cells to begin with. That first
    /// size is taken as given: the limits hold for every size asked for later.
    pub fn new(size: i32) -> Node<Self> {
        Self::laid(size, false)
    }

    /// A horizontal line that sizes the height of the pane.
    pub fn stacked(size: i32) -> Node<Self> {
        Self::laid(size, true)
    }

    fn laid(size: i32, stacked: bool) -> Node<Self> {
        let divider = Divider {
            min: 4,
            max: i32::MAX,
            background: None,
            focusable: false,
            stacked,
            after: false,
            size,
            home: size,
            drag: None,
            moved: false,
            after_drag: false,
            applied: None,
        };
        divider.styled(|s| {
            if stacked {
                s.height = Some(1);
            } else {
                s.width = Some(1);
            }
        })
    }

    /// The pane comes after the line, right of it or below: dragging towards it makes it
    /// smaller.
    pub fn after(mut node: Node<Self>) -> Node<Self> {
        node.widget.after = true;
        node
    }

    /// The pane's size in cells, to keep in settings.
    pub fn size(&self) -> i32 {
        self.size
    }

    /// Gives the pane `size` cells, within the limits.
    pub fn set_size<A: App>(ui: &mut Ui<A>, divider: Id<Divider>, size: i32) {
        // asked first: `get_mut` alone paints it again
        if ui.get(divider).is_none_or(|widget| widget.size == size) {
            return;
        }
        let Some(widget) = ui.get_mut(divider) else { return };
        widget.size = widget.clamped(size);
        let (size, after, stacked) = (widget.size, widget.after, widget.stacked);
        let Some(pane) = beside(ui, divider.into(), after) else { return };
        // noted, or the next frame gives it again over what the app sets on the pane meanwhile
        if let Some(widget) = ui.get_mut(divider) {
            widget.applied = Some((pane, size));
        }
        give(ui, pane, size, stacked);
    }

    fn clamped(&self, size: i32) -> i32 {
        size.clamp(self.min, self.max.max(self.min))
    }

    /// The user's sizing of the pane.
    fn resize<A: App>(&mut self, cx: &mut Cx<'_, A, DividerEvent>, size: i32) {
        // asking for another size hands the pane its size again, though a limit stops the line
        if size == self.size {
            return;
        }
        let before = self.size;
        self.size = self.clamped(size);
        self.applied = None;
        self.hand_over(cx);
        cx.ui.repaint();
        if self.size != before {
            cx.ui.emit(DividerEvent::Resized(self.size));
        }
    }

    /// Hands the pane its size, when it or the size is new to it: a size set on the pane by
    /// another hand stays until then.
    fn hand_over<A: App>(&mut self, cx: &mut Cx<'_, A, DividerEvent>) {
        let me = cx.ui.me();
        let Some(pane) = beside(&cx.ui, me, self.after) else { return };
        if self.applied != Some((pane, self.size)) {
            self.applied = Some((pane, self.size));
            give(&mut cx.ui, pane, self.size, self.stacked);
        }
    }
}

/// The sibling just before `of`, or just after it.
fn beside<A: App>(ui: &Ui<A>, of: WidgetId, after: bool) -> Option<WidgetId> {
    let mut before = None;
    let mut siblings = ui.children(ui.parent(of)?);
    while let Some(sibling) = siblings.next() {
        if sibling == of {
            return if after { siblings.next() } else { before };
        }
        before = Some(sibling);
    }
    None
}

fn give<A: App>(ui: &mut Ui<A>, pane: WidgetId, size: i32, stacked: bool) {
    let Some(style) = ui.style_mut(pane) else { return };
    if stacked {
        style.height = Some(size);
    } else {
        style.width = Some(size);
    }
    style.shrink = 0.0;
}

impl Styled for Divider {}

impl<A: App> Widget<A> for Divider {
    type Event = DividerEvent;

    fn flags(&self) -> Flags {
        Flags {
            focusable: self.focusable,
            clickable: true,
            captures_mouse: true,
            as_painted: true,
            ..Flags::default()
        }
    }

    // before the first layout, which is when the pane's size first counts
    fn mounted(&mut self, cx: &mut Cx<'_, A, DividerEvent>) {
        self.hand_over(cx);
    }

    fn resized(&mut self, cx: &mut Cx<'_, A, DividerEvent>, _from: crate::Rect, _to: crate::Rect) {
        self.hand_over(cx);
    }

    fn prepare(&mut self, cx: &mut Cx<'_, A, DividerEvent>) {
        self.hand_over(cx);
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let theme = canvas.theme();
        let fg = if self.drag.is_some() || cx.focused() {
            theme.accent
        } else if cx.hovered() {
            theme.dim
        } else {
            theme.border
        };
        let bg = self.background.map_or(Color::DEFAULT, |role| theme.get(role));
        let style = TextStyle { fg, bg, bold: false };
        let held = self.drag.is_some();
        let state = PartState {
            hover: cx.hovered(),
            pressed: held,
            focus: cx.focused(),
            ..Default::default()
        };
        canvas.part(Part::Line(bg, Color::DEFAULT), canvas.bounds(), state);
        canvas.part(Part::Grip, canvas.bounds(), state);
        if self.stacked {
            for x in 0..canvas.width() {
                canvas.text(x, 0, "─", style);
            }
        } else {
            for y in 0..canvas.height() {
                canvas.text(0, y, "│", style);
            }
        }
    }

    fn mouse(&mut self, cx: &mut Cx<'_, A, DividerEvent>, event: &MouseEvent) -> bool {
        let at = if self.stacked { event.y } else { event.x };
        match event.kind {
            MouseKind::Press if event.button == 0 => {
                self.drag = Some((at, self.size));
                self.moved = false;
                true
            }
            MouseKind::Motion => {
                // the line lights under the pointer
                cx.ui.repaint();
                let Some((from, start)) = self.drag else { return false };
                let moved = at.saturating_sub(from);
                self.moved |= moved != 0;
                let moved = if self.after { moved.saturating_neg() } else { moved };
                // clamped first: a line held at its limit asks for nothing new, so a size
                // set on the pane by another hand stays
                let size = self.clamped(start.saturating_add(moved));
                self.resize(cx, size);
                true
            }
            MouseKind::Release if self.drag.is_some() => {
                self.moved |= self.drag.take().is_some_and(|(from, _)| from != at);
                cx.ui.repaint();
                // unused: the line is clicked, and two clicks left alone are a double click
                false
            }
            _ => false,
        }
    }

    // a drag ends in a click too, which is half of no double click
    fn click(&mut self, cx: &mut Cx<'_, A, DividerEvent>, _at: Point) {
        if self.moved || self.after_drag {
            cx.ui.forget_click();
        }
        self.after_drag = self.moved;
    }

    fn double_click(&mut self, cx: &mut Cx<'_, A, DividerEvent>, _at: Point) {
        self.resize(cx, self.home);
    }

    fn key(&mut self, cx: &mut Cx<'_, A, DividerEvent>, key: &KeyEvent) -> bool {
        if cx.ui.focused() != Some(cx.ui.me()) {
            return false;
        }
        let grow = if self.after { -1 } else { 1 };
        let size = match (key.key, self.stacked) {
            (Key::Left, false) | (Key::Up, true) => self.size.saturating_sub(grow),
            (Key::Right, false) | (Key::Down, true) => self.size.saturating_add(grow),
            (Key::Home, _) => self.home,
            _ => return false,
        };
        self.resize(cx, size);
        true
    }
}

#[cfg(test)]
mod tests;
