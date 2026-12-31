//! A widget's own surface, in its own coordinates.

use crate::core::pictures::{Brush, PictureId};
use crate::core::theme::{self, RowColors, Theme, ThemeRole};
use crate::render::chars::one_line;
use crate::render::drawing::{
    BRAILLE_ROW, Camera, Drawings, Marks, Points, Units, area, draw_braille,
};
use crate::render::frame::{self, BoxStyle};
use crate::render::free_text::{self, Anchor, FreeText, FreeTexts};
use crate::render::key_hints::{self, HintColors, KeyHintStyle};
use crate::render::{
    Cell, CellBuffer, Kind, Masked, Seen, Shape, Style, TextStyle, text, width, wrap,
};
use crate::{Color, Rect, Size};

pub(crate) mod guess;
mod icons;
mod painters;
pub(crate) mod parts;
pub use parts::{Part, PartState, Sign};

/// The column of a box in which a title begins where it is drawn at its place: over the text in
/// the box, a column from its edge.
pub(crate) const TITLE: i32 = 2;

/// (0, 0) is the widget's top left cell wherever it stands on screen, and nothing drawn here
/// lands outside the widget. The cell buffer's own clip applies too.
pub struct Canvas<'a> {
    buf: &'a mut CellBuffer,
    rect: Rect,
    clip: Rect,
    theme: &'a Theme,
    /// Where [`Canvas::scrolls`] leaves what it is told; `None` where nobody asks.
    said: Option<&'a mut Vec<Said>>,
    /// `None` where there are no pictures.
    brush: Option<Brush<'a>>,
    /// Where the widget's shapes go; `None` where there are none.
    shapes: Option<Laying<'a>>,
    /// In an overlay, whose ground a field has to stand out from.
    pub(crate) overlaid: bool,
    /// What a cell of the default ground looks like here; the default: nobody has said.
    pub(super) looks: Color,
    /// A drawing was asked for, sharp or not.
    pub(super) drew: bool,
}

impl<'a> Canvas<'a> {
    /// `rect` is the widget's place in the buffer and `clip` what of it shows, less when a
    /// parent cuts it off. Text keeps to `clip`; the rest is held by the buffer's own clip,
    /// which whoever paints a widget sets to the same.
    pub fn new(buf: &'a mut CellBuffer, rect: Rect, clip: Rect, theme: &'a Theme) -> Self {
        let looks = Color::DEFAULT;
        let (said, brush, shapes, overlaid) = (None, None, None, false);
        Self { buf, rect, clip, theme, said, brush, shapes, overlaid, looks, drew: false }
    }

    pub(super) fn with_scrolls(mut self, said: &'a mut Vec<Said>) -> Self {
        self.said = Some(said);
        self
    }

    /// The canvas of a terminal that draws shapes: they go to `list`. `before` are those of the
    /// last paint, when the cells still hold what was painted then.
    pub(super) fn with_shapes(
        mut self,
        list: &'a mut Vec<Shape>,
        before: Option<&'a [Shape]>,
        under: Under,
        sharp: Option<Sharp<'a>>,
    ) -> Self {
        self.shapes = Some(Laying { list, before, under, sharp, texts: None });
        self
    }

    /// The canvas of a terminal that draws free texts too, which are kept in `texts`.
    pub(super) fn with_texts(mut self, texts: &'a mut FreeTexts) -> Self {
        if let Some(laying) = &mut self.shapes {
            laying.texts = Some(texts);
        }
        self
    }

    /// Whether shapes are drawn: where they are not, [`Canvas::shape`] does nothing.
    pub fn has_shapes(&self) -> bool {
        self.shapes.is_some()
    }

    /// The ink of text on a solid `fill`: near black, but white on a fill too dark for that.
    pub fn ink_on(&self, fill: Color) -> Color {
        ink_on(fill, self.has_shapes())
    }

    /// A quiet `ink` as text on a pop-up can have it. Where shapes are drawn that is raised off
    /// the page, in a dark theme towards its faint colour: what stands out less there than on
    /// the ground the cells have takes the dim one.
    pub fn raised_ink(&self, ink: Color) -> Color {
        let theme = self.theme;
        let Some(Laying { under, .. }) = &self.shapes else { return ink };
        let Some((own, shown)) = parts::popup_ground(theme, under.terminal) else { return ink };
        let apart = |ground: Color| (ground.to_rgb().luma() - ink.to_rgb().luma()).abs();
        if !ink.is_default() && apart(shown) < apart(own) { theme.dim } else { ink }
    }

    /// [`Theme::row_colors`], but where shapes are drawn the current row of every list looks
    /// the same: [`Part::Row`] tints and marks it, whatever the theme fills it with in cells.
    pub fn row_colors(&self, current: bool, idle: Color) -> RowColors {
        let (theme, shaped) = (self.theme, self.has_shapes());
        match current && shaped {
            true => RowColors { fg: theme.accent, bg: theme.panel_bg, bar: true },
            false => theme.row_colors(current, idle),
        }
    }

    /// The colour of a button's label: in the text look `usual`, which goes with the ground the
    /// widget paints, and in the graphical one what goes with the button drawn there.
    pub fn button_ink(&self, main: bool, usual: Color) -> Color {
        match () {
            () if !self.has_shapes() => usual,
            () if main => self.ink_on(self.theme.accent),
            () => self.theme.title,
        }
    }

    /// Lays a shape under the widget's cells, its area in the widget's cells. To be called
    /// before those cells are painted: what lies behind them is read now.
    pub fn shape(&mut self, shape: Shape) {
        // a ground with a colour leaves nothing of what is behind it open
        let whole =
            shape.kind == Kind::Ground && !shape.fill.is_default() && shape.fill_alpha == 255;
        // nor does a mask lie on anything, or a picture over the cells
        let alone = whole || matches!(shape.kind, Kind::Mask | Kind::Over | Kind::Among);
        let at = if alone { self.placed(shape.area) } else { self.lay_under(shape.area) };
        if let Some(at) = at {
            let mask = Masked { cells: self.on_screen(shape.mask.cells), ..shape.mask };
            self.push_shape(Shape { area: at, mask, ..shape }, self.visible());
        }
    }

    /// Draws `part` of the graphical look at `area`, in the widget's cells: where there is no
    /// such look, nothing. As [`Canvas::shape`], to be called before the cells are painted.
    pub fn part(&mut self, part: Part, area: Rect, state: PartState) {
        let under = self.shapes.as_ref().map_or_else(Under::default, |laying| laying.under);
        if matches!(part, Part::Mark { sign, .. } if !sign.is_drawn(under.masks)) {
            return;
        }
        // what lies on the widget's own paint names its ground, and a piece lies on its track:
        // the cells there are of the paint before
        let on = part.lies_on();
        let own = on.is_some() || matches!(part, Part::Segment(_) | Part::Column { .. });
        let placed = if own { self.placed(area) } else { self.lay_under(area) };
        let Some(at) = placed else { return };
        let visible = self.visible();
        let theme = self.theme;
        // it keeps the ground it is on, which the widget may only be about to paint
        if let Some(on) = on {
            self.lay_own(on, at.intersect(visible));
        }
        let row = under.row_of(self.said.as_deref().map_or(&[], Vec::as_slice), at);
        parts::lay(part, (at, row), state, theme, under, |mut shape| {
            if shape.kind == Kind::Mask && matches!(part, Part::Mark { .. }) {
                shape = icons::named(shape, at);
            }
            // for the cells as they will be, so that what is laid next knows it
            if shape.stands == Some(Color::DEFAULT) && !under.theme.is_default() {
                shape.stands = Some(under.theme);
            }
            self.push_shape(shape, visible);
        });
    }

    /// Whether `sign` is drawn here, so that the character it is named for isn't.
    pub(crate) fn draws(&self, sign: Sign) -> bool {
        self.shapes.as_ref().is_some_and(|laying| sign.is_drawn(laying.under.masks))
    }

    /// Whether every [`Sign`] is drawn here, also those that elsewhere are left to their
    /// character.
    pub(crate) fn has_icons(&self) -> bool {
        let masks = self.shapes.as_ref().and_then(|laying| laying.under.masks);
        masks.is_some_and(icons::fit)
    }

    /// How large a cell is in the units of a drawing. It may differ from one paint to another,
    /// as the terminal and its font do.
    pub fn units(&self) -> Units {
        let sharp = self.shapes.as_ref().and_then(|laying| laying.sharp.as_ref());
        Units { row: sharp.map_or(BRAILLE_ROW, |sharp| sharp.row) }
    }

    /// Draws `marks`, which lie at `points`, as `camera` sees them from `area`: at the screen's
    /// pixels where the terminal can, else in dots of braille. It comes over what the cells of
    /// `area` hold: to be painted before are the `ground` it is on, and after it the text over
    /// it, through which it shows where that has the same ground. Both lists may be used by
    /// another drawing too, and one that did not change costs nothing. A screen shows
    /// [`MOST_DRAWINGS`](crate::render::drawing::MOST_DRAWINGS) of them.
    pub fn drawing(
        &mut self,
        area: Rect,
        (points, marks): (&Points, &Marks),
        camera: Camera,
        ground: Color,
    ) {
        let visible = self.visible();
        let at = self.on_screen(area);
        // where the dots are all there is, this also says that the widget is no control
        self.lay_own(ground, at.intersect(visible));
        self.drew = true;
        // one the terminal has no room for, beside those before it, is made of dots like
        // where it draws none
        let fits = |laying: &Laying<'_>| {
            laying.sharp.as_ref().is_some_and(|sharp| {
                let lists = [points.version(), marks.version()];
                let more = Some((lists, [points.len(), marks.len()]));
                let laid = sharp.earlier.iter().chain(&*laying.list);
                sharp.room == usize::MAX
                    || area::needed_with(laid, sharp.drawings, more) <= sharp.room
            })
        };
        let Some(Laying { list, under, sharp: Some(sharp), .. }) =
            self.shapes.as_mut().filter(|laying| fits(laying))
        else {
            let ground = if ground.is_default() { self.looks } else { ground };
            draw_braille(self.buf, at, visible, (points, marks), camera, ground);
            return;
        };
        let stands = if ground.is_default() { under.theme } else { ground };
        let shape = Shape {
            kind: Kind::Drawing,
            area: at,
            seen: Seen::by(camera, sharp.row),
            fill_alpha: 0,
            stands: Some(stands),
            ..Shape::default()
        };
        if let Some(shape) = shape.clipped(visible) {
            list.push(Shape { lists: sharp.drawings.keep(points, marks), ..shape });
        }
    }

    /// The `ground` that the widget's own cells have at `area` of the screen, under what is laid
    /// there next; where a shape stands for it, it is there already.
    fn lay_own(&mut self, ground: Color, area: Rect) {
        let Some(Laying { list, under, .. }) = &mut self.shapes else { return };
        let ground = if ground.is_default() { under.theme } else { ground };
        if !ground.is_default()
            && ground != under.popup
            && !(ground == under.theme && bare(list, area.x, area.y))
            && !list
                .iter()
                .any(|s| s.area.contains(area.x, area.y) && s.stands == Some(ground) && s.covers())
        {
            list.push(Shape { kind: Kind::Ground, area, fill: ground, ..Shape::default() });
        }
    }

    /// Takes the box just laid up to the top of its cells.
    fn open_at_top(&mut self) {
        if let Some(Laying { list, .. }) = &mut self.shapes
            && let Some(card) = list.iter_mut().rfind(|shape| shape.kind == Kind::Box)
        {
            card.inset[1] = 0;
        }
    }

    /// The part of the screen the widget may write.
    fn visible(&self) -> Rect {
        let own = Rect::new(self.rect.x, self.rect.y, self.rect.w, self.rect.h);
        let screen = Rect::new(0, 0, self.buf.width(), self.buf.height());
        own.intersect(self.clip).intersect(screen)
    }

    /// Before a shape is laid at `area`: the grounds it will lie on. Answers as
    /// [`Canvas::placed`].
    fn lay_under(&mut self, area: Rect) -> Option<Rect> {
        let at = self.placed(area)?;
        let under = at.intersect(self.visible());
        let Laying { list, before, under: grounds, .. } = self.shapes.as_mut()?;
        lay_grounds(self.buf, list, *before, 0, under, *grounds);
        Some(at)
    }

    /// `area` on the screen, where shapes are drawn and some of it shows.
    fn placed(&self, area: Rect) -> Option<Rect> {
        let at = self.on_screen(area);
        let shows = self.shapes.is_some() && !at.intersect(self.visible()).is_empty();
        shows.then_some(at)
    }

    fn on_screen(&self, area: Rect) -> Rect {
        Rect::new(self.screen_x(area.x), self.screen_y(area.y), area.w, area.h)
    }

    fn push_shape(&mut self, shape: Shape, visible: Rect) {
        if let Some(Laying { list, .. }) = &mut self.shapes {
            list.extend(shape.clipped(visible));
        }
    }

    pub(super) fn with_pictures(mut self, brush: Option<Brush<'a>>) -> Self {
        self.brush = brush;
        self
    }

    /// This canvas with text and pictures also kept inside `area`: a widget's inside, when it
    /// has a margin.
    pub fn clipped(&mut self, area: Rect) -> Canvas<'_> {
        let at = self.on_screen(area);
        let clip = self.clip.intersect(at);
        let (buf, said) = (&mut *self.buf, self.said.as_deref_mut());
        let brush = self.brush.as_mut().map(Brush::again);
        let shapes = self.shapes.as_mut().map(Laying::again);
        let Self { rect, theme, overlaid, looks, .. } = *self;
        let drew = self.drew;
        Canvas { buf, rect, clip, theme, said, brush, shapes, overlaid, looks, drew }
    }

    /// Says that `area` shows rows of something longer, of which row `offset` is the first one
    /// there. To be said at every paint, whether they moved or not: where the terminal can, they
    /// then glide to their new place, and any other shows the same rows at once. In the area is
    /// only what scrolls, so a header that stays, a frame or a scrollbar lies outside. To be
    /// called before the rows are painted: a switch or a tab in them is known again by its row.
    /// A widget with several such areas names them in the same order each time.
    pub fn scrolls(&mut self, area: Rect, offset: i32) {
        let visible = self.visible();
        let area = self.on_screen(area);
        if let Some(said) = &mut self.said {
            said.push(Said { area, visible, offset });
        }
    }

    pub fn width(&self) -> i32 {
        self.rect.w
    }

    pub fn height(&self) -> i32 {
        self.rect.h
    }

    /// The whole widget, as this canvas counts: at (0, 0).
    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.rect.w, self.rect.h)
    }

    pub fn size(&self) -> Size {
        Size::new(self.rect.w, self.rect.h)
    }

    pub fn theme(&self) -> &'a Theme {
        self.theme
    }

    pub fn color(&self, role: ThemeRole) -> Color {
        match role {
            ThemeRole::Field if self.overlaid => self.theme.overlay_field(),
            _ => self.theme.get(role),
        }
    }

    /// Blanks the whole widget on `bg`; what most painting starts with.
    pub fn fill(&mut self, bg: Color) {
        self.fill_rect(self.bounds(), bg);
    }

    /// Blanks a part of the widget.
    pub fn fill_rect(&mut self, area: Rect, bg: Color) {
        let (x0, y0) = (area.x.max(0), area.y.max(0));
        let x1 = self.rect.w.min(area.x.saturating_add(area.w));
        let y1 = self.rect.h.min(area.y.saturating_add(area.h));
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let at = Rect::new(self.screen_x(x0), self.screen_y(y0), x1 - x0, y1 - y0);
        self.buf.fill_rect(at, Cell::new(' ', Color::DEFAULT, bg));
    }

    /// Paints the picture `id` over `area`, squeezed or stretched to it, and of that only what
    /// lies in `clip`. What it lets through is `bg`, and so is all of it until the terminal has
    /// it.
    pub fn picture(&mut self, area: Rect, id: PictureId, clip: Rect, bg: Color) {
        let clip = clip.intersect(self.bounds());
        let at = |r: Rect| Rect::new(self.screen_x(r.x), self.screen_y(r.y), r.w, r.h);
        let (area, clip) = (at(area), at(clip).intersect(self.clip));
        match &mut self.brush {
            Some(brush) => {
                brush.pictures.paint(self.buf, area, id.0, clip, bg);
                brush.painted.push(id.0);
            }
            None => self.buf.fill_rect(area.intersect(clip), Cell::new(' ', Color::DEFAULT, bg)),
        }
    }

    /// Writes one line from (x, y), cut at the widget's edge. Answers the columns it took.
    pub fn text(&mut self, x: i32, y: i32, line: &str, style: TextStyle) -> i32 {
        if y < 0 || y >= self.rect.h {
            return 0;
        }
        let (x, y) = (self.screen_x(x), self.screen_y(y));
        self.buf.write_text_clipped(self.clip, x, y, line, style)
    }

    /// Writes one line whose `anchor` is at (x, y), in cells but as fine as wanted; y is its
    /// upper edge. The terminal draws it there where it can. The cells nearest to it have it in
    /// any case, written as [`Canvas::text`] does, and are what is copied, searched and pointed
    /// at. It comes after the ground it lies on and what it covers: with something painted over
    /// it, or on a ground that is not `style`'s, it is read in its cells alone. Answers those
    /// cells, also the ones outside the widget.
    pub fn free_text(
        &mut self,
        [x, y]: [f32; 2],
        line: &str,
        style: TextStyle,
        anchor: Anchor,
    ) -> Rect {
        if !(x.is_finite() && y.is_finite()) {
            return Rect::default();
        }
        // far enough out for any screen, and near enough to count on with
        let [x, y] = [x, y].map(|at| at.clamp(-1e6, 1e6));
        let columns = width::of_text(line);
        let left = anchor.begin(x, columns);
        let nearest = |at: f32| (at + 0.5).floor() as i32;
        let cells = Rect::new(nearest(left), nearest(y), columns, 1);
        self.text(cells.x, cells.y, line, style);
        let [first, top] = [left, y].map(|at| at.floor() as i32);
        let [last, end] = [left + columns as f32, y + 1.0].map(|at| at.ceil() as i32);
        self.lay_text(
            line,
            style,
            Shape {
                kind: Kind::Text,
                area: self.on_screen(Rect::new(first, top, last - first, end - top)),
                seen: Seen { x: x - first as f32, y: y - top as f32, zoom: 0.0 },
                text: FreeText { anchor, cells: self.on_screen(cells), ..FreeText::default() },
                ..Shape::default()
            },
        );
        cells
    }

    /// [`Canvas::text`], drawn `by` columns to the right of its cells where the terminal draws
    /// free texts: for one that begins or has its middle where no cell does.
    pub(crate) fn text_by(
        &mut self,
        (x, by): (i32, f32),
        y: i32,
        line: &str,
        style: TextStyle,
    ) -> i32 {
        let columns = self.text(x, y, line, style);
        self.move_text((x, by), y, line, style);
        columns
    }

    /// Draws the line that is written from (x, y) `by` columns to the right of there.
    fn move_text(&mut self, (x, by): (i32, f32), y: i32, line: &str, style: TextStyle) {
        if by != 0.0 && self.places_texts() {
            let cells = self.on_screen(Rect::new(x, y, width::of_text(line), 1));
            self.lay_text(line, style, free_text::moved(cells, by));
        }
    }

    /// Whether free texts are drawn at their places, for what goes along with one.
    pub(crate) fn places_texts(&self) -> bool {
        self.shapes.as_ref().is_some_and(|laying| laying.texts.is_some())
    }

    /// The shape of the free text just written, and the ground it lies on where it reaches
    /// beyond its cells.
    fn lay_text(&mut self, line: &str, style: TextStyle, shape: Shape) {
        let visible = self.visible();
        let Some(Laying { list, under, texts: Some(texts), .. }) = &mut self.shapes else { return };
        if !free_text::is_drawable(line) {
            return;
        }
        let Some(mut shape) = shape.clipped(visible) else { return };
        shape.fill = style.fg;
        shape.stands = Some(if style.bg.is_default() { under.theme } else { style.bg });
        lay_behind(self.buf, list, &shape, *under);
        (shape.text.id, shape.text.bold) = (texts.keep(line), style.bold);
        list.push(shape);
    }

    /// [`Canvas::text`] in at most `columns`: longer text ends in "…".
    pub fn text_fit(&mut self, x: i32, y: i32, columns: i32, line: &str, style: TextStyle) -> i32 {
        let line = text::ellipsize(line, columns.min(self.rect.w.saturating_sub(x)));
        self.text(x, y, &line, style)
    }

    /// Writes a line ending `margin` columns before the widget's right edge.
    pub fn text_right(&mut self, y: i32, line: &str, style: TextStyle, margin: i32) -> i32 {
        let x = self.rect.w.saturating_sub(margin).saturating_sub(width::of_text(line));
        self.text(x, y, line, style)
    }

    /// Writes a line in the middle of its row, as [`Canvas::text_within`].
    pub fn text_centered(&mut self, y: i32, line: &str, style: TextStyle) -> i32 {
        self.text_within(0, y, self.rect.w, line, style)
    }

    /// Writes a line in the middle of `columns` from (x, y). With an odd number of them left
    /// over its cells are half a column too far left; on a [`Part`] laid before, a button's, a
    /// terminal that draws free texts has it in the very middle.
    pub fn text_within(
        &mut self,
        x: i32,
        y: i32,
        columns: i32,
        line: &str,
        style: TextStyle,
    ) -> i32 {
        let spare = columns.saturating_sub(width::of_text(line)).max(0);
        let at = x.saturating_add(spare / 2);
        // elsewhere it may be the label of a button the widget only paints, whose box is laid
        // once all of it is there
        let odd = spare % 2 != 0 && self.is_on_part(Rect::new(x, y, columns, 1), style.bg);
        self.text_by((at, if odd { 0.5 } else { 0.0 }), y, line, style)
    }

    /// Whether what is painted at `area` next, on `ground`, lies on a box of the widget's own,
    /// with no sign drawn in it that takes the place of its characters.
    fn is_on_part(&self, area: Rect, ground: Color) -> bool {
        let Some(Laying { list, under, .. }) = &self.shapes else { return false };
        let ground = if ground.is_default() { under.theme } else { ground };
        let at = self.on_screen(area).intersect(self.visible());
        let mut over = list.iter().rev().filter(|s| match s.kind {
            Kind::Mask => !s.mask.cells.intersect(at).is_empty(),
            _ => s.covers() && !s.area.intersect(at).is_empty(),
        });
        over.next().is_some_and(|s| {
            s.kind == Kind::Box && s.stands == Some(ground) && s.area.intersect(at) == at
        })
    }

    /// Writes `body` wrapped at words into `columns` from (x, y) down, at most `max_lines`
    /// lines. Answers the lines written.
    pub fn wrapped(
        &mut self,
        x: i32,
        y: i32,
        columns: i32,
        body: &str,
        style: TextStyle,
        max_lines: i32,
    ) -> i32 {
        let columns = columns.min(self.rect.w.saturating_sub(x));
        let mut written = 0;
        for line in wrap::wrap(body, columns) {
            if written >= max_lines || y.saturating_add(written) >= self.rect.h {
                break;
            }
            self.text(x, y.saturating_add(written), line, style);
            written += 1;
        }
        written
    }

    /// A box around `area`, which must lie inside the widget, with an optional title in its top
    /// edge. Colours left out are the theme's border and title.
    pub fn frame(
        &mut self,
        area: Rect,
        style: &BoxStyle,
        border: Option<Color>,
        title: Option<&str>,
        title_fg: Option<Color>,
    ) {
        self.frame_from(area, style, border, title.map(|title| (title, TITLE)), title_fg);
    }

    /// [`Canvas::frame`] whose title is drawn from a column of `area`, where the terminal draws
    /// free texts.
    pub(crate) fn frame_from(
        &mut self,
        area: Rect,
        style: &BoxStyle,
        border: Option<Color>,
        title: Option<(&str, i32)>,
        title_fg: Option<Color>,
    ) {
        let Rect { x, y, w, h } = area;
        let inside = x >= 0
            && y >= 0
            && x.saturating_add(w) <= self.rect.w
            && y.saturating_add(h) <= self.rect.h;
        if inside {
            if self.shapes.is_some() {
                let line = border.unwrap_or(self.theme.border);
                let focus = line == self.theme.accent;
                let state = PartState { focus, ..PartState::default() };
                self.part(Part::Surface(line), area, state);
                if title.is_some() && area.h > 2 {
                    // the band takes the whole first row, and the card starts with it
                    self.open_at_top();
                    self.part(Part::TitleBar(Color::DEFAULT), area, state);
                }
            }
            self.frame_clipped(area, style, border, title, title_fg);
        }
    }

    /// [`Canvas::frame_from`] for a popup's box, which a small screen may cut: what shows is
    /// drawn.
    pub(crate) fn frame_clipped(
        &mut self,
        area: Rect,
        style: &BoxStyle,
        border: Option<Color>,
        title: Option<(&str, i32)>,
        title_fg: Option<Color>,
    ) {
        let border = border.unwrap_or(self.theme.border);
        let fg = title_fg.unwrap_or(self.theme.title);
        // one without a colour has the edge's
        let fg = if fg.is_default() { border } else { fg };
        let look = TextStyle { fg, bg: Color::DEFAULT, bold: true };
        let at = self.on_screen(area);
        let written = frame::draw(self.buf, at, style, border, title.map(|(t, _)| (t, look)));
        if let Some((title, column)) = title.filter(|_| written) {
            let x = area.x.saturating_add(frame::TITLE);
            let by = (column - frame::TITLE) as f32;
            self.move_text((x, by), area.y, &one_line(title), look);
        }
    }

    /// A shortcut, as written or as key caps (see [`Theme::key_hints`]); answers its width.
    pub fn key_hint(&mut self, x: i32, y: i32, hint: &str, colors: HintColors) -> i32 {
        if y < 0 || y >= self.rect.h {
            return 0;
        }
        if self.shapes.is_some() && self.theme.key_hints == KeyHintStyle::Caps {
            let part = Part::Cap { ground: colors.cap_bg, on: colors.bg };
            key_hints::places(hint, |at, cap| {
                let at = x.saturating_add(at);
                let area = Rect::new(at, y, width::of_text(cap), 1);
                self.part(part, area, PartState::default());
                self.key_signs(at, y, cap, colors.fg, colors.cap_bg);
            });
        }
        let (x, y) = (self.screen_x(x), self.screen_y(y));
        key_hints::draw(self.buf, self.clip, x, y, hint, self.theme.key_hints, colors)
    }

    /// Draws the arrows and the return sign among the `keys` a cap has from (x, y), each in its
    /// own cell: fonts have them at heights of their own.
    pub(crate) fn key_signs(&mut self, x: i32, y: i32, keys: &str, ink: Color, ground: Color) {
        let mut at = x;
        for key in keys.chars() {
            let sign = Sign::of(key.encode_utf8(&mut [0; 4]));
            if let Some(sign) = sign.filter(|sign| sign.is_key()) {
                let part = Part::Mark { sign, ink, ground };
                self.part(part, Rect::new(at, y, 1, 1), PartState::default());
            }
            at = at.saturating_add(width::of(key));
        }
    }

    /// A horizontal rule of `glyph`.
    pub fn hline(&mut self, x: i32, y: i32, columns: i32, fg: Color, glyph: char) {
        let mut utf8 = [0; 4];
        let glyph = glyph.encode_utf8(&mut utf8);
        let style = TextStyle { fg, ..TextStyle::default() };
        // past the right edge nothing is written, however long the rule; one write there still
        // marks the row, as text there does
        for i in 0..columns.min(self.rect.w.saturating_sub(x).max(1)) {
            self.text(x.saturating_add(i), y, glyph, style);
        }
    }

    /// A vertical rule of `glyph`.
    pub fn vline(&mut self, x: i32, y: i32, rows: i32, fg: Color, glyph: char) {
        let mut utf8 = [0; 4];
        let glyph = glyph.encode_utf8(&mut utf8);
        let style = TextStyle { fg, ..TextStyle::default() };
        for i in 0..rows.min(self.rect.h.saturating_sub(y)) {
            self.text(x, y.saturating_add(i), glyph, style);
        }
    }

    /// One cell to read or change; `None` outside the widget or where nothing may be written.
    pub fn cell(&mut self, x: i32, y: i32) -> Option<&mut Cell> {
        if x < 0 || y < 0 || x >= self.rect.w || y >= self.rect.h {
            return None;
        }
        let (x, y) = (self.screen_x(x), self.screen_y(y));
        self.buf.get_mut(x, y)
    }

    /// Softly lights the cells of `area`: a backdrop on the plain ones, and those with a colour
    /// of their own a step toward the text's, so that the colour shows through.
    pub fn hover_band(&mut self, area: Rect) {
        for y in area.y.max(0)..area.bottom().min(self.rect.h) {
            for x in area.x.max(0)..area.right().min(self.rect.w) {
                let theme = self.theme;
                if let Some(cell) = self.cell(x, y) {
                    cell.bg = lit(theme, cell.bg);
                }
            }
        }
    }

    /// Adds `style` to a run of cells already written.
    pub fn style(&mut self, x: i32, y: i32, columns: i32, style: Style) {
        for i in x.max(0)..self.rect.w.min(x.saturating_add(columns)) {
            if let Some(cell) = self.cell(i, y) {
                cell.set_style(cell.style() | style);
            }
        }
    }

    /// Gives the underlines of a run of cells already written a colour of their own; with
    /// [`Color::DEFAULT`] they have the text's again.
    pub fn underline(&mut self, x: i32, y: i32, columns: i32, color: Color) {
        let (x0, x1) = (x.max(0), self.rect.w.min(x.saturating_add(columns)));
        if y >= 0 && y < self.rect.h && x0 < x1 {
            let run = Rect::new(self.screen_x(x0), self.screen_y(y), x1 - x0, 1);
            self.buf.set_underline(run, color);
        }
    }

    /// Makes the `columns` cells from (x, y) on link to `address`, as
    /// [`CellBuffer::set_link`] does.
    pub fn link(&mut self, x: i32, y: i32, columns: i32, address: &str) {
        let (x0, x1) = (x.max(0), self.rect.w.min(x.saturating_add(columns)));
        if y >= 0 && y < self.rect.h && x0 < x1 {
            let run = Rect::new(self.screen_x(x0), self.screen_y(y), x1 - x0, 1);
            self.buf.set_link(run, address);
        }
    }

    fn screen_x(&self, x: i32) -> i32 {
        self.rect.x.saturating_add(x)
    }

    fn screen_y(&self, y: i32) -> i32 {
        self.rect.y.saturating_add(y)
    }
}

/// [`Canvas::ink_on`], for what is painted without a canvas.
pub(crate) fn ink_on(fill: Color, shaped: bool) -> Color {
    if !shaped {
        return theme::ink_on(fill);
    }
    let pale = !fill.is_default() && fill.to_rgb().luma() < 128;
    Color::palette(if pale { 231 } else { 232 })
}

/// What [`Canvas::hover_band`] makes of a cell's ground.
pub(crate) fn lit(theme: &Theme, ground: Color) -> Color {
    const LIFT: f32 = 0.1;
    let text = theme.get(ThemeRole::Text);
    let toward = if text.is_rgb() { text } else { Color::rgb(255, 255, 255) };
    if ground.is_default() {
        theme.get(ThemeRole::Faint)
    } else if ground.is_rgb() {
        ground.mix(toward, LIFT)
    } else {
        ground
    }
}

/// What one [`Canvas::scrolls`] said: the area on the screen, and what may be written there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Said {
    pub area: Rect,
    pub visible: Rect,
    pub offset: i32,
}

struct Laying<'a> {
    list: &'a mut Vec<Shape>,
    before: Option<&'a [Shape]>,
    under: Under,
    /// `None` where drawings are made of braille.
    sharp: Option<Sharp<'a>>,
    /// `None` where free texts stay in their cells.
    texts: Option<&'a mut FreeTexts>,
}

/// What a canvas needs where the terminal draws drawings itself.
pub(super) struct Sharp<'a> {
    pub drawings: &'a mut Drawings,
    /// Units a cell is high.
    pub row: f32,
    /// Bytes the lists of all drawings together may have to be drawn sharp.
    pub room: usize,
    /// The drawings of the widgets painted before this one.
    pub earlier: &'a [Shape],
}

/// What the shapes being laid come onto: what the default ground of a cell stands for there,
/// and how the terminal shows them.
#[derive(Clone, Copy, Default)]
pub(super) struct Under {
    /// What the terminal's own ground looks like, where it has said.
    pub terminal: Color,
    /// The ground the theme gives cells that have none, which lies under all shapes;
    /// [`Color::DEFAULT`]: it gives none.
    pub theme: Color,
    /// The ground of the pop-up the widget is in, which has a box of its own under all of them;
    /// [`Color::DEFAULT`]: it is in none.
    pub popup: Color,
    /// What changes its place glides there.
    pub glides: bool,
    /// The width and height of a cell in pixels, where the terminal paints masks.
    pub masks: Option<(u16, u16)>,
}

impl Under {
    /// The number by which the row of a part at `area` is known from paint to paint: in rows
    /// that scroll the one it has among them, as another part may come to where it was.
    pub fn row_of(&self, said: &[Said], area: Rect) -> i32 {
        if !self.glides {
            return area.y;
        }
        let holds = |said: &Said| !said.area.intersect(area).is_empty();
        said.iter().rposition(holds).map_or(area.y, |at| {
            let row = area.y.wrapping_sub(said[at].area.y).wrapping_add(said[at].offset);
            // apart from the same row of another area, and of the screen
            row.wrapping_add((at as i32 + 1).wrapping_mul(331))
        })
    }

    /// The colour a cell of the default ground has on the screen, as far as it is known.
    pub fn looks(&self) -> Color {
        let known = [self.popup, self.theme, self.terminal];
        known.into_iter().find(|ground| !ground.is_default()).unwrap_or(Color::DEFAULT)
    }
}

impl Laying<'_> {
    fn again(&mut self) -> Laying<'_> {
        let sharp = self.sharp.as_mut();
        let sharp = sharp.map(|sharp| {
            let Sharp { ref mut drawings, row, room, earlier } = *sharp;
            Sharp { drawings, row, room, earlier }
        });
        let texts = self.texts.as_deref_mut();
        Laying { list: self.list, before: self.before, under: self.under, sharp, texts }
    }
}

/// Whether no shape of `list` lies at (x, y) between the cells and what is under all of them.
pub(super) fn bare(list: &[Shape], x: i32, y: i32) -> bool {
    !list.iter().any(|s| s.area.contains(x, y) && s.covers())
}

/// Adds the grounds under a free text whose cells are written. There may be many of those, and
/// mostly all of one lies on the same: [`lay_grounds`] looks at the list for each cell.
fn lay_behind(buf: &CellBuffer, list: &mut Vec<Shape>, text: &Shape, under: Under) {
    let (area, Some(ground)) = (text.area, text.stands) else { return };
    let meets = |s: &&Shape| s.covers() && !s.area.intersect(area).is_empty();
    if let Some(shape) = list.iter().rev().find(meets) {
        let on = if shape.kind == Kind::Ground { Some(shape.fill) } else { shape.stands };
        if on != text.stands || shape.area.intersect(area) != area {
            lay_grounds(buf, list, None, 0, area, under);
        }
    } else if ground != under.theme && ground != under.popup {
        let mut cells =
            (area.y..area.bottom()).flat_map(|y| (area.x..area.right()).map(move |x| (x, y)));
        if cells.all(|(x, y)| buf.get(x, y).is_some_and(|cell| cell.bg == ground)) {
            list.push(Shape { kind: Kind::Ground, area, fill: ground, ..Shape::default() });
        } else {
            lay_grounds(buf, list, None, 0, area, under);
        }
    }
}

/// Adds the grounds under `area` as shapes of their own, for a shape that is to lie there: what
/// it leaves open, round a corner, then shows what was there. A cell that a shape of the list
/// stands for needs none; those before `merge_from` are not grown by what is added.
pub(super) fn lay_grounds(
    buf: &CellBuffer,
    list: &mut Vec<Shape>,
    before: Option<&[Shape]>,
    merge_from: usize,
    area: Rect,
    grounds: Under,
) {
    // a line or a mark on a shape stands for no cells, those are still the shape's
    let stands = |s: &Shape| s.kind != Kind::Ground && s.covers();
    let stood = |list: &[Shape], x: i32, y: i32, ground: Color| {
        let above = list[merge_from..].iter().rev();
        let under = above.chain(list[..merge_from].iter().rev());
        // a stroke for no ground, as a grip's, says nothing of what it was drawn on
        let says = |s: &&Shape| match s.kind {
            Kind::Stroke => s.stands.is_some(),
            // these have the ground of what is under them
            Kind::Shadow => s.stands.is_some(),
            kind => !matches!(kind, Kind::Text | Kind::Mask | Kind::Over | Kind::Among),
        };
        let mut here = under.filter(|s| s.area.contains(x, y)).filter(says).peekable();
        // this very ground may be the last thing laid there
        here.peek().is_some_and(|s| s.kind == Kind::Ground && s.fill == ground)
            || here.find(|s| stands(s)).is_some_and(|s| s.stands == Some(ground))
    };
    let behind = |list: &[Shape], x: i32, y: i32| {
        // where the widget's own shape lay, the cells hold what it painted there itself: what
        // is behind once this paint has a shape there too, and not before that
        let holds = |s: &&Shape| s.area.contains(x, y);
        let again = || list.iter().filter(holds).any(stands);
        match before {
            Some(before)
                if !again()
                    && (before.iter().filter(holds)).any(|s| {
                        !matches!(
                            s.kind,
                            Kind::Ground | Kind::Text | Kind::Mask | Kind::Over | Kind::Among
                        )
                    }) =>
            {
                // only what lies under them all was behind: a ground higher up is on a shape.
                // A sign on the theme's ground has none laid under it
                let lowest = before.iter().find(holds).filter(|s| s.kind == Kind::Ground);
                lowest.map_or(grounds.theme, |s| s.fill)
            }
            _ => match buf.get(x, y) {
                // the theme's ground goes onto the cells once the widget has painted
                Some(cell) if cell.bg.is_default() => grounds.theme,
                cell => cell.map_or(Color::DEFAULT, |cell| cell.bg),
            },
        }
    };
    let first = list.len();
    let behind = |list: &[Shape], x: i32, y: i32| {
        let ground = behind(list, x, y);
        let there = ground == grounds.popup
            || ground == grounds.theme && bare(list, x, y)
            || stood(list, x, y, ground);
        if there { Color::DEFAULT } else { ground }
    };
    for y in area.y..area.bottom() {
        let mut x = area.x;
        while x < area.right() {
            let (start, fill) = (x, behind(list, x, y));
            x += 1;
            while x < area.right() && behind(list, x, y) == fill {
                x += 1;
            }
            if !fill.is_default() {
                add_ground(list, first, Rect::new(start, y, x - start, 1), fill);
            }
        }
    }
}

/// A run of one ground, joined to one of those from `first` on that it goes on downwards.
fn add_ground(list: &mut Vec<Shape>, first: usize, run: Rect, fill: Color) {
    let above = list[first..].iter_mut().find(|s| {
        s.fill == fill && s.area.x == run.x && s.area.w == run.w && s.area.bottom() == run.y
    });
    match above {
        Some(above) => above.area.h += 1,
        None => list.push(Shape {
            kind: Kind::Ground,
            area: run,
            fill,
            fill_alpha: 255,
            ..Shape::default()
        }),
    }
}

#[cfg(test)]
mod tests;
