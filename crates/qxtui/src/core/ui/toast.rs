//! A note over the screen that goes by itself. It takes no press and no key, and the hover and
//! the keyboard stay as they are when it comes and when it goes.

use std::cell::RefCell;

use super::*;
use crate::core::canvas::{Canvas, Part, PartState, Sign};
use crate::render::frame::BoxStyle;
use crate::render::text::ellipsize;
use crate::render::width;
use crate::render::wrap::wrap;

/// What a toast reports: the colour of its frame and its icon. The text is always the theme's
/// own on the ground of a panel, which reads in any theme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToastKind {
    #[default]
    Info,
    Success,
    Warning,
    Error,
}

impl ToastKind {
    pub fn role(self) -> ThemeRole {
        match self {
            Self::Info => ThemeRole::Accent,
            Self::Success => ThemeRole::Success,
            Self::Warning => ThemeRole::Warning,
            Self::Error => ThemeRole::Danger,
        }
    }

    /// One column wide.
    pub fn icon(self) -> char {
        match self {
            Self::Info => 'i',
            Self::Success => '✓',
            Self::Warning => '!',
            Self::Error => '✗',
        }
    }

    fn sign(self) -> Sign {
        match self {
            Self::Info => Sign::Info,
            Self::Success => Sign::Tick,
            Self::Warning => Sign::Warning,
            Self::Error => Sign::Cross,
        }
    }
}

/// Where a toast sits in the part of the screen toasts keep to, see [`Ui::set_toast_area`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToastPlacement {
    #[default]
    BottomCenter,
    BottomRight,
    TopCenter,
    TopRight,
}

/// What [`Ui::toast`] shows; a plain text is one of the [`ToastKind::Info`] kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toast {
    /// Wrapped to the box, in at most four lines.
    pub text: String,
    pub kind: ToastKind,
    pub lasts: Duration,
    pub frame: BoxStyle,
    /// Shows it as a desktop notice too, for a result that comes while the person looks at
    /// another window. [`Ui::set_desktop_toasts`] does so for every toast.
    pub desktop: bool,
    /// The notice's title, in place of the one from [`Ui::set_desktop_title`].
    pub desktop_title: Option<String>,
}

impl Default for Toast {
    fn default() -> Self {
        Self {
            text: String::new(),
            kind: ToastKind::Info,
            lasts: Duration::from_millis(2500),
            frame: BoxStyle::ROUNDED,
            desktop: false,
            desktop_title: None,
        }
    }
}

impl From<String> for Toast {
    fn from(text: String) -> Self {
        Self { text, ..Self::default() }
    }
}

impl From<&str> for Toast {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

type Area<A> = Box<dyn Fn(&View<'_, A>, Rect) -> Rect>;

/// What holds for every toast of a `Ui`, and the one that is up.
pub(super) struct Toasts<A: App> {
    placement: ToastPlacement,
    area: Option<Area<A>>,
    desktop: bool,
    title: Option<String>,
    pub(super) open: Option<WidgetId>,
    /// The first row below the boxes of the other overlays, menus left out.
    pub(super) below: i32,
}

impl<A: App> Default for Toasts<A> {
    fn default() -> Self {
        Self {
            placement: ToastPlacement::default(),
            area: None,
            desktop: false,
            title: None,
            open: None,
            below: 0,
        }
    }
}

impl<A: App> Ui<A> {
    /// Shows a note that goes by itself, in place of the one that is up: a text, or a
    /// [`Toast`] for more than that.
    pub fn toast(&mut self, toast: impl Into<Toast>) {
        let toast = toast.into();
        if let Some(up) = self.store.toasts.open {
            self.close(up);
        }
        if toast.desktop || self.store.toasts.desktop {
            let title = toast.desktop_title.clone().or_else(|| self.store.toasts.title.clone());
            self.notify_desktop(title.as_deref().unwrap_or("qxtui"), &toast.text);
        }
        let index = self.insert(Node { style: Style::default(), widget: ToastBox::new(toast) });
        self.store.toasts.open = Some(self.store.id(index));
        self.push_layer(index, None);
    }

    pub fn set_toast_placement(&mut self, placement: ToastPlacement) {
        self.store.toasts.placement = placement;
    }

    /// The part of the screen toasts keep to, all of it from the start: `area` is given the
    /// screen, and is asked again each frame one is up. An area too small for a toast counts as
    /// the whole screen.
    pub fn set_toast_area(&mut self, area: impl Fn(&View<'_, A>, Rect) -> Rect + 'static) {
        self.store.toasts.area = Some(Box::new(area));
    }

    /// Whether every toast is a desktop notice too. Off from the start.
    pub fn set_desktop_toasts(&mut self, on: bool) {
        self.store.toasts.desktop = on;
    }

    /// The title of the desktop notices toasts make, best the app's name.
    pub fn set_desktop_title(&mut self, title: impl Into<String>) {
        self.store.toasts.title = Some(title.into());
    }
}

const MAX_WIDTH: i32 = 72;
const MAX_LINES: usize = 4;
/// The columns beside the text: border, blank, icon, blank, and blank, border.
const CHROME: i32 = 6;

struct ToastBox {
    toast: Toast,
    // the box is asked for every frame, and wrapping allocates
    lines: RefCell<Lines>,
}

#[derive(Default)]
struct Lines {
    /// What they were wrapped to.
    room: i32,
    widest: i32,
    text: Vec<String>,
}

impl Lines {
    fn fit(&mut self, text: &str, room: i32) {
        if self.room == room {
            return;
        }
        let lines: Vec<&str> =
            text.split('\n').flat_map(|line| wrap(line.trim_end(), room)).collect();
        self.text = if lines.len() > MAX_LINES {
            let (shown, rest) = lines.split_at(MAX_LINES - 1);
            let last = ellipsize(&rest.join(" "), room).into_owned();
            shown.iter().map(|&line| line.to_owned()).chain([last]).collect()
        } else {
            lines.into_iter().map(str::to_owned).collect()
        };
        self.widest = self.text.iter().map(|line| width::of_text(line)).max().unwrap_or(0);
        self.room = room;
    }
}

impl ToastBox {
    fn new(mut toast: Toast) -> Self {
        toast.text.retain(|c| c != '\r');
        Self { toast, lines: RefCell::default() }
    }

    fn rect<A: App>(&self, cx: &View<'_, A>, screen: Rect) -> Rect {
        let toasts = &cx.store.toasts;
        let at_top = cx.overlays_at_top();
        // a band of the terminal keeps all of its rows
        let area = match &toasts.area {
            Some(area) if !at_top => within(area(cx, screen), screen),
            _ => screen,
        };
        // a box with none of its text would only hide what is there
        if !at_top && !fits(area) && !cx.original_look() {
            return Rect::default();
        }
        let mut lines = self.lines.borrow_mut();
        lines.fit(&self.toast.text, (MAX_WIDTH.min(area.w - 2) - CHROME).max(1));
        let w = lines.widest.saturating_add(CHROME).min(area.w);
        let wanted = lines.text.len() as i32 + 2;
        let (centre, right) = (area.x + (area.w - w) / 2, area.right() - w - 1);
        if at_top {
            // the band makes itself as high as this box, so the rows it has now are no limit.
            // Below what the others show, as a picker's search line
            return Rect::new(centre, toasts.below, w, wanted);
        }
        let h = wanted.min(area.h);
        let (top, bottom) = ((area.y + 1).min(area.bottom() - h), area.bottom() - h - 1);
        let (x, y) = match toasts.placement {
            ToastPlacement::BottomCenter => (centre, bottom),
            ToastPlacement::BottomRight => (right, bottom),
            ToastPlacement::TopCenter => (centre, top),
            ToastPlacement::TopRight => (right, top),
        };
        Rect::new(x.max(area.x), y.max(area.y), w, h)
    }
}

/// What of `area` lies on the screen; the whole screen when no toast would fit in that:
/// better seen in the wrong place than not at all.
fn within(area: Rect, screen: Rect) -> Rect {
    let area = area.intersect(screen);
    if fits(area) { area } else { screen }
}

/// Whether a toast has room there for something of its text.
fn fits(area: Rect) -> bool {
    area.w > CHROME && area.h >= 3
}

impl<A: App> Widget<A> for ToastBox {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { as_painted: true, ..Flags::default() }
    }

    fn overlay(&self) -> Overlay {
        Overlay { kind: OverlayKind::Hint, ..Overlay::default() }
    }

    fn overlay_box(&self, cx: &View<'_, A>, screen: Rect) -> Option<Rect> {
        Some(self.rect(cx, screen))
    }

    fn hit_test(&self, _cx: &View<'_, A>, _x: i32, _y: i32) -> bool {
        false
    }

    fn mounted(&mut self, cx: &mut Cx<'_, A, ()>) {
        cx.ui.after(0, self.toast.lasts);
    }

    fn tick(&mut self, cx: &mut Cx<'_, A, ()>, _key: u32, _cycle: i64) {
        let me = cx.ui.me();
        cx.ui.close(me);
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let theme = canvas.theme();
        let (text, panel, edge) =
            (theme.text, theme.panel_bg, canvas.color(self.toast.kind.role()));
        let b = self.rect(cx, cx.rect());
        if b.is_empty() {
            return;
        }
        for y in b.y..b.bottom() {
            for x in b.x..b.right() {
                if let Some(cell) = canvas.cell(x, y) {
                    *cell = Cell::new(' ', text, panel);
                }
            }
        }
        canvas.frame_clipped(b, &self.toast.frame, Some(edge), None, None);
        // the kind's colour, which the frame has where no shapes are drawn
        let strip = Part::Strip { ink: edge, ground: panel };
        canvas.part(strip, Rect::new(b.x, b.y, 1, b.h), PartState::default());
        let spot = PartState { current: true, ..PartState::default() };
        let disc = Part::Disc { ink: edge, ground: panel };
        let around = Rect::new(b.x + 1, b.y + 1, 3, 1);
        canvas.part(disc, around, spot);
        let mut utf8 = [0; 4];
        let icon = self.toast.kind.icon().encode_utf8(&mut utf8);
        // a font may have a mark that is wider than its cell
        let sign = self.toast.kind.sign();
        canvas.part(Part::Mark { sign, ink: edge, ground: panel }, around, spot);
        canvas.text(b.x + 2, b.y + 1, icon, TextStyle { fg: edge, bg: panel, bold: true });
        let look = TextStyle { fg: text, bg: panel, bold: false };
        let room = (b.h - 2).max(0) as usize;
        for (i, line) in self.lines.get_mut().text.iter().take(room).enumerate() {
            canvas.text(b.x + 4, b.y + 1 + i as i32, line, look);
        }
    }
}
