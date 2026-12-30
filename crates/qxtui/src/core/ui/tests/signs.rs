//! The library's signs where the terminal paints masks: which one, how large and where, and
//! that everything stays as it was where it doesn't.

use super::*;
use crate::core::canvas::{Part, PartState, Sign};
use crate::render::{Kind, Shape, TextStyle};
use crate::widgets::{
    BarButton, MenuBar, Modal, Setting, SettingsSection, SettingsView, Spinner, TabStrip, TreeItem,
    TreeView,
};

struct Quiet;

impl App for Quiet {
    type Msg = u32;

    fn update(&mut self, _ui: &mut Ui<Self>, _msg: u32) {}
}

struct Desk {
    ui: Ui<Quiet>,
    out: Vec<u8>,
}

impl Desk {
    fn new(cell: Option<(u16, u16)>) -> Self {
        let mut ui = Ui::new(60, 24);
        (ui.shapes.assumed, ui.shapes.assumed_masks) = (true, cell);
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        Self { ui, out: Vec::new() }
    }

    fn turn(&mut self) {
        self.out.clear();
        self.ui.frame(&mut Quiet, &mut self.out);
    }

    /// The masks that are sent: their first cell, columns, height in pixels and ink.
    fn masks(&self) -> Vec<(i32, i32, i32, u16, Color)> {
        let sent = self.ui.screen().shapes().iter().filter(|s| s.kind == Kind::Mask);
        let sent = sent.filter(|s| !s.mask.plain);
        sent.map(|s| {
            let height = s.mask.mask.unwrap().height;
            (s.area.x, s.area.y, s.area.w, height, s.fill)
        })
        .collect()
    }

    /// The records without those that say nothing and without their keys, and the marks of the
    /// cells.
    fn shown(&self) -> (Vec<[u32; 10]>, Vec<u8>) {
        let screen = self.ui.screen();
        let records = screen.shapes().iter().map(|shape| Shape { key: 0, ..*shape }.words());
        let records = records.filter(|words| words[2] != 0);
        let at = (0..screen.height()).flat_map(|y| (0..screen.width()).map(move |x| (x, y)));
        (records.collect(), at.map(|(x, y)| screen.mark(x, y)).collect())
    }
}

/// Signs beside a text of the test's choice.
struct Signs {
    ground: Color,
    signs: Vec<(Sign, Rect, &'static str)>,
}

impl Styled for Signs {}

const INK: Color = Color::rgb(200, 100, 50);

impl Widget<Quiet> for Signs {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Quiet>, canvas: &mut Canvas<'_>) {
        canvas.fill(self.ground);
        for &(sign, at, text) in &self.signs {
            let part = Part::Mark { sign, ink: INK, ground: self.ground };
            canvas.part(part, at, PartState::default());
            let style = TextStyle { fg: INK, bg: self.ground, bold: false };
            canvas.text(at.x, at.y, text, style);
        }
    }
}

fn signs(cell: Option<(u16, u16)>, signs: &[(Sign, Rect, &'static str)]) -> Desk {
    signs_on(Color::DEFAULT, cell, signs)
}

fn signs_on(ground: Color, cell: Option<(u16, u16)>, signs: &[(Sign, Rect, &'static str)]) -> Desk {
    let mut desk = Desk::new(cell);
    desk.ui.root(Signs { ground, signs: signs.to_vec() });
    desk.turn();
    desk
}

#[test]
fn a_sign_is_a_mask_where_one_fits_the_cell_and_strokes_where_none_does() {
    let at = Rect::new(4, 1, 1, 1);
    let plus = [(Sign::Plus, at, "+")];
    let today = signs(None, &plus).shown();
    assert!(!today.0.is_empty());
    // cells too small for any drawing
    assert_eq!(signs(Some((10, 22)), &plus).shown(), today);
    for (cell, height) in [((12, 24), 16), ((14, 28), 20), ((16, 32), 22), ((20, 40), 28)] {
        let desk = signs(Some(cell), &plus);
        let masks = desk.masks();
        assert_eq!((masks.len(), masks[0].3, masks[0].4), (1, height, INK), "{cell:?}");
        // and nothing else says anything: no stroke, no mark on a cell
        let (records, marks) = desk.shown();
        assert_eq!((records.len(), marks.iter().all(|mark| *mark == 0)), (1, true), "{cell:?}");
    }
}

#[test]
fn a_sign_without_the_room_it_needs_is_drawn_as_without_masks() {
    // the ring of the search sign needs room beside its cell, which a letter has here, or the
    // other half of a wide character
    let at = Rect::new(4, 1, 1, 1);
    for (text, masks) in [("⌕", 1), ("⌕ a", 1), ("⌕a", 0), ("x", 1), ("界", 0), ("", 0)] {
        let desk = signs(Some((14, 28)), &[(Sign::Search, at, text)]);
        assert_eq!(desk.masks().len(), masks, "{text}");
        if masks == 0 {
            let today = signs(None, &[(Sign::Search, at, text)]);
            assert_eq!(desk.shown(), today.shown(), "{text}");
        }
    }
}

#[test]
fn a_sign_that_is_a_mask_alone_lays_nothing_elsewhere() {
    let folder = (Sign::Folder, Rect::new(4, 1, 1, 1), "▤");
    // beside a sign that is drawn, on a colour which the cells of one get laid under them
    let (plus, ground) = ((Sign::Plus, Rect::new(4, 3, 1, 1), "+"), Color::rgb(30, 30, 60));
    let today = signs_on(ground, None, &[plus]).shown();
    for cell in [None, Some((11, 23))] {
        assert_eq!(signs_on(ground, cell, &[folder, plus]).shown(), today, "{cell:?}");
    }
    assert_eq!(signs(Some((12, 24)), &[folder]).masks(), [(3, 1, 3, 16, INK)]);
}

#[test]
fn chosen_boxes_take_the_accent_and_open_ones_their_ink() {
    let three = |y| Rect::new(2, y, 3, 1);
    let desk = signs(
        Some((12, 24)),
        &[
            (Sign::Check(false), three(0), "[ ]"),
            (Sign::Check(true), three(1), "[x]"),
            (Sign::Radio(false), three(2), "( )"),
            (Sign::Radio(true), three(3), "(•)"),
        ],
    );
    let accent = desk.ui.theme().accent;
    let wanted = [INK, accent, INK, accent].into_iter().zip(0..);
    let wanted: Vec<_> = wanted.map(|(ink, y)| (2, y, 3, 16, ink)).collect();
    assert_eq!(desk.masks(), wanted);
}

#[test]
fn another_size_of_cell_brings_other_masks_and_none_brings_the_strokes_back() {
    let at = Rect::new(4, 1, 1, 1);
    let plus = [(Sign::Plus, at, "+")];
    let mut desk = signs(Some((12, 24)), &plus);
    let small = desk.shown();
    for (cell, height) in [(Some((16, 36)), Some(24)), (Some((9, 18)), None), (None, None)] {
        desk.ui.shapes.assumed_masks = cell;
        desk.ui.invalidate_all();
        desk.turn();
        assert_eq!(desk.masks().first().map(|mask| mask.3), height, "{cell:?}");
        assert_eq!(desk.shown(), signs(cell, &plus).shown(), "{cell:?}");
    }
    desk.ui.shapes.assumed_masks = Some((12, 24));
    desk.ui.invalidate_all();
    desk.turn();
    assert_eq!(desk.shown(), small);
}

/// Every widget with a sign of its own.
fn widgets(cell: Option<(u16, u16)>) -> Desk {
    let mut desk = Desk::new(cell);
    let root = desk.ui.root(Container::column());
    let mut bar = MenuBar::new([]);
    let named = BarButton { sign: Some(Sign::File), ..BarButton::new("▯") };
    bar.trailing = vec![BarButton::new("⚙"), named, BarButton::new("▣")];
    desk.ui.add(root, bar);
    let mut tabs = TabStrip::new(["one", "two"]);
    (tabs.closable, tabs.addable) = (true, true);
    desk.ui.add(root, tabs);
    let tree =
        TreeItem::new(0, "root").child(TreeItem::new(1, "folder").child(TreeItem::new(2, "x")));
    desk.ui.add(root, TreeView::new(tree).height(3));
    let row = desk.ui.add(root, Container::row().height(1));
    desk.ui.add(row, Spinner::new(12));
    desk.ui.add(row, Label::new(" "));
    desk.ui.add(row, Spinner::new(12));
    let items = vec![
        Setting::toggle("On", |_: &Quiet| true, |_| 0),
        Setting::toggle("Off", |_: &Quiet| false, |_| 0),
        Setting::number("Many", 0..=9, |_: &Quiet| 4, |_| 0),
    ];
    let settings = SettingsView::new("Settings", vec![SettingsSection::new("All", items)]);
    desk.ui.add(root, settings.grow(1.0));
    desk.turn();
    desk
}

#[test]
fn the_widgets_signs_are_masks_and_their_cells_stay_as_they_were() {
    let desk = widgets(Some((12, 24)));
    let (today, small) = (widgets(None), widgets(Some((11, 23))));
    assert_eq!(small.shown(), today.shown());
    let said = |desk: &Desk| {
        let screen = desk.ui.screen();
        let row = |y| (0..screen.width()).filter_map(move |x| Some(screen.get(x, y)?.ch()));
        (0..screen.height()).map(|y| row(y).collect::<String>()).collect::<Vec<_>>()
    };
    assert_eq!(said(&desk), said(&today));
    let rows: Vec<_> = desk.masks().iter().map(|mask| mask.1).collect();
    let count = |y| rows.iter().filter(|row| **row == y).count();
    // the gear and the named one, but not `▣`, which says other things too
    assert_eq!(count(0), 2, "{:#?}", said(&desk));
    // two to close a tab, one to add one
    assert_eq!(count(1), 3);
    assert_eq!((count(2), count(3), count(4)), (1, 1, 0));
    // a ring is wider than its spinner, and at the screen's edge it would be cut
    let rings = desk.masks().into_iter().filter(|mask| mask.1 == 5);
    assert_eq!(rings.map(|mask| (mask.0, mask.2)).collect::<Vec<_>>(), [(3, 3)]);
    // the search field's and the stepper's two arrows, but no switch
    let settings = rows.iter().filter(|row| **row > 5).count();
    assert_eq!(settings, 3, "{:#?}\n{rows:?}", said(&desk));
    assert!(widgets(None).masks().is_empty());
}

#[test]
fn a_named_sign_stands_for_whatever_its_widget_wrote() {
    let three = |y| Rect::new(2, y, 3, 1);
    let named = [
        (Sign::Folder, three(0), " F "),
        (Sign::Folder, three(1), " 📁"),
        (Sign::Search, three(2), " \u{F002} "),
        (Sign::Radio(true), three(3), " ● "),
        (Sign::Folder, three(4), " 👩‍🚀"),
    ];
    let mut desk = signs(Some((12, 24)), &named);
    assert_eq!(desk.masks().iter().map(|mask| mask.1).collect::<Vec<_>>(), [0, 1, 2, 3, 4]);
    // what comes over it from elsewhere shows
    desk.ui.base.write_text(3, 0, "G", TextStyle::default());
    desk.ui.base.write_text(3, 1, "漢", TextStyle::default());
    desk.ui.shapes.changed = true;
    desk.turn();
    assert_eq!(desk.masks().iter().map(|mask| mask.1).collect::<Vec<_>>(), [2, 3, 4]);
}

fn bar(cell: Option<(u16, u16)>, button: BarButton) -> Desk {
    let mut desk = Desk::new(cell);
    desk.ui.shapes.assumed_texts = true;
    let root = desk.ui.root(Container::column());
    let mut bar = MenuBar::new([]);
    bar.trailing = vec![button];
    desk.ui.add(root, bar);
    desk.turn();
    desk
}

#[test]
fn a_bar_button_shows_its_sign_or_its_icon_and_never_both() {
    let texts = |desk: &Desk| {
        let list = desk.ui.screen().shapes().iter();
        list.filter(|s| s.kind == Kind::Text && s.words()[2] != 0).count()
    };
    let button = |sign, icon: &str| BarButton { sign, ..BarButton::new(icon) };
    for (sign, icon) in [(Sign::Folder, "F"), (Sign::Folder, "📁"), (Sign::Search, "🔎")] {
        let desk = bar(Some((12, 24)), button(Some(sign), icon));
        assert_eq!((desk.masks().len(), texts(&desk)), (1, 0), "{icon}");
    }
    // strokes take the place of an icon too, and one with no sign to it lies in the middle
    assert_eq!(texts(&bar(None, button(Some(Sign::Search), "🔎"))), 0);
    assert_eq!(texts(&bar(None, button(Some(Sign::Folder), "📁"))), 1);
    assert_eq!(texts(&bar(Some((12, 24)), button(None, "🔎"))), 1);
}

#[test]
fn the_named_sign_of_a_toggle_is_that_of_its_icon_not_of_the_one_shown_while_off() {
    let toggle = |sign, off: &str, on| BarButton {
        sign: Some(sign),
        icon_off: Some(off.into()),
        on: Some(on),
        ..BarButton::new("◧")
    };
    for cell in [None, Some((12, 24))] {
        let off = bar(cell, toggle(Sign::HalfLeft, "◨", false));
        let plain = BarButton { sign: None, ..toggle(Sign::HalfLeft, "◨", false) };
        assert_eq!(off.shown(), bar(cell, plain).shown(), "{cell:?}");
        let on = bar(cell, toggle(Sign::HalfLeft, "◨", true));
        assert_ne!(off.shown().0, on.shown().0, "{cell:?}");
    }
    let off = bar(Some((12, 24)), toggle(Sign::Folder, "F", false));
    assert!(off.masks().is_empty());
}

#[test]
fn a_switch_is_drawn_as_without_masks() {
    for on in [false, true] {
        let switch = [(Sign::Switch(on), Rect::new(2, 1, 5, 1), "▐●  ▌")];
        let desk = signs(Some((14, 28)), &switch);
        assert!(desk.masks().is_empty());
        assert_eq!(desk.shown(), signs(None, &switch).shown());
    }
}

#[test]
fn a_modal_and_a_settings_window_close_with_the_sign_of_the_tabs() {
    let show = |cell, settings: bool| {
        let mut desk = Desk::new(cell);
        desk.ui.root(Container::column());
        if settings {
            desk.ui.open(SettingsView::new("Settings", Vec::new()));
        } else {
            desk.ui.open(Modal::new("Title"));
        }
        desk.turn();
        desk.ui.clock_mut().advance(Duration::from_secs(1));
        desk.turn();
        desk
    };
    // the settings' search field has one too
    for (settings, masks) in [(false, 1), (true, 2)] {
        assert_eq!(show(Some((12, 24)), settings).masks().len(), masks);
        let today = show(None, settings);
        assert_eq!(show(Some((11, 23)), settings).shown(), today.shown());
        // where there are no icons the × stays a letter
        let corner = |s: &&Shape| s.kind == Kind::Stroke && s.area.w == 3 && s.ends[0] == 20;
        assert_eq!(today.ui.screen().shapes().iter().filter(corner).count(), 0);
    }
}

#[test]
fn a_knob_in_a_text_is_no_switch_of_the_icon_set() {
    // an app's own widget whose cells look like the switch of a settings page
    struct Knob;
    impl Styled for Knob {}
    impl Widget<Quiet> for Knob {
        type Event = ();

        fn flags(&self) -> Flags {
            Flags { clickable: true, ..Flags::default() }
        }

        fn paint(&mut self, _cx: &View<'_, Quiet>, canvas: &mut Canvas<'_>) {
            canvas.fill(Color::DEFAULT);
            let track = Color::rgb(90, 90, 90);
            let cap = TextStyle { fg: track, ..TextStyle::default() };
            canvas.text(2, 0, "▐", cap);
            canvas.text(3, 0, "●  ", TextStyle { fg: INK, bg: track, bold: false });
            canvas.text(6, 0, "▌", cap);
        }
    }
    let show = |cell| {
        let mut desk = Desk::new(cell);
        desk.ui.root(Knob);
        desk.turn();
        desk
    };
    let desk = show(Some((12, 24)));
    assert!(desk.masks().is_empty());
    assert_eq!(desk.shown(), show(None).shown());
}

#[test]
fn a_toast_says_its_kind_with_a_sign() {
    use crate::core::{Toast, ToastKind};
    let kinds = [ToastKind::Info, ToastKind::Success, ToastKind::Warning, ToastKind::Error];
    for kind in kinds {
        let show = |cell| {
            let mut desk = Desk::new(cell);
            desk.ui.root(Container::column());
            desk.ui.toast(Toast { kind, ..Toast::from("saved") });
            desk.turn();
            desk.ui.clock_mut().advance(Duration::from_secs(1));
            desk.turn();
            desk
        };
        let desk = show(Some((12, 24)));
        let ink = desk.ui.theme().get(kind.role());
        let masks = desk.masks();
        assert_eq!((masks.len(), masks[0].4), (1, ink), "{kind:?}");
        assert_eq!(show(Some((8, 16))).shown(), show(None).shown(), "{kind:?}");
    }
}
