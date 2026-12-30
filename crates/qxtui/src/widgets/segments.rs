//! A choice between a few, side by side on one track.

use crate::core::canvas::parts::{LIT_GREY, TRACK_GREY, grey_on};
use crate::core::canvas::{Canvas, Part, PartState};
use crate::core::theme::ThemeRole;
use crate::core::{App, Cx, Flags, Id, Node, Styled, Ui, View, Widget, WidgetId};
use crate::render::{TextStyle, width};
use crate::terminal::{Key, KeyEvent, MouseEvent, MouseKind, PointerShape};
use crate::{Color, Point, Rect, Size};

use super::settings::{fill, plain};

/// What the pieces of a control are painted with.
pub(super) struct Tones {
    /// What the control stands on, and the same under the pointer.
    pub track: Color,
    pub lit: Color,
    pub accent: Color,
    /// Text on the accent.
    pub ink: Color,
    pub text: Color,
    pub title: Color,
    pub dim: Color,
}

impl Tones {
    pub(super) fn of(canvas: &Canvas<'_>) -> Self {
        let panel = canvas.color(ThemeRole::PanelBg);
        let ground = if panel.is_default() { canvas.theme().overlay_ground() } else { panel };
        let accent = canvas.color(ThemeRole::Accent);
        let bright = accent.to_rgb().luma() >= 128;
        Self {
            track: grey_on(ground, TRACK_GREY),
            lit: grey_on(ground, LIT_GREY),
            accent,
            ink: Color::palette(if bright { 232 } else { 231 }),
            text: canvas.color(ThemeRole::Text),
            title: canvas.color(ThemeRole::Title),
            dim: canvas.color(ThemeRole::Dim),
        }
    }
}

/// A pill `inside` wide with half a cell's edge at each end, on a ground of `under`.
pub(super) fn caps(
    canvas: &mut Canvas<'_>,
    x: i32,
    y: i32,
    inside: i32,
    fill_with: Color,
    under: Color,
) {
    canvas.text(x, y, "▐", plain(fill_with, under));
    fill(canvas, Rect::new(x + 1, y, inside, 1), fill_with, fill_with);
    canvas.text(x + 1 + inside, y, "▌", plain(fill_with, under));
}

/// The strip as a widget paints it now: the look of [`Segments`], for a widget that has one
/// among other things of its own.
#[derive(Clone, Copy, Debug)]
pub struct Strip<'a, S> {
    pub options: &'a [S],
    /// The option chosen, by its index.
    pub current: usize,
    /// Where the pointer is, in the canvas's cells.
    pub pointer: Option<(i32, i32)>,
    /// A button is held on it.
    pub pressed: bool,
    /// The keyboard is on it.
    pub focused: bool,
    pub disabled: bool,
    /// The ground it lies on.
    pub under: Color,
}

impl<S: AsRef<str>> Strip<'_, S> {
    /// Its columns: a blank at each side of each option and a cap at each end.
    pub fn width(options: &[S]) -> i32 {
        options.iter().map(|o| width::of_text(o.as_ref()) + 2).sum::<i32>() + 2
    }

    /// Which option is at column `x`, counted from the strip's left; a cap goes with the
    /// option beside it.
    pub fn at(options: &[S], x: i32) -> Option<usize> {
        let mut right = 1;
        let last = options.len().checked_sub(1)?;
        if x < 0 || x >= Self::width(options) {
            return None;
        }
        for (i, option) in options.iter().enumerate() {
            right += width::of_text(option.as_ref()) + 2;
            if x < right {
                return Some(i);
            }
        }
        Some(last)
    }

    /// Paints it from `(x, y)` and tells `placed` the cells of each option.
    pub fn paint(
        &self,
        canvas: &mut Canvas<'_>,
        (x, y): (i32, i32),
        mut placed: impl FnMut(usize, Rect),
    ) {
        let c = Tones::of(canvas);
        let (options, under) = (self.options, self.under);
        let track = match self.focused {
            true => c.track.mix(c.accent, 0.35),
            false => c.track,
        };
        let strip = Self::width(options);
        canvas.part(Part::Trough(track), Rect::new(x, y, strip, 1), PartState::default());
        caps(canvas, x, y, strip - 2, track, under);
        let mut left = x + 1;
        for (i, option) in options.iter().enumerate() {
            let option = option.as_ref();
            let area = Rect::new(left, y, width::of_text(option) + 2, 1);
            let on = i == self.current;
            let over = !self.disabled && self.pointer.is_some_and(|(x, y)| area.contains(x, y));
            let back = match () {
                _ if on && self.disabled => c.lit,
                _ if on => c.accent,
                _ if over => c.lit,
                _ => track,
            };
            // the end segments have their cap with them
            let caps = (i32::from(i == 0), i32::from(i + 1 == options.len()));
            let piece = Rect::new(area.x - caps.0, y, area.w + caps.0 + caps.1, 1);
            let state = PartState {
                hover: over,
                current: on,
                pressed: over && self.pressed,
                focus: on && self.focused,
                disabled: self.disabled,
            };
            canvas.part(Part::Segment(back), piece, state);
            fill(canvas, area, c.text, back);
            let fg = match () {
                _ if self.disabled => c.dim,
                _ if on => c.ink,
                _ => c.text,
            };
            // in the middle of what is drawn, with the caps
            let spare = piece.w - width::of_text(option);
            let by = (piece.x - left - 1) as f32 + spare as f32 / 2.0;
            let style = TextStyle { fg, bg: back, bold: on };
            canvas.text_by((left + 1, by), y, option, style);
            // the caps beside the end segments take their colour
            if i == 0 {
                canvas.text(x, y, "▐", plain(back, under));
            }
            if i + 1 == options.len() {
                canvas.text(area.right(), y, "▌", plain(back, under));
            }
            placed(i, area);
            left = area.right();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegmentsEvent {
    /// The user chose this option, by its index: with a click, also on the one already chosen,
    /// or with the arrows. With a key the keyboard is on the choice, and an app that moves it
    /// on a choice should leave it there.
    Chosen { option: usize, by_key: bool },
}

/// A choice between a few options shown side by side, the chosen one lit. A click chooses, and
/// while it has the keyboard so do Left, Right, Home and End.
#[derive(Debug)]
pub struct Segments {
    options: Vec<String>,
    current: usize,
    /// Shows the choice without letting it be changed.
    pub disabled: bool,
    /// Takes the keyboard.
    pub focusable: bool,
    /// The ground it lies on.
    pub background: ThemeRole,
    /// The option under the pointer.
    hover: Option<usize>,
}

impl Segments {
    pub fn new<S: Into<String>>(options: impl IntoIterator<Item = S>) -> Node<Self> {
        let segments = Segments {
            options: options.into_iter().map(Into::into).collect(),
            current: 0,
            disabled: false,
            focusable: true,
            background: ThemeRole::PanelBg,
            hover: None,
        };
        let wide = Strip::width(&segments.options);
        segments.styled(|s| {
            s.width = Some(wide);
            s.height = Some(1);
        })
    }

    pub fn current(&self) -> usize {
        self.current
    }

    /// Shows `option` as the chosen one; says nothing.
    pub fn set_current<A: App>(ui: &mut Ui<A>, segments: Id<Segments>, option: usize) {
        // asked first: `get_mut` alone paints it again
        if ui.get(segments).is_none_or(|widget| widget.current == option) {
            return;
        }
        if let Some(widget) = ui.get_mut(segments) {
            widget.current = option.min(widget.options.len().saturating_sub(1));
        }
    }

    fn choose<A: App>(&mut self, cx: &mut Cx<'_, A, SegmentsEvent>, option: usize, by_key: bool) {
        self.current = option;
        cx.ui.repaint();
        cx.ui.emit(SegmentsEvent::Chosen { option, by_key });
    }
}

impl Styled for Segments {}

impl<A: App> Widget<A> for Segments {
    type Event = SegmentsEvent;

    fn flags(&self) -> Flags {
        Flags {
            focusable: self.focusable && !self.disabled,
            clickable: true,
            as_painted: true,
            ..Flags::default()
        }
    }

    fn measure(&mut self, _cx: &View<'_, A>, _room: Size) -> Size {
        Size::new(Strip::width(&self.options), 1)
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let under = canvas.color(self.background);
        canvas.fill(under);
        let pointer = self.hover.and_then(|_| cx.pointer());
        let rect = cx.rect_of(cx.me());
        let strip = Strip {
            options: &self.options,
            current: self.current,
            pointer: pointer.map(|at| (at.x - rect.x, at.y - rect.y)),
            pressed: cx.pressed(),
            focused: cx.focused(),
            disabled: self.disabled,
            under,
        };
        strip.paint(canvas, (0, 0), |_, _| {});
    }

    fn key(&mut self, cx: &mut Cx<'_, A, SegmentsEvent>, key: &KeyEvent) -> bool {
        let last = self.options.len().saturating_sub(1);
        if self.disabled || key.ctrl || key.alt {
            return false;
        }
        let to = match key.key {
            Key::Left => self.current.saturating_sub(1),
            Key::Right => (self.current + 1).min(last),
            Key::Home => 0,
            Key::End => last,
            _ => return false,
        };
        if to != self.current {
            self.choose(cx, to, true);
        }
        true
    }

    fn pointer_shape(&self, cx: &View<'_, A>, at: Point) -> Option<PointerShape> {
        let option = Strip::at(&self.options, at.x.saturating_sub(cx.rect().x));
        (!self.disabled && option.is_some()).then_some(PointerShape::Hand)
    }

    fn click(&mut self, cx: &mut Cx<'_, A, SegmentsEvent>, at: Point) {
        if !self.disabled
            && let Some(option) = Strip::at(&self.options, at.x)
        {
            self.choose(cx, option, false);
        }
    }

    fn mouse(&mut self, cx: &mut Cx<'_, A, SegmentsEvent>, event: &MouseEvent) -> bool {
        if event.kind == MouseKind::Motion {
            let over = Strip::at(&self.options, event.x - cx.ui.rect().x);
            if over != self.hover {
                self.hover = over;
                cx.ui.repaint();
            }
        }
        false
    }

    fn pointer_left(&mut self, cx: &mut Cx<'_, A, SegmentsEvent>, _to: WidgetId) {
        self.hover = None;
        cx.ui.repaint();
    }
}

#[cfg(test)]
mod tests;
