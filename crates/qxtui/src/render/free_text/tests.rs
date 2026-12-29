use super::*;
use crate::render::{CHARACTER, Cell, GROUND, TextStyle};
use crate::{Color, Rect};

const PAGE: Color = Color::rgb(10, 20, 30);
const INK: Color = Color::rgb(200, 210, 220);

/// Texts on a page of one ground, each written at (4, row) and drawn a little beside it.
struct Page {
    cells: CellBuffer,
    texts: FreeTexts,
}

impl Page {
    fn new(lines: &[&str]) -> Self {
        let mut page = Self { cells: CellBuffer::new(20, 5), texts: FreeTexts::default() };
        page.cells.fill_rect(Rect::new(0, 0, 20, 5), Cell::new(' ', INK, PAGE));
        lines.iter().zip(0..).for_each(|(line, y)| page.write(line, y));
        page
    }

    fn write(&mut self, line: &str, y: i32) {
        let cells = Rect::new(4, y, width::of_text(line), 1);
        self.cells.write_text(4, y, line, TextStyle { fg: INK, bg: PAGE, bold: false });
        let text = FreeText { id: self.texts.keep(line), cells, ..FreeText::default() };
        let area = Rect::new(3, y, cells.w + 1, 2).intersect(Rect::new(0, 0, 20, 5));
        let (kind, stands) = (Kind::Text, Some(PAGE));
        let shape = Shape { kind, area, fill: INK, stands, text, ..Shape::default() };
        self.cells.shapes_mut().push(shape);
    }

    /// Which of the texts are drawn.
    fn drawn(&mut self) -> Vec<bool> {
        let mut list = self.cells.shapes().to_vec();
        settle(&mut list, &self.texts, &self.cells);
        self.cells.shapes_mut().clone_from(&list);
        self.cells.mark_all_dirty();
        self.cells.mark_shapes();
        let texts = list.iter().filter(|shape| shape.kind == Kind::Text);
        texts.map(|shape| !shape.text.plain).collect()
    }
}

#[test]
fn a_text_is_kept_once_and_its_place_goes_to_another_when_no_shape_names_it() {
    let mut texts = FreeTexts::default();
    let [one, two] = ["one", "two"].map(|text| texts.keep(text));
    assert_eq!(texts.keep("one"), one);
    assert_eq!(&**texts.get(two).unwrap(), "two");
    let named = |id| Shape {
        kind: Kind::Text,
        text: FreeText { id, ..FreeText::default() },
        ..Shape::default()
    };
    // a shape of another kind names none
    let list = [named(two), Shape { kind: Kind::Box, ..named(one) }];
    texts.sweep(list.iter());
    assert_eq!((texts.get(one), texts.get(two).is_some()), (None, true));
    let three = texts.keep("three");
    assert_eq!((three.at, texts.kept.len()), (one.at, 2));
    // an old name of that place is none of the new text
    assert_eq!((texts.get(one), &**texts.get(three).unwrap()), (None, "three"));
    texts.sweep([named(one)].iter());
    assert!(texts.is_empty());
}

#[test]
fn a_line_that_the_terminal_would_skip_is_no_free_text() {
    let longest = "x".repeat(LONGEST);
    assert!(["a", " ", "界é", &longest].iter().all(|line| is_drawable(line)));
    assert!(["", "a\tb", "a\u{85}", &(longest + "x")].iter().all(|line| !is_drawable(line)));
}

#[test]
fn a_text_is_drawn_while_the_cells_show_it_as_it_was_written() {
    let line = "a 界b\u{301}é";
    let at = |x: i32, change: fn(&mut Cell)| {
        let mut page = Page::new(&[line]);
        change(page.cells.get_mut(x, 0).unwrap());
        page.drawn()[0]
    };
    assert!(at(4, |_| {}));
    // the character, its colour, its look and its ground
    assert!(!at(4, |cell| cell.set_ch('b')));
    assert!(!at(4, |cell| cell.fg = PAGE));
    assert!(!at(4, |cell| cell.set_style(Style::UNDERLINE)));
    assert!(!at(4, |cell| cell.set_style(Style::BOLD)));
    assert!(!at(4, |cell| cell.bg = INK));
    // of a blank the colour does not show, but a line under it does
    assert!(at(5, |cell| cell.fg = PAGE));
    assert!(at(5, |cell| cell.set_style(Style::FAINT)));
    assert!(!at(5, |cell| cell.set_style(Style::UNDERLINE)));
    assert!(!at(5, |cell| cell.set_ch('x')));
    assert!(!at(7, |cell| *cell = Cell::new(' ', INK, PAGE)));
    // round it any character may stand, on the same ground
    assert!(at(3, |cell| cell.set_ch('x')));
    assert!(!at(3, |cell| cell.bg = Color::DEFAULT));
    assert!(!at(3, |cell| cell.bg = INK));
    assert!(at(2, |cell| cell.bg = INK));
}

#[test]
fn a_text_with_whole_characters_is_drawn_while_the_cells_hold_each_of_them() {
    let line = "I ❤\u{FE0F} 👨\u{200D}👩 e\u{301} ";
    let mut page = Page::new(&[line]);
    assert_eq!(page.drawn(), [true]);
    // the same first character alone, or with other marks, is something else
    for (at, other) in [(6, "❤ "), (9, "👨"), (12, "e\u{308}"), (12, "e")] {
        let mut page = Page::new(&[line]);
        page.cells.write_text(at, 0, other, TextStyle { fg: INK, bg: PAGE, bold: false });
        assert_eq!(page.drawn(), [false], "{other:?} at {at}");
    }
}

#[test]
fn what_is_laid_over_a_text_leaves_it_to_its_cells_unless_it_hides_both() {
    let over = Shape { area: Rect::new(5, 0, 3, 2), ..Shape::default() };
    let with = |shape: Shape| {
        let mut page = Page::new(&["name"]);
        page.cells.shapes_mut().push(shape);
        page.drawn()[0]
    };
    let solid = Shape { kind: Kind::Box, fill_alpha: 255, stands: Some(PAGE), ..over };
    assert!(with(solid));
    assert!(!with(Shape { fill_alpha: 254, ..solid }));
    assert!(!with(Shape { kind: Kind::Ground, ..over }));
    assert!(!with(Shape { kind: Kind::Drawing, stands: Some(PAGE), ..over }));
    // what is no ground of any cell lies on the text as it does on the cells
    assert!(with(Shape { kind: Kind::Stroke, stands: None, ..over }));
    assert!(with(Shape { kind: Kind::Ground, area: Rect::new(9, 0, 3, 2), ..over }));

    // under the box the cells are the box's, beside it they still have to be the text's
    let covered = |x: i32| {
        let mut page = Page::new(&["name"]);
        page.cells.shapes_mut().push(solid);
        page.cells.get_mut(x, 0).unwrap().set_ch('#');
        page.drawn()[0]
    };
    assert!(covered(6) && !covered(4));
}

#[test]
fn no_more_texts_are_drawn_than_the_terminal_takes() {
    let mut page = Page::new(&["name"]);
    let shape = page.cells.shapes()[0];
    page.cells.shapes_mut().resize(MOST_TEXTS + 3, shape);
    let drawn = page.drawn();
    assert!(drawn[..MOST_TEXTS].iter().all(|&drawn| drawn));
    assert_eq!(drawn[MOST_TEXTS..], [false; 3]);

    // nor longer ones together, and one that is not drawn takes no room
    let long = "x".repeat(LONGEST);
    let mut page = Page::new(&[&long, "name"]);
    let [long, short] = page.cells.shapes()[..] else { panic!() };
    let mut list = vec![long; MOST_BYTES / LONGEST];
    list.insert(0, Shape { fill: PAGE, ..long });
    list.extend([short, long]);
    // the long ones lie over the first row, as wide as the page
    page.cells.shapes_mut().clone_from(&list);
    let drawn = page.drawn();
    assert_eq!((drawn[0], &drawn[list.len() - 2..]), (false, &[false, false][..]));
    assert!(drawn[1..list.len() - 2].iter().all(|&drawn| drawn));
}

#[test]
fn the_cells_of_a_drawn_text_are_marked_and_those_round_it_let_it_show() {
    let mut page = Page::new(&["name"]);
    assert_eq!(page.drawn(), [true]);
    let marks = |page: &Page, y| (2..10).map(|x| page.cells.mark(x, y)).collect::<Vec<_>>();
    let whole = GROUND | CHARACTER;
    assert_eq!(marks(&page, 0), [0, GROUND, whole, whole, whole, whole, 0, 0]);
    assert_eq!(marks(&page, 1), [0, GROUND, GROUND, GROUND, GROUND, GROUND, 0, 0]);

    // its cells alone show it when something is painted over it, and no mark stays
    page.cells.get_mut(5, 0).unwrap().set_ch('#');
    assert_eq!(page.drawn(), [false]);
    assert_eq!((marks(&page, 0), marks(&page, 1)), (vec![0; 8], vec![0; 8]));
}
