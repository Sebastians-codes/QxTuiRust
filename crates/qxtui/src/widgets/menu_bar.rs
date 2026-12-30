//! The bar across the top of a desktop app: menu titles, a search box and buttons.

use std::any::Any;

use crate::core::canvas::{Canvas, Part, PartState, Sign};
use crate::core::theme::ThemeRole;
use crate::core::{
    App, BarAsk, ContextMenu, Cx, Flags, Id, MenuItem, Styled, Ui, View, Widget, WidgetId,
};
use crate::render::text::ellipsized;
use crate::render::{TextStyle, width};
use crate::terminal::PointerShape;
use crate::terminal::{Key, KeyEvent, KeyKind, MouseEvent, MouseKind};
use crate::{Color, Point, Rect, Size};

type Items<A> = Box<dyn FnMut(&A) -> Vec<MenuItem<<A as App>::Msg>>>;

/// One menu of a [`MenuBar`]: its title and the rows it drops down.
pub struct Menu<A: App> {
    /// Change it with [`MenuBar::set_title`].
    pub title: String,
    /// Drawn as a tag in the accent colour: a switcher that says where the app is (a project,
    /// a workspace) as well as opening a menu.
    pub tag: bool,
    /// Alt and its first letter open it; off for a title that changes.
    pub letter: bool,
    /// Asked for the rows each time the menu opens.
    items: Items<A>,
}

impl<A: App> Menu<A> {
    pub fn new(
        title: impl Into<String>,
        items: impl FnMut(&A) -> Vec<MenuItem<A::Msg>> + 'static,
    ) -> Self {
        Self { title: title.into(), tag: false, letter: true, items: Box::new(items) }
    }
}

/// A button on a [`MenuBar`], drawn as its icon: back and forward beside the search box, or a
/// layout toggle at the right end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BarButton {
    pub icon: String,
    /// Drawn in place of [`BarButton::icon`], whatever that is, where the terminal can. The ones
    /// whose character has no other meaning, as `◧`, are found without it.
    pub sign: Option<Sign>,
    /// Shown instead while [`BarButton::on`] is `Some(false)`.
    pub icon_off: Option<String>,
    pub tooltip: Option<String>,
    /// Makes it a toggle, lit while on.
    pub on: Option<bool>,
    /// Greyed out and deaf to clicks while off.
    pub enabled: bool,
}

impl BarButton {
    pub fn new(icon: impl Into<String>) -> Self {
        Self {
            icon: icon.into(),
            sign: None,
            icon_off: None,
            tooltip: None,
            on: None,
            enabled: true,
        }
    }
}

/// What a bar says; what a menu row does goes straight to [`App::update`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarEvent {
    /// The search box was clicked.
    Search,
    /// A button of [`MenuBar::leading`] was clicked.
    Leading(usize),
    /// A button of [`MenuBar::trailing`] was clicked.
    Trailing(usize),
}

/// Columns a button takes: " ◧ ".
const BUTTON: i32 = 3;

/// Where the parts beside the menus go, in columns from the bar's left edge.
#[derive(Clone, Copy, Default)]
struct Places {
    leading: Option<i32>,
    trailing: Option<i32>,
    /// The search box: its column and width.
    search: Option<(i32, i32)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ButtonAt {
    Leading(usize),
    Trailing(usize),
}

/// A row of menu titles, each dropping a list. A click opens a menu; while one is open, moving
/// over another title, or Left and Right, switches to it. F10 opens the first menu and Alt
/// with a title's first letter that one ([`MenuBar::shortcuts`]). It can carry more, each
/// optional: a search box in the middle ([`MenuBar::search`]), buttons just before it
/// ([`MenuBar::leading`]) and at the right end ([`MenuBar::trailing`]). On a narrow bar the
/// box shrinks to its ⌕; the menus always stay.
pub struct MenuBar<A: App> {
    menus: Vec<Menu<A>>,
    open: Option<usize>,
    /// The open menu's title, by which it is followed when the menus are replaced.
    open_title: String,
    popup: Option<WidgetId>,
    by_hover: bool,
    hover: Option<usize>,
    hover_button: Option<ButtonAt>,
    hover_search: bool,
    /// The text of the search box; `None` for no box.
    pub search: Option<String>,
    /// Buttons just left of the search box, or after the menus with no box.
    pub leading: Vec<BarButton>,
    /// Buttons at the right end.
    pub trailing: Vec<BarButton>,
    /// Resting the pointer on a title opens its menu; one opened so closes again when the
    /// pointer leaves both the bar and the menu.
    pub open_on_hover: bool,
    /// F10 and Alt with a letter open menus from anywhere in the app. Read as the bar comes
    /// on screen.
    pub shortcuts: bool,
}

impl<A: App> MenuBar<A> {
    pub fn new(menus: impl IntoIterator<Item = Menu<A>>) -> Self {
        Self {
            menus: menus.into_iter().collect(),
            open: None,
            open_title: String::new(),
            popup: None,
            by_hover: false,
            hover: None,
            hover_button: None,
            hover_search: false,
            search: None,
            leading: Vec::new(),
            trailing: Vec::new(),
            open_on_hover: false,
            shortcuts: true,
        }
    }

    pub fn menus(&self) -> &[Menu<A>] {
        &self.menus
    }

    /// Replaces the menus: an open one stays open, following its title if its place moved,
    /// and one whose title is gone closes.
    pub fn set_menus(ui: &mut Ui<A>, bar: Id<Self>, menus: impl IntoIterator<Item = Menu<A>>) {
        let Some(widget) = ui.get_mut(bar) else { return };
        widget.menus = menus.into_iter().collect();
        if widget.open.is_none() {
            return;
        }
        match widget.menus.iter().position(|m| m.title == widget.open_title) {
            Some(found) => widget.open = Some(found),
            None => {
                widget.open = None;
                if let Some(popup) = widget.popup.take() {
                    ui.close(popup);
                }
            }
        }
    }

    pub fn set_title(&mut self, menu: usize, title: &str) {
        if let Some(m) = self.menus.get_mut(menu) {
            title.clone_into(&mut m.title);
            if self.open == Some(menu) {
                title.clone_into(&mut self.open_title);
            }
        }
    }

    /// The menu that is open.
    pub fn open_index(&self) -> Option<usize> {
        self.open
    }

    /// Opens a menu, closing the one that was open; `None` closes.
    pub fn open(ui: &mut Ui<A>, app: &mut A, bar: Id<Self>, menu: Option<usize>) {
        ui.ask(app, bar, &mut BarAsk::Open(menu));
    }

    /// The tooltip of the button under the pointer, for an app that shows it elsewhere.
    pub fn hovered_tooltip(&self) -> Option<&str> {
        self.hover_button.and_then(|at| self.button(at)?.tooltip.as_deref())
    }

    fn button(&self, at: ButtonAt) -> Option<&BarButton> {
        match at {
            ButtonAt::Leading(i) => self.leading.get(i),
            ButtonAt::Trailing(i) => self.trailing.get(i),
        }
    }

    fn title_width(menu: &Menu<A>) -> i32 {
        width::of_text(&menu.title).saturating_add(2)
    }

    /// The column of a title, or of the end of them all, from the bar's left edge.
    fn title_x(&self, index: usize) -> i32 {
        self.menus.iter().take(index).fold(1, |x: i32, m| {
            x.saturating_add(Self::title_width(m)).saturating_add(i32::from(m.tag))
        })
    }

    fn title_at(&self, x: i32) -> Option<usize> {
        let mut left = 1;
        for (i, m) in self.menus.iter().enumerate() {
            let w = Self::title_width(m);
            if x >= left && x < left.saturating_add(w) {
                return Some(i);
            }
            left = left.saturating_add(w).saturating_add(i32::from(m.tag));
        }
        None
    }

    fn places(&self, width: i32) -> Places {
        let leading = self.leading.len() as i32 * BUTTON;
        let trailing = self.trailing.len() as i32 * BUTTON;
        let left = self.title_x(self.menus.len()).saturating_add(1);
        let mut right = width - trailing;
        let mut places = Places::default();
        if !self.trailing.is_empty() && right >= left {
            places.trailing = Some(right);
        } else {
            right = width;
        }
        if self.search.is_some() {
            // centred on the whole bar, like a window title; moved right or narrowed to fit
            let room = right - 1 - left.saturating_add(leading + 1);
            let w = (width.saturating_mul(2) / 5).clamp(0, 52).min(room);
            // shrinks down to the ⌕ rather than vanishing
            if w >= 3 {
                let x = ((width - w) / 2).max(left + leading + 1).min(right - 1 - w);
                places.search = Some((x, w));
                if !self.leading.is_empty() {
                    places.leading = Some(x - 1 - leading);
                }
                return places;
            }
        }
        if !self.leading.is_empty() && left.saturating_add(leading) <= right {
            places.leading = Some(left);
        }
        places
    }

    fn button_at(&self, x: i32, places: Places) -> Option<ButtonAt> {
        let within = |from: Option<i32>, len: usize| {
            let from = from?;
            (x >= from && x < from + len as i32 * BUTTON).then(|| ((x - from) / BUTTON) as usize)
        };
        within(places.leading, self.leading.len())
            .map(ButtonAt::Leading)
            .or_else(|| within(places.trailing, self.trailing.len()).map(ButtonAt::Trailing))
    }

    fn show(&mut self, cx: &mut Cx<'_, A, BarEvent>, menu: Option<usize>) {
        if let Some(old) = self.popup.take() {
            cx.ui.close(old);
        }
        self.open = menu.filter(|&i| i < self.menus.len());
        self.by_hover = false;
        cx.ui.repaint();
        let Some(i) = self.open else { return };
        self.menus[i].title.clone_into(&mut self.open_title);
        let rect = cx.ui.rect();
        let at = Point::new(rect.x.saturating_add(self.title_x(i)), rect.y.saturating_add(1));
        let items = (self.menus[i].items)(cx.app);
        let popup = ContextMenu::new(items, at).of_bar(cx.ui.me());
        self.popup = Some(cx.ui.open(popup).into());
    }

    /// The pointer is at a column of the bar: a title there is lit, and picks the menu.
    fn move_to(&mut self, cx: &mut Cx<'_, A, BarEvent>, x: i32) {
        let title = self.title_at(x);
        if title != self.hover {
            self.hover = title;
            cx.ui.repaint();
        }
        let Some(i) = title else { return };
        if self.open.is_some_and(|open| open != i) {
            let by_hover = self.by_hover;
            self.show(cx, Some(i));
            self.by_hover = by_hover;
        } else if self.open_on_hover && self.open.is_none() {
            self.show(cx, Some(i));
            self.by_hover = true;
        }
    }

    fn shortcut(&mut self, cx: &mut Cx<'_, A, BarEvent>, key: &KeyEvent) -> bool {
        let me = cx.ui.me();
        if !self.shortcuts
            || key.kind == KeyKind::Release
            || self.menus.is_empty()
            || !cx.ui.enabled(me)
        {
            return false;
        }
        if key.key == Key::F10 {
            let menu = if self.open.is_some() { None } else { Some(0) };
            self.show(cx, menu);
            return true;
        }
        if key.key != Key::Char || !key.alt || key.ctrl {
            return false;
        }
        let letter = |c: char| c.to_lowercase().next();
        let found = self.menus.iter().position(|m| {
            m.letter && m.title.chars().next().is_some_and(|c| letter(c) == letter(key.ch))
        });
        if let Some(i) = found {
            self.show(cx, Some(i));
        }
        found.is_some()
    }

    /// A shade of the bar towards the text, so hover and the search box show on surfaces left
    /// to the terminal; without colours to mix, the fallback's.
    fn shade(canvas: &Canvas<'_>, bar: Color, t: f32, fallback: ThemeRole) -> Color {
        let text = canvas.color(ThemeRole::Text);
        if bar.is_rgb() && text.is_rgb() {
            return bar.mix(text, t);
        }
        let other = canvas.color(fallback);
        if !other.is_default() && other != bar { other } else { bar }
    }

    fn paint_buttons(
        &self,
        canvas: &mut Canvas<'_>,
        buttons: &[BarButton],
        mut x: i32,
        hot: Option<usize>,
        (bar, hover): (Color, Color),
    ) {
        let (dim, text, title, accent) = {
            let theme = canvas.theme();
            (theme.dim, theme.text, theme.title, theme.accent)
        };
        let disabled = if dim.is_rgb() && bar.is_rgb() { bar.mix(dim, 0.55) } else { dim };
        for (i, button) in buttons.iter().enumerate() {
            let hot = button.enabled && hot == Some(i);
            let bg = if hot { hover } else { bar };
            let fg = match button.on {
                _ if !button.enabled => disabled,
                None if hot => title,
                None => text,
                Some(true) => accent,
                Some(false) if hot => text,
                Some(false) => dim,
            };
            let (icon, sign) = match (&button.icon_off, button.on) {
                (Some(off), Some(false)) => (off, None),
                _ => (&button.icon, button.sign),
            };
            let sign = sign.or_else(|| Sign::of(icon));
            let at = Rect::new(x, 0, BUTTON, 1);
            let state = PartState { hover: hot, disabled: !button.enabled, ..PartState::default() };
            canvas.part(Part::Button { ground: bg, main: false }, at, state);
            if let Some(sign) = sign {
                let part = Part::Mark { sign, ink: fg, ground: bg };
                canvas.part(part, at, state);
            }
            canvas.fill_rect(at, bg);
            // written from the second cell, however wide it is, and drawn in the middle
            let spare = (BUTTON - width::of_text(icon)).max(0);
            let drawn = sign.is_some_and(|sign| canvas.draws(sign));
            let by = if drawn { 0.0 } else { spare as f32 / 2.0 - 1.0 };
            canvas.text_by((x + 1, by), 0, icon, TextStyle { fg, bg, bold: false });
            x += BUTTON;
        }
    }
}

impl<A: App> Styled for MenuBar<A> {}

impl<A: App> Widget<A> for MenuBar<A> {
    type Event = BarEvent;

    fn flags(&self) -> Flags {
        Flags { clickable: true, as_painted: true, ..Flags::default() }
    }

    fn measure(&mut self, _cx: &View<'_, A>, room: Size) -> Size {
        let w = self.menus.iter().fold(1, |w: i32, m| w.saturating_add(Self::title_width(m)));
        Size::new(w.min(room.w), 1)
    }

    fn mounted(&mut self, cx: &mut Cx<'_, A, BarEvent>) {
        if self.shortcuts {
            let me = cx.ui.me();
            cx.ui.preview_keys(me);
        }
    }

    fn resized(&mut self, cx: &mut Cx<'_, A, BarEvent>, from: Rect, to: Rect) {
        let by = Point::new(to.x.saturating_sub(from.x), to.y.saturating_sub(from.y));
        let Some(popup) = self.popup.filter(|_| by != Point::new(0, 0)) else { return };
        if let Some(menu) = cx.ui.get_mut(popup.cast::<ContextMenu<A>>()) {
            menu.move_by(by);
        }
    }

    fn detached(&mut self, _cx: &mut Cx<'_, A, BarEvent>) {
        // what it opened goes with it
        self.popup = None;
        self.open = None;
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let (bar, accent, title_fg, text, dim) = {
            let theme = canvas.theme();
            (theme.get(ThemeRole::Bar), theme.accent, theme.title, theme.text, theme.dim)
        };
        // an overlay that comes or goes takes the hover without a word
        if !cx.hovered() {
            (self.hover, self.hover_button, self.hover_search) = (None, None, false);
        }
        let width = cx.rect().w;
        let hover = Self::shade(canvas, bar, 0.12, ThemeRole::PanelBg);
        canvas.part(Part::Bar(bar), canvas.bounds(), PartState::default());
        canvas.fill_rect(Rect::new(0, 0, width, cx.rect().h), bar);
        for (i, menu) in self.menus.iter().enumerate() {
            let (open, hot) = (self.open == Some(i), self.hover == Some(i));
            let ink = canvas.ink_on(accent);
            let (fg, bg) = if menu.tag {
                // the accent always, in full while hovered or open
                let plain = !open && !hot && accent.is_rgb() && bar.is_rgb();
                (ink, if plain { bar.mix(accent, 0.75) } else { accent })
            } else if open {
                (ink, accent)
            } else if hot {
                (title_fg, hover)
            } else {
                (text, bar)
            };
            let look = TextStyle { fg, bg, bold: open || menu.tag };
            let x = self.title_x(i);
            let state = PartState { current: open || menu.tag, hover: hot, ..PartState::default() };
            canvas.part(Part::Segment(bg), Rect::new(x, 0, Self::title_width(menu), 1), state);
            canvas.text(x, 0, " ", look);
            canvas.text(x.saturating_add(1), 0, &menu.title, look);
            canvas.text(x.saturating_add(Self::title_width(menu) - 1), 0, " ", look);
        }
        let places = self.places(width);
        if let Some(x) = places.leading {
            let hot = match self.hover_button {
                Some(ButtonAt::Leading(i)) => Some(i),
                _ => None,
            };
            self.paint_buttons(canvas, &self.leading, x, hot, (bar, hover));
        }
        if let Some(x) = places.trailing {
            let hot = match self.hover_button {
                Some(ButtonAt::Trailing(i)) => Some(i),
                _ => None,
            };
            self.paint_buttons(canvas, &self.trailing, x, hot, (bar, hover));
        }
        let (Some((x, w)), Some(label)) = (places.search, &self.search) else { return };
        let bg = if self.hover_search {
            Self::shade(canvas, bar, 0.16, ThemeRole::PanelBg)
        } else {
            Self::shade(canvas, bar, 0.07, ThemeRole::Field)
        };
        let state = PartState { hover: self.hover_search, ..PartState::default() };
        canvas.part(Part::Search(bg), Rect::new(x, 0, w, 1), state);
        canvas.fill_rect(Rect::new(x, 0, w, 1), bg);
        let glass = |canvas: &mut Canvas<'_>, x, columns, ink| {
            let part = Part::Mark { sign: Sign::Search, ink, ground: bg };
            canvas.part(part, Rect::new(x, 0, columns, 1), PartState::default());
        };
        let look = |fg| TextStyle { fg, bg, bold: false };
        if w < 10 {
            // too narrow for words: just the finder's icon
            let fg = if self.hover_search { title_fg } else { dim };
            glass(canvas, x, w, fg);
            canvas.text(x + (w - 1) / 2, 0, "⌕", look(fg));
            return;
        }
        // " ⌕ " before the label, a space after
        let (head, tail) = ellipsized(label, w - 4);
        let spare = w - width::of_text(head) - width::of_text(tail) - 2;
        let at = x + spare / 2;
        // all of it half a column on is the very middle
        let odd = spare % 2 != 0 && canvas.places_texts();
        glass(canvas, at, 1 + i32::from(odd), dim);
        canvas.text(at, 0, "⌕ ", look(dim));
        let fg = if self.hover_search { title_fg } else { text };
        let by = if odd { 0.5 } else { 0.0 };
        let written = canvas.text_by((at + 2, by), 0, head, look(fg));
        canvas.text_by((at + 2 + written, by), 0, tail, look(fg));
    }

    fn pointer_shape(&self, cx: &View<'_, A>, at: Point) -> Option<PointerShape> {
        let rect = cx.rect();
        let x = at.x.saturating_sub(rect.x);
        let places = self.places(rect.w);
        let on_button = self.button_at(x, places).and_then(|b| self.button(b));
        let pressable = self.title_at(x).is_some()
            || on_button.is_some_and(|b| b.enabled)
            || places.search.is_some_and(|(from, w)| x >= from && x < from + w);
        pressable.then_some(PointerShape::Hand)
    }

    fn mouse(&mut self, cx: &mut Cx<'_, A, BarEvent>, event: &MouseEvent) -> bool {
        if event.kind != MouseKind::Motion {
            return false;
        }
        let rect = cx.ui.rect();
        let x = event.x.saturating_sub(rect.x);
        let places = self.places(rect.w);
        let button = self.button_at(x, places);
        let search = places.search.is_some_and(|(at, w)| x >= at && x < at + w);
        if button != self.hover_button || search != self.hover_search {
            self.hover_button = button;
            self.hover_search = search;
            cx.ui.repaint();
        }
        self.move_to(cx, x);
        false
    }

    fn pointer_left(&mut self, cx: &mut Cx<'_, A, BarEvent>, _to: WidgetId) {
        self.hover = None;
        self.hover_button = None;
        self.hover_search = false;
        cx.ui.repaint();
    }

    fn click(&mut self, cx: &mut Cx<'_, A, BarEvent>, at: Point) {
        if let Some(i) = self.title_at(at.x) {
            // a menu the pointer opened is not shut by the click that meant to open it
            if self.open == Some(i) && self.by_hover {
                self.by_hover = false;
                return;
            }
            let menu = if self.open == Some(i) { None } else { Some(i) };
            self.show(cx, menu);
            return;
        }
        if self.open.is_some() {
            self.show(cx, None);
        }
        let places = self.places(cx.ui.rect().w);
        if let Some(button) = self.button_at(at.x, places) {
            if self.button(button).is_some_and(|b| b.enabled) {
                cx.ui.emit(match button {
                    ButtonAt::Leading(i) => BarEvent::Leading(i),
                    ButtonAt::Trailing(i) => BarEvent::Trailing(i),
                });
            }
            cx.ui.repaint();
        } else if places.search.is_some_and(|(x, w)| at.x >= x && at.x < x + w) {
            cx.ui.emit(BarEvent::Search);
        }
    }

    // each button is a thing of its own, so its tooltip shows over it
    fn hover_item(&self, cx: &View<'_, A>, x: i32, _y: i32) -> Option<u64> {
        let rect = cx.rect();
        let button = self.button_at(x.saturating_sub(rect.x), self.places(rect.w))?;
        Some(match button {
            ButtonAt::Leading(i) => i as u64,
            ButtonAt::Trailing(i) => (self.leading.len() + i) as u64,
        })
    }

    fn tooltip(&self, _cx: &View<'_, A>, item: u64) -> Option<String> {
        let item = item as usize;
        let button = self
            .leading
            .get(item)
            .or_else(|| self.trailing.get(item.checked_sub(self.leading.len())?))?;
        button.tooltip.clone()
    }

    fn child(&mut self, cx: &mut Cx<'_, A, BarEvent>, from: WidgetId, event: &dyn Any) -> bool {
        if self.popup == Some(from) {
            self.popup = None;
            self.open = None;
            cx.ui.repaint();
        }
        // that a menu went is for the bar alone
        event.is::<()>()
    }

    fn asked(&mut self, cx: &mut Cx<'_, A, BarEvent>, question: &mut dyn Any) -> bool {
        let Some(ask) = question.downcast_mut::<BarAsk>() else { return false };
        match ask {
            BarAsk::Open(menu) => {
                self.show(cx, *menu);
                true
            }
            BarAsk::Sideways(step) => {
                let (Some(open), len @ 1..) = (self.open, self.menus.len()) else { return false };
                let next = (open as i64 + i64::from(*step)).rem_euclid(len as i64);
                self.show(cx, Some(next as usize));
                true
            }
            BarAsk::Away { at, close } => {
                let rect = cx.ui.rect();
                if !self.open_on_hover {
                    return true;
                }
                if rect.contains(at.x, at.y) {
                    self.move_to(cx, at.x - rect.x);
                } else {
                    *close = self.by_hover;
                }
                true
            }
            BarAsk::OnTitle(at) => {
                let rect = cx.ui.rect();
                self.by_hover
                    && rect.contains(at.x, at.y)
                    && self.title_at(at.x - rect.x) == self.open
            }
            BarAsk::Key(key) => self.shortcut(cx, key),
        }
    }
}

#[cfg(test)]
mod tests;
