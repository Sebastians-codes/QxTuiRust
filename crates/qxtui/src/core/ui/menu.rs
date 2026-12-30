//! The context menu: a floating list, with submenus, that takes every key while open.

use super::*;
use crate::core::canvas::{Canvas, Part, PartState, Sign, TITLE};
use crate::core::widget::{Cx, View, Widget};
use crate::render::frame::BoxStyle;
use crate::render::key_hints::{self, HintColors};
use crate::render::text::ellipsize;
use crate::render::{TextStyle, width};
use crate::terminal::{Key, KeyEvent, MouseEvent, MouseKind};
use crate::{Color, Point};

/// One row of a [`ContextMenu`].
#[derive(Debug)]
pub struct MenuItem<M> {
    pub label: String,
    /// Given to [`App::update`] when the row is picked, once the menu is gone.
    pub msg: Option<M>,
    /// Asked of the widget whose right click opened the menu, as [`MenuPicked`], once the
    /// menu is gone: for a row that acts inside that widget. A menu opened otherwise has no
    /// such widget, and the row only closes it.
    pub pick: Option<u32>,
    /// A disabled row is never highlighted or picked.
    pub enabled: bool,
    /// The shortcut shown at the right; [`MenuItem::key`] when there is none.
    pub hint: Option<String>,
    /// Typing it while the menu is open picks the row.
    pub key: Option<char>,
    /// Rows of a menu that opens beside this one, marked "›": on hover, a click, Enter or →.
    pub submenu: Option<Vec<MenuItem<M>>>,
    /// A rule between groups of rows.
    pub separator: bool,
}

impl<M> MenuItem<M> {
    pub fn new(label: impl Into<String>, msg: M) -> Self {
        Self { msg: Some(msg), ..Self::plain(label.into()) }
    }

    /// A row for the widget the menu is of: it hears `number` through [`Widget::asked`].
    pub fn own(label: impl Into<String>, number: u32) -> Self {
        Self { pick: Some(number), ..Self::plain(label.into()) }
    }

    pub fn separator() -> Self {
        Self { enabled: false, separator: true, ..Self::plain(String::new()) }
    }

    pub fn sub(label: impl Into<String>, items: Vec<MenuItem<M>>) -> Self {
        Self { submenu: Some(items), ..Self::plain(label.into()) }
    }

    fn plain(label: String) -> Self {
        Self {
            label,
            msg: None,
            pick: None,
            enabled: true,
            hint: None,
            key: None,
            submenu: None,
            separator: false,
        }
    }
}

/// What a widget is asked when a [`MenuItem::own`] row of its right-click menu is picked.
pub struct MenuPicked(pub u32);

/// What a menu asks of one it opened from as it goes, giving its rows back.
struct SubmenuClosed<M> {
    /// The row of each menu on the way down from the one asked.
    path: Vec<usize>,
    items: Vec<MenuItem<M>>,
}

/// What a submenu shown again asks of the one it opened from, to have its rows again.
struct SubmenuShown<M> {
    menu: WidgetId,
    row: usize,
    items: Vec<MenuItem<M>>,
}

/// What a menu a menu bar dropped asks of the bar.
pub(crate) enum BarAsk {
    /// The app opens a menu of the bar, or closes the open one.
    Open(Option<usize>),
    /// Left (-1) or Right (1): the menu beside this one.
    Sideways(i32),
    /// The pointer moved outside the menu; `close` comes back.
    Away { at: Point, close: bool },
    /// Whether a press there is the menu's own too: on the title it dropped from. Answered
    /// for yes.
    OnTitle(Point),
    /// A key, before anything else hears it. Answered when the bar used it.
    Key(KeyEvent),
}

/// What the [`Ui`] asks of an open menu about a pointer it may not have inside its box.
pub(super) enum MenuAsk {
    /// The pointer moved to a cell outside its box.
    Elsewhere(Point),
    /// Whether a press there is its own too, for all that it is outside the box. Answered for
    /// yes.
    Owns(Point),
    /// Whether it or a submenu of it has the cell. Answered for yes.
    Covers(Point),
}

/// Where a submenu came from.
struct Parent {
    /// The menus it opened from and the row in each, the first one first.
    chain: Vec<(WidgetId, usize)>,
    /// Without room on the right it opens left of this column.
    flip_to: i32,
}

type OtherKeys<A> = Box<dyn FnMut(&mut A, &mut Ui<A>, &KeyEvent)>;

/// A floating menu at a point, opened by a right click ([`Ui::set_menu`], [`Widget::menu`]) or
/// with [`Ui::open`]. It says `()` when it goes, whatever closed it.
pub struct ContextMenu<A: App> {
    items: Vec<MenuItem<A::Msg>>,
    at: Point,
    /// Shown in the top border.
    pub title: String,
    /// In the middle of the screen instead of at its point.
    pub centered: bool,
    /// Off: a list to read and click, with no highlighted row.
    pub selectable: bool,
    /// The most rows shown at once; `None`: as many as the screen holds. The rest scroll.
    pub max_rows: Option<usize>,
    /// Keys it has no use for itself (all but the arrows, Enter and Esc; with `selectable`
    /// off all but Esc) close it and go here.
    pub other_keys: Option<OtherKeys<A>>,
    cursor: usize,
    scroll: usize,
    parent: Option<Parent>,
    /// The submenu open beside it, and its row.
    child: Option<(WidgetId, usize)>,
    /// The menu bar it dropped from.
    bar: Option<WidgetId>,
    /// The widget whose right click opened it.
    of: Option<WidgetId>,
}

impl<A: App> ContextMenu<A> {
    pub fn new(items: Vec<MenuItem<A::Msg>>, at: Point) -> Self {
        let cursor = items.iter().position(|item| item.enabled).unwrap_or(0);
        Self {
            items,
            at,
            title: String::new(),
            centered: false,
            selectable: true,
            max_rows: None,
            other_keys: None,
            cursor,
            scroll: 0,
            parent: None,
            child: None,
            bar: None,
            of: None,
        }
    }

    /// For a right click's menu: `of` hears which of its own rows was picked.
    pub(super) fn of_widget(mut self, of: WidgetId) -> Self {
        self.of = Some(of);
        self
    }

    /// Whether it opened where the pointer was, which names no place on a screen of another
    /// size.
    pub(super) fn at_pointer(&self) -> bool {
        self.of.is_some()
    }

    /// For the menu a bar drops: Left and Right walk the bar, and `bar` hears of the pointer
    /// leaving.
    pub(crate) fn of_bar(mut self, bar: WidgetId) -> Self {
        self.bar = Some(bar);
        self
    }

    /// Takes the menu along as far as what it hangs from has moved.
    pub(crate) fn move_by(&mut self, by: Point) {
        self.at = Point::new(self.at.x.saturating_add(by.x), self.at.y.saturating_add(by.y));
    }

    pub fn items(&self) -> &[MenuItem<A::Msg>] {
        &self.items
    }

    /// The highlighted row, which Enter picks.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Highlights a row, or the next enabled one after it: to reopen a menu where the user
    /// was.
    pub fn set_cursor(&mut self, row: usize) {
        let row = row.min(self.items.len().saturating_sub(1));
        if let Some(row) = self.enabled_from(row) {
            self.cursor = row;
        }
    }

    pub fn submenu(&self) -> Option<WidgetId> {
        self.child.map(|(menu, _)| menu)
    }

    fn enabled_from(&self, from: usize) -> Option<usize> {
        (from..self.items.len()).find(|&i| self.items[i].enabled)
    }

    fn enabled_before(&self, before: usize) -> Option<usize> {
        (0..before.min(self.items.len())).rfind(|&i| self.items[i].enabled)
    }

    fn hint_of(item: &MenuItem<A::Msg>) -> Option<std::borrow::Cow<'_, str>> {
        match (&item.hint, item.key) {
            (Some(hint), _) => Some(hint.as_str().into()),
            (None, Some(key)) => Some(key.to_string().into()),
            (None, None) => None,
        }
    }

    fn menu_rect(&self, style: key_hints::KeyHintStyle, screen: Rect) -> Rect {
        let mut w = width::of_text(&self.title).saturating_add(6).max(8);
        for item in &self.items {
            let hint = Self::hint_of(item).map_or(0, |h| key_hints::columns(&h, style) + 3);
            let arrow = if item.submenu.is_some() { 3 } else { 0 };
            let row = width::of_text(&item.label).saturating_add(hint).saturating_add(arrow);
            w = w.max(row.saturating_add(4));
        }
        let w = w.min(screen.w.saturating_sub(2).max(1));
        let rows = self.items.len().min(self.max_rows.unwrap_or(usize::MAX));
        let h = (rows as i32).saturating_add(2).min(screen.h.max(1));
        let mut x = self.at.x;
        if let Some(parent) = &self.parent
            && x.saturating_add(w) > screen.w
            && parent.flip_to.saturating_sub(w) >= 0
        {
            x = parent.flip_to - w;
        }
        let (x, y) =
            if self.centered { ((screen.w - w) / 2, (screen.h - h) / 2) } else { (x, self.at.y) };
        Rect::new(x.clamp(0, (screen.w - w).max(0)), y.clamp(0, (screen.h - h).max(0)), w, h)
    }

    /// The rows in sight in a box of this height.
    fn rows(boxed: Rect) -> usize {
        (boxed.h - 2).max(1) as usize
    }

    fn keep_cursor_shown(&mut self, rows: usize) {
        if self.cursor < self.scroll {
            self.scroll = self.cursor;
        } else if self.cursor >= self.scroll + rows {
            self.scroll = self.cursor + 1 - rows;
        }
        self.scroll = self.scroll.min(self.items.len().saturating_sub(rows));
    }

    fn boxed(&self, cx: &Cx<'_, A, ()>) -> Rect {
        let size = cx.ui.size();
        self.menu_rect(cx.ui.theme().key_hints, Rect::new(0, 0, size.w, size.h))
    }

    fn open_child(&mut self, cx: &mut Cx<'_, A, ()>, row: usize) {
        if !self.items[row].enabled || self.child.is_some_and(|(_, open)| open == row) {
            return;
        }
        if self.items[row].submenu.as_ref().is_none_or(Vec::is_empty) {
            return;
        }
        self.close_child(cx);
        let boxed = self.boxed(cx);
        // the rows go to the submenu while it is open; the emptied list still marks the row
        let items = std::mem::take(self.items[row].submenu.as_mut().expect("just seen"));
        // beside this one; the original look lays one border over the other
        let lap = i32::from(cx.ui.overlay_settings().original_look);
        let at = Point::new(boxed.right() - lap, boxed.y + (row as i32 - self.scroll as i32));
        let mut child = ContextMenu::new(items, at);
        let mut chain = self.parent.as_ref().map_or_else(Vec::new, |p| p.chain.clone());
        chain.push((cx.ui.me(), row));
        child.of = self.of;
        child.parent = Some(Parent { chain, flip_to: boxed.x + lap });
        let child = cx.ui.open(child);
        self.child = Some((child.into(), row));
        cx.ui.repaint();
    }

    fn close_child(&mut self, cx: &mut Cx<'_, A, ()>) {
        if let Some((child, _)) = self.child.take() {
            cx.ui.close(child);
            cx.ui.repaint();
        }
    }

    fn asked_about(&mut self, cx: &mut Cx<'_, A, ()>, ask: &MenuAsk) -> bool {
        match *ask {
            MenuAsk::Covers(at) => {
                self.boxed(cx).contains(at.x, at.y)
                    || self.child.is_some_and(|(child, _)| {
                        cx.ui.ask(cx.app, child, &mut MenuAsk::Covers(at))
                    })
            }
            MenuAsk::Owns(at) => {
                self.bar.is_some_and(|bar| cx.ui.ask(cx.app, bar, &mut BarAsk::OnTitle(at)))
            }
            MenuAsk::Elsewhere(at) => {
                // the first menu of a chain decides for all; over a submenu is not away
                let Some(bar) = self.bar else { return false };
                if let Some((child, _)) = self.child
                    && cx.ui.ask(cx.app, child, &mut MenuAsk::Covers(at))
                {
                    return false;
                }
                let mut away = BarAsk::Away { at, close: false };
                cx.ui.ask(cx.app, bar, &mut away);
                // the bar may have closed this menu already, for the next one
                if matches!(away, BarAsk::Away { close: true, .. }) {
                    let me = cx.ui.me();
                    cx.ui.close(me);
                }
                true
            }
        }
    }

    /// Closes this menu and those it opened from.
    fn close_chain(&self, cx: &mut Cx<'_, A, ()>) {
        // not by who owns it: a widget, even an overlay, may have opened the first menu
        let first = self.parent.as_ref().map(|p| p.chain[0].0);
        let top = first.unwrap_or_else(|| cx.ui.me());
        // the submenus belong to it, and go with it
        cx.ui.close(top);
    }

    fn pick(&mut self, cx: &mut Cx<'_, A, ()>, row: usize) {
        if !self.items.get(row).is_some_and(|item| item.enabled) {
            return;
        }
        if self.items[row].submenu.is_some() {
            return self.open_child(cx, row);
        }
        let msg = self.items[row].msg.take();
        let own = self.items[row].pick.zip(self.of);
        // gone before the app hears of it: what it does may open something
        self.close_chain(cx);
        // behind what closing it said
        if let Some(msg) = msg {
            cx.ui.hand_on(msg);
        }
        if let Some((number, of)) = own {
            cx.ui.ask(cx.app, of, &mut MenuPicked(number));
        }
    }
}

impl<A: App> Widget<A> for ContextMenu<A> {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { as_painted: true, ..Flags::default() }
    }

    fn overlay(&self) -> Overlay {
        Overlay { kind: OverlayKind::List, ..Overlay::default() }
    }

    fn overlay_box(&self, cx: &View<'_, A>, screen: Rect) -> Option<Rect> {
        Some(self.menu_rect(cx.theme().key_hints, screen))
    }

    fn hit_test(&self, cx: &View<'_, A>, x: i32, y: i32) -> bool {
        // its rect is the whole screen
        self.menu_rect(cx.theme().key_hints, cx.rect()).contains(x, y)
    }

    fn prepare(&mut self, cx: &mut Cx<'_, A, ()>) {
        if self.selectable {
            let rows = Self::rows(self.boxed(cx));
            self.keep_cursor_shown(rows);
        }
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let theme = canvas.theme();
        let (text, dim, border, panel) = (theme.text, theme.dim, theme.border, theme.panel_bg);
        let faint = if cx.original_look() { theme.faint } else { theme.faint_ink() };
        let faint = canvas.raised_ink(faint);
        let b = self.menu_rect(theme.key_hints, cx.rect());
        for y in b.y..b.bottom() {
            for x in b.x..b.right() {
                if let Some(cell) = canvas.cell(x, y) {
                    *cell = Cell::new(' ', text, panel);
                }
            }
        }
        let title = Some((self.title.as_str(), TITLE));
        canvas.frame_clipped(b, &BoxStyle::ROUNDED, None, title, None);
        let rows = (b.h - 2).max(0) as usize;
        let mark = TextStyle { fg: dim, bg: panel, bold: false };
        let more = |canvas: &mut Canvas<'_>, y, sign, glyph| {
            let part = Part::Mark { sign, ink: dim, ground: panel };
            canvas.part(part, Rect::new(b.right() - 3, y, 1, 1), PartState::default());
            canvas.text(b.right() - 3, y, glyph, mark);
        };
        if self.scroll > 0 {
            more(canvas, b.y, Sign::ChevronUp, "▴");
        }
        if self.scroll + rows < self.items.len() {
            more(canvas, b.bottom() - 1, Sign::ChevronDown, "▾");
        }
        canvas.scrolls(Rect::new(b.x + 1, b.y + 1, b.w - 2, rows as i32), self.scroll as i32);
        let shown = self.items.iter().enumerate().skip(self.scroll).take(rows);
        for (row, (i, item)) in shown.enumerate() {
            let y = b.y + 1 + row as i32;
            let across = Rect::new(b.x + 1, y, b.w - 2, 1);
            if item.separator {
                canvas.part(Part::Line(panel, Color::DEFAULT), across, PartState::default());
                let rule = TextStyle { fg: border, bg: panel, bold: false };
                canvas.text(b.x, y, "├", rule);
                for x in b.x + 1..b.right() - 1 {
                    canvas.text(x, y, "─", rule);
                }
                canvas.text((b.right() - 1).max(b.x + 1), y, "┤", rule);
                continue;
            }
            // the row a submenu opened from stays lit while the submenu is open
            let open = self.child.is_some_and(|(_, at)| at == i);
            let current = self.selectable && (i == self.cursor || open) && item.enabled;
            let mut colors = canvas.row_colors(current, if item.enabled { text } else { faint });
            // the whole row is the fill, not just its label and its hint
            let fill = current && !colors.bar;
            if fill {
                colors.fg = canvas.ink_on(colors.bg);
            }
            // all of them, so that the current one fades into the next
            let state = PartState { current, focus: true, ..PartState::default() };
            canvas.part(Part::Row(colors.bg), across, state);
            if fill {
                for x in b.x + 1..b.right() - 1 {
                    if let Some(cell) = canvas.cell(x, y) {
                        *cell = Cell::new(' ', colors.fg, colors.bg);
                    }
                }
            }
            let look = TextStyle { fg: colors.fg, bg: colors.bg, bold: current };
            let lead = if colors.bar { Theme::ROW_BAR_GLYPH } else { " " };
            let mut x = b.x + 1;
            x += canvas.text(x, y, lead, look);
            x += canvas.text(x, y, &ellipsize(&item.label, b.w - 3), look);
            canvas.text(x, y, " ", look);
            let quiet = if fill { colors.fg } else { dim };
            if item.submenu.is_some() {
                let arrow = TextStyle { fg: quiet, bg: colors.bg, bold: false };
                let sign = Sign::ChevronRight;
                let part = Part::Mark { sign, ink: quiet, ground: colors.bg };
                let at = Rect::new(b.right() - 3, y, 1, 1);
                canvas.part(part, at, PartState::default());
                canvas.text(b.right() - 3, y, "›", arrow);
                continue;
            }
            let Some(hint) = Self::hint_of(item) else { continue };
            let at = b.right() - 2 - key_hints::columns(&hint, cx.theme().key_hints);
            if at > b.x + 1 + width::of_text(&item.label) {
                let colors = HintColors {
                    fg: if fill { colors.fg } else { dim },
                    bg: colors.bg,
                    cap_bg: key_hints::cap_color(text, colors.bg, fill),
                };
                canvas.key_hint(at, y, &hint, colors);
            }
        }
    }

    fn key(&mut self, cx: &mut Cx<'_, A, ()>, key: &KeyEvent) -> bool {
        let walks = matches!(key.key, Key::Up | Key::Down | Key::Enter);
        if self.other_keys.is_some() && key.key != Key::Escape && !(self.selectable && walks) {
            let mut other = self.other_keys.take().expect("just seen");
            let me = cx.ui.me();
            cx.ui.close(me);
            other(cx.app, &mut cx.ui, key);
            self.other_keys = Some(other);
            return true;
        }
        match key.key {
            // back to the menu it opened from
            Key::Left if self.parent.is_some() => {
                let me = cx.ui.me();
                cx.ui.close(me);
            }
            Key::Right if self.items.get(self.cursor).is_some_and(|i| i.submenu.is_some()) => {
                self.open_child(cx, self.cursor);
            }
            Key::Left | Key::Right if self.bar.is_some() => {
                let bar = self.bar.expect("just seen");
                let mut ask = BarAsk::Sideways(if key.key == Key::Left { -1 } else { 1 });
                cx.ui.ask(cx.app, bar, &mut ask);
            }
            Key::Escape => {
                let me = cx.ui.me();
                cx.ui.close(me);
            }
            Key::Up | Key::Down => {
                let next = match key.key {
                    Key::Up => self.enabled_before(self.cursor),
                    _ => self.enabled_from(self.cursor + 1),
                };
                self.cursor = next.unwrap_or(self.cursor);
                let rows = Self::rows(self.boxed(cx));
                self.keep_cursor_shown(rows);
            }
            Key::Enter | Key::Space => self.pick(cx, self.cursor),
            Key::Char => {
                let row = self.items.iter().position(|i| i.enabled && i.key == Some(key.ch));
                if let Some(row) = row {
                    self.pick(cx, row);
                }
            }
            _ => {}
        }
        // nothing gets past an open menu
        true
    }

    fn mouse(&mut self, cx: &mut Cx<'_, A, ()>, event: &MouseEvent) -> bool {
        let b = self.boxed(cx);
        let rows = Self::rows(b);
        let inside = b.contains(event.x, event.y);
        if matches!(event.kind, MouseKind::WheelDown | MouseKind::WheelUp) && inside {
            let last = self.items.len().saturating_sub(rows);
            self.scroll = match event.kind {
                MouseKind::WheelDown => (self.scroll + 3).min(last),
                _ => self.scroll.saturating_sub(3).min(last),
            };
            // the highlight comes along, so it stays in sight
            let next = if self.cursor < self.scroll {
                self.enabled_from(self.scroll)
            } else if self.cursor >= self.scroll + rows {
                self.enabled_before(self.scroll + rows)
            } else {
                None
            };
            self.cursor = next.unwrap_or(self.cursor);
            return true;
        }
        let row = event.y.wrapping_sub(b.y).wrapping_sub(1);
        let row = (0..rows as i32).contains(&row).then(|| self.scroll + row as usize);
        let row = row.filter(|&i| i < self.items.len());
        match (event.kind, row) {
            (MouseKind::Motion, Some(i))
                if self.selectable && self.items[i].enabled && i != self.cursor =>
            {
                self.cursor = i;
                // resting on a row with a submenu opens it; on another row the open one goes
                if self.items[i].submenu.is_some() {
                    self.open_child(cx, i);
                } else {
                    self.close_child(cx);
                }
                true
            }
            (MouseKind::Release, Some(i)) => {
                self.pick(cx, i);
                true
            }
            (kind, _) => kind != MouseKind::Press || inside,
        }
    }

    fn asked(&mut self, cx: &mut Cx<'_, A, ()>, question: &mut dyn Any) -> bool {
        if let Some(ask) = question.downcast_ref::<MenuAsk>() {
            return self.asked_about(cx, ask);
        }
        if let Some(closed) = question.downcast_mut::<SubmenuClosed<A::Msg>>() {
            let Some((&last, above)) = closed.path.split_last() else { return false };
            let mut items = Some(&mut self.items);
            for &row in above {
                items = items.and_then(|i| i.get_mut(row)?.submenu.as_mut());
            }
            let Some(submenu) = items.and_then(|i| i.get_mut(last)?.submenu.as_mut()) else {
                return false;
            };
            *submenu = std::mem::take(&mut closed.items);
            if above.is_empty() && self.child.is_some_and(|(_, row)| row == last) {
                self.child = None;
            }
            cx.ui.repaint();
            return true;
        }
        if let Some(shown) = question.downcast_mut::<SubmenuShown<A::Msg>>() {
            self.close_child(cx);
            if let Some(submenu) = self.items.get_mut(shown.row).and_then(|i| i.submenu.as_mut()) {
                shown.items = std::mem::take(submenu);
                self.child = Some((shown.menu, shown.row));
                cx.ui.repaint();
            }
            return true;
        }
        false
    }

    fn mounted(&mut self, cx: &mut Cx<'_, A, ()>) {
        // shown again after `Ui::hide`: its rows are with the menu it opened from
        let from = self.parent.as_ref().and_then(|p| p.chain.last());
        if let Some(&(parent, row)) = from
            && self.items.is_empty()
        {
            let mut shown = SubmenuShown { menu: cx.ui.me(), row, items: Vec::new() };
            cx.ui.ask(cx.app, parent, &mut shown);
            self.items = shown.items;
        }
    }

    fn detached(&mut self, cx: &mut Cx<'_, A, ()>) {
        self.child = None;
        if let Some(parent) = &self.parent {
            let items = std::mem::take(&mut self.items);
            let mut closed = SubmenuClosed { path: Vec::new(), items };
            // the nearest that still has the row: one gone at the same stroke has handed its
            // own rows on already
            for &(menu, row) in parent.chain.iter().rev() {
                closed.path.insert(0, row);
                if cx.ui.ask(cx.app, menu, &mut closed) {
                    break;
                }
            }
        }
        cx.ui.emit(());
    }
}
