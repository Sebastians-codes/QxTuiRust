# Two looks of one app

Where the terminal has Zemes, a QxTui app is drawn with rounded boxes, thin borders and soft
shadows; everywhere else it is the text interface it is today. The app is the same. This is a
design; the first step of §8 is built, the rest is not. What is a guess is marked **guess**.

## The look, as the user chose it

The strong one of the two that were shown: title bars, grips on splits, gradients, raised buttons
and a glow around what has the focus. It is on by default wherever Zemes runs, with
`allow_shapes(false)` for an app and hyq's setting `app-shapes = off` turns it off, and no widget or drawn element
of the library keeps the text look. A theme may set the look (`ShapeLook`, §4), with defaults from
its colours.

**A selected row** is as raised as the rest, but its ground is no lighter than the ground behind it:
tinted towards the accent at that luminance or below, a rim in the accent, the accent strip and a
drop shadow set it off. So dim text on it (a count, a hint) has at least the contrast it has on the
selected row of the text look; the text's colours are the cells'. In the demo's theme: dim #686875
on #1f171b, 3.20 to 1, against 3.19 to 1 on the pop-up's #19191e today.

Pictures: `gui-work.png` and `gui-popups.png` (today, the softer look, the chosen one), in
`~/.cache/hyq/scratch/qxtui/worker3/gfx2/`, drawn by a script, not by any of the code.

## 0. The rule: both looks behave the same

Whole cells, one layout, the same keys, mouse and text. A shape changes how cells look, never where
a widget is, what hits it, or what can be selected. No pixel coordinates, no text sizes, no motion
between cells. Some colours and marks of cells may differ, where a shape says the same thing better:

- On a solid fill too dark for the text look's black, text is white (`Canvas::ink_on`).
- The current row of a list is the accent's text on a raised row in every theme, also in one whose
  text look fills it with the accent (`Canvas::row_colors`): one look for the current row
  everywhere.
- A tree's rows: the focused one is marked by its rim, the one a drag would drop on by a rim too,
  and picked ones by a faint ground.
- Quiet text on a pop-up keeps its colour unless it would stand out less on the raised ground than
  on the text look's; then it is the theme's dim (`Canvas::raised_ink`).
- The selected tab has no underline of cells: the tab's own accent line stands there.

One exception to "never what hits it": a tree's folder arrow. Drawn, it stands clear of the row's
rim and so reaches into the blank column after its own, and a click there opens or closes the folder
as one on its own column does: who clicks the arrow they see must hit it. In the text look, and on a
row without an arrow, that column selects.

This is decided. Hover counts at once in both looks; only its fading out (§5.1) is
the graphical look's own.

**The test** (`both_looks`, in qxtui, headless): one script of keys, mouse, pastes and resizes is
run on two apps, shapes off and on. After every step: the cell buffers are equal once bits 26 and
27 of the second plane (§6) are masked off (and a cell's bit 31 with them where nothing else is
left in that plane), what the list above allows aside: there the characters are equal and only the
colours or the underline named may differ. The same goes for the cells a drawn pop-up shadow
reaches, which the text look shades (§5), a half block of the cell shadow aside; some of the
scripts run with cell shadows on. After every step, too: cursor and focused widget are equal; every
widget has the same rect; a hit at every cell finds the same widget; the same messages came out. It
runs over the demo and over one screen with every widget, as `every_way` does for pictures. Parity
with C# is untouched: shapes are off there.

## 1. Who makes the pixels: the window, from a list of shapes

For a program that draws this way, hyq's window is its compositor.

| hyq's window owns | the app keeps |
|---|---|
| stacking cell grounds, shapes, characters, selection and cursor | layout, hit testing, input |
| clipping to the pane, and the limits of §6 | which widget is hovered, focused, pressed |
| drawing shadows | the order of the list, so what lies over what |
| running fades, on its own clock and frames | what fades, to which colour, how long |
| scaling: cell size, zoom, radius and line width | cutting a shape to its widget's clip; anything that moves by cells |

The app sends, beside the shared cells, a list of shapes in cell units; hyq's window draws them on
the card. The other way weighed: the library draws images and hyq stacks them as pictures.

| | shapes | images from the library |
|---|---|---|
| bytes, demo screen at 900x560 px | list of ~50 x 40 = ~2 KB (**guess** on the count) | up to 900x560x4 = 2.0 MB for a full ground |
| hover on a button (90x20 px) | 40 bytes and its cells' run | 7.2 KB |
| dragging a menu 198x140 px with its shadow | ~6 records and runs | ~150 KB a frame, again at each cell |
| zoom, font change | the window redraws; the app does nothing it doesn't today | the app rasterises everything again, a round trip late |
| card work | tens of rounded-box quads; hyq has the quad and shadow shaders (`gpui_wgpu/src/shaders.wgsl`) | an upload and a textured quad |
| app CPU and code | a few records | a rasteriser with anti-aliasing and blur, ours to write (no new dependency) |
| what an outside program can do | draw bounded, clipped rectangles in its own pane (§6) | the same as pictures today |

Images would let the look be anything without changing hyq. That is their one advantage, and it
costs memory, a rasteriser and a late frame at every zoom. Shapes.

## 2. Text stays cells

Decided with §0: selectable, hyq's font, fallbacks, links and search as they are. The shape list
carries no text.

## 3. Whole cells

A shape's rect is in cells. Inside them it may be inset in sixteenths of a cell (a border through
the middle of its cells is inset 8), and it has corner radius and line width in logical pixels,
which the window scales. So shapes need no knowledge of the font, and survive zoom.

What this leaves looking poor, and stays so: a panel keeps a whole cell of border and a row of
title; buttons are one row high, so a radius beyond half a row is not possible and there is no
vertical padding; a split line takes a full column; spacing is in steps of about 9x20 px.

## 4. Widgets as parts, parts as shapes

A widget draws nothing of the graphical look itself. It names a **part**, where it is and its state
(`canvas.part(part, rect, state)`), and paints its cells as now; where shapes are off the call does
nothing. How a part becomes shapes, cell marks and fades, with the theme's `ShapeLook`, is decided in
one module (`core/canvas/parts.rs`), so an app's own widgets get the look by the same call. The
parts: surface, pop-up, title bar, button, control, field, search, row, line, grip, scrollbar,
sign (chevrons, check, radio, switch, close, plus, search), folder arrow, guide line, badge, count,
chip, cap (a key), bar, tab, strip, disc, spin. `canvas.shape` stays for a shape of an app's own. The cells themselves stay
exactly what the TUI would show, characters and colours included, but for a pop-up's shadow and
what §0 lists.

The shapes are plain: box, shadow, line, ground and **stroke** (two ends, a width, round ends). A
tick or a chevron is two strokes, a grip's dot one. The terminal knows shapes only, no widgets.

**Paint order:** the pane's own ground; then the records of the list, in order; then the grounds of
the unmarked cells whose ground is not the default; then the characters of the cells not marked ch,
with hyq's selection and cursor as today. So selected text in a field, a hover band, a coloured
label or an app's own fill inside a box stay on top of that box, and an unmarked default cell lets
the records show.

**A marked cell** is one a shape stands for: **bg**, its ground is not painted from the cell but
comes from the list; **ch**, its character is not painted either (only with bg). The marks come from
the finished cells and the list, not from what a widget says: a shape marks the cells of its area
whose ground is the one it stands for (a selection inside has another ground and stays unmarked),
the box characters its line or border runs through (bg and ch), and a stroke the character it
takes the place of. A box can also say that it stands for **every** character on its ground, for
what is drawn there by shapes whatever it is made of; that says only what is not sent, so it is no
part of the record. A drop shadow without a colour, a pop-up's, spreads on all sides: it marks
the cells two columns to each side of its box and a row above and below, and grounds are laid for
them. Where it is drawn, the cells are not darkened for the shadow at all, as hyq would show that
in steps over the soft one; text under it keeps its colour. The shadow or glow of a part, which has a
colour, marks bg on the cells it reaches that have the page's ground (below) with no other shape
between, and on no others. A shape that stands only for half blocks and bars in its ink (`▐ ▌ ▍ ▎`, the strip of a current row) marks
those, bg and ch, and leaves its other cells to what lies under it.

**What lies behind** is in the list too. Before a shape takes cells, the library looks at each: one
not yet bg-marked and not default has its ground sent as a **ground record** (a flat rect, one for a
run of one colour) just before the shape. A marked one has its records lower in the list already and
gets none. `canvas.shape` is called before the widget paints, so it reads what is behind; the marks
are set when the paint returns. The library keeps the records with the widget's shapes for later
paints of that widget alone; when the parent repaints, the child reads afresh. That this holds for
every way a widget is repainted is to be shown by step 1's `every_way` run.

**The page's ground** is laid once: where the theme gives the page a ground of its own, one ground
record of the whole screen is the lowest shape, and no part lays that ground again under itself. So a
shadow lies on it whole, all round its part. It is there only while other shapes are. Where a ground is
only in the cells (an app's own coloured bar), a shadow would show in the part's corners alone: a part
there casts none, and has no glow.

What each widget and drawn element names. "Now" is what this step draws; "rest" is step 2.

| widget or element | parts | cells marked | state | when |
|---|---|---|---|---|
| panel, `canvas.frame` | surface, title bar | bg; ch on the border | accent edge and glow when focused | now |
| panel's chips, fold arrows | badge, sign | bg, ch | hover | now |
| split, divider | line, grip | bg, ch | accent and twice as wide, and a pill under the dots, while hovered, dragged or focused | now |
| menu (context, a bar's) | pop-up, row, line | bg; ch on the border | current row raised, with its strip | now |
| pop-ups, drag ghost | pop-up, on a shadow | bg; ch on the border | what lies below dims with the cells | now |
| text field | field | bg | glow and accent edge when focused | now |
| tree rows | row | bg | current raised, hover fills and fades out | now |
| tree chevrons, the line under a marked folder's | folder, guide | bg, ch | | now |
| counts beside tree rows and in the status line | count | bg | its row's: current, hover | now |
| an app's own widget that names nothing (§4.1) | surface, title bar, line, grip, row, button, control, field, badge, thumb, trough and segments, signs (chevrons, check, radio, switch) | as when named | hover, focus, pressed, current, disabled | now |
| tree's marked-row bar, detail and drop row | strip, count, row | bg, ch | current, picked, dropped on | now |
| scrollbar, everywhere | scrollbar: a round thumb in a round track, to a sixteenth of a row | bg, ch | hover | now |
| menu bar titles, badge and icons | bar, button, disc, sign, search | bg, ch | hover, open | now |
| tab strip | bar, tab (the current one raised, the accent under it), sign (×, +), disc behind them | bg, ch | current, hover | now |
| modal's chips and close, Settings' buttons | button, the main one filled with the accent; row (close) | bg | main, hover, pressed, focus, disabled; Settings acts on the press itself, so its buttons are never held | now |
| prompt | field (the pop-up is there already) | bg | focus | now |
| picker, finder, suggestion list | field, row, line, spin | bg | current, hover | now |
| settings | row (a setting is a card), field (search, lists), trough and segment (choice, stepper), thumb, sign (switch, chevrons), line | bg, ch | current, hover, disabled | now |
| key guide, key caps in menus | cap | bg | | now |
| toast, hint, tooltip | pop-up; a toast's strip and a disc behind its sign in the role's colour; the sign, where it is `✓` or `✗` | bg, ch | | now |
| what is dragged | pop-up with its strip in place of the list's own line at the row, its text in the middle (5.3), chips for the count and what a drop would do; for an app's own look (`DragLook`) its picture, over the cells where the terminal lays one there (`OVER`) and in them elsewhere, or a pop-up under each area it painted in cells | bg, ch | folds away, a picture at once | now |
| scroll hints | sign | bg, ch | | now |
| selection, caret | none: hyq paints them over the shapes | - | | |
| spinner | spin: a ring of dots, drawn anew at each of its steps | bg, ch | turns, with motion off too | now |
| `canvas.bar` | meter: a slim rounded track and its fill, to a sixteenth of a column | bg, ch | | now |
| `canvas.sparkline` | a column for each sample, round at its top, as high as the value to a sixteenth of a row; a record a sample, so screens full of them can reach the list's 4096 (section 6), and the columns cut there show blank | bg, ch | | now |
| `canvas.status_line` | bar, and a badge for each piece on a ground of its own; a line in a colour of its own keeps its cells | bg | | now |
| `canvas.key_hint` | cap, where the theme has key hints as caps; sign (`↑ ↓ ← → ↵`), each in its own cell | bg, ch | | now |
| `canvas.drawing` | a drawing: lines, discs and rings at the screen's pixels (5.2) | blank cells | | now |
| `canvas.free_text` | a text at a place between cells (5.3) | bg, ch | | now |
| label, other braille, pictures, plain text | none: text only | - | | |

A menu bar's icons are characters the app gives. `‹ › ▴ ▾ × + ⌕ ◧ ◨ ⬓ ✓ ✗ ↑ ↓ ← → ↵` can be drawn
from strokes and boxes; every other one (`▣ ◫ ⚙ ♪` and whatever else) stays its character. Where the
terminal paints masks, `⚙ ⚠ ℹ ⊗ ⎇ ✎ ▶ ⌂ ♪` are drawn too, and any icon, also an emoji or one of a font's
own, for which the app names the sign in `BarButton::sign` (5.5). The name is that of `icon`; the
`icon_off` of a toggle is drawn by its character.

**What is in a box stands in its middle**, to the pixel, where the window draws it. A font puts `↵` or
`↑` where it likes in its cell, and with an odd number of cells left over no cell is the middle one. So:

- **A sign takes the whole box it is in** (`Part::Mark` over the button's or field's area, not over one
  cell of it) and is drawn in the middle of that.
- **A label** is written with `canvas.text_centered`, or `canvas.text_within` for a part of a row. With an
  odd number of columns left over its cells are half a column off, and the window draws it half a column
  on as a free text (5.3). This is done only on a `Part` the widget laid before: elsewhere it may be the
  label of a button that is recognised once it is painted (4.1), which then gets the same.
- **What a box holds has the same room on opposite sides**: the insets of caps, counts, tabs and the
  switch's knob are alike left and right, and a knob is as far from its track's end as from its top.
- **A title** of a frame, pop-up or panel begins over the text in the box, two columns in, though its
  cells begin a column or two later (or, for a panel without a frame, one earlier). That of a finder's
  preview is over the numbers of the lines. Behind a chip, and over a prompt's or the settings' field,
  it stays where its cells are.

Letters are taken to stand in the middle of their row; that they do is the window's part.

**A button shows the pointer in every theme.** Where lifting its colour by the look's `hover` would
move no channel by 10 of 255, as on a light theme's deep accent, it is lifted two, four or eight times
as far.

**An app's own `paint(canvas)` keeps working**, unchanged. What it draws with `canvas.frame` gets
a surface. What it writes by hand and names no part for is recognised where that is certain (§4.1),
and stays characters where it is not.

**The theme gains** `shapes: ShapeLook`: radius of a control, panel and pop-up, line width, shadow
blur and strength, gradient, glow, fade, and a control ground and edge colour of its own. Defaults
come from the theme's colours. (`Theme` is a struct with public fields; one made with `Theme::new`
is not affected.)

### 4.1 Parts a widget does not name

An app's own widget that names no part gets its parts recognised from what it painted
(`core/canvas/guess.rs`). The step runs in `paint_one`, right after `widget.paint`, and only reads: the
finished cells of the widget's rect, its flags, its state and the pointer. What it finds goes through
`parts::shapes` like a named part, so a guess looks like the real thing. Cells, layout and hit areas
are not touched, and with shapes off it does not run.

**What makes a guess certain.** Characters and colours alone prove little: a note can hold every
pattern a widget paints. Three things a text cannot know do prove something, and each guess needs one:

- **Measured by the widget:** it runs exactly from edge to edge of the rect, or of a frame found in it.
- **Set apart:** a ground of its own with a blank inside at both ends, and outside at both ends two
  blanks, the edge of a frame it is in or, in a widget one row high, one blank or the widget's edge.
  Inline code, a search match or a marked word in running text has one blank.
- **Said by the library's own knowledge:** `click_element` differs from row to row and is the same
  across a row; the ground is exactly the one `hover_band` makes; the bar is in the theme's accent; a
  ground went with the pointer from row to row while nothing was pressed.

Grounds are compared as they are seen: the terminal's own is the page's (or the overlay's), and a ground
equal to that or to what is behind it is no ground of its own.

| part | certain when | what it could get wrong, and why it does not |
|---|---|---|
| surface, title bar | a closed frame in one style, ink and ground, at least 3 by 3, that is the whole widget or has a ground of its own, unlike the one all round it. `├ ┤` in its sides are its own; no other junction is. Text in its top edge: title bar; text between blanks in its bottom edge: badge. The last corner may be `◢` | tables have junctions; a box in a diagram or code block is not the whole widget and has the ground of its surroundings. An overlay's outermost frame gets its title bar alone: its pop-up box stands for the rest already |
| line | a row that holds only `─`, from side to side of the widget with the same 0 to 2 blanks at both ends, or from side to side of a frame. `│` down a widget one column wide (a sign may stand at its end), with a grip if it captures the mouse; or down the whole first or last column of a widget with no other `│` | indent guides, graph lanes and tree guides are in inner columns or broken by nodes; `━` and `═` are left (progress bars); a rule in a note as wide as its pane is a line either way |
| row | one ground across the room, from at most one column in to at most three from the right, 1 to 3 rows, another ground above and below, and: `click_element` says rows; or `▌ ▍ ▎` in the accent in its first column, blank in all other rows (current); or the pointer is on it and the ground is `hover_band`'s; or the ground went with the pointer from one row to another (a list from then on) | an editor's current line moves with a press or a key, not with the pointer; a changed line and a code block of one line have none of these. Of several without a bar or the pointer nothing says what they are: they stay cells, and so does any other beside the one with the bar. A ground goes on behind the few things on it that have another, if two thirds of it show. The current one gets the look's strip where its first cell is blank or a bar in the accent, and none where something else is there |
| button, control | the widget is `clickable`; one ground, 1 to 3 rows, one label in at most two inks, in the middle (one cell more or less, and then drawn in the very middle if it is of one ink). Either the whole widget, or set apart in a row that holds nothing else but such grounds | status and menu bars have several texts or one at the left; a big view with one ground is higher than 3 rows. A text field filled to its end: see below |
| switch | the widget is `clickable`; a ground of 4 to 6 cells with its rounded ends, whose one character is `●` or `⬤` (turned off also `○`): at one end, with at least two cells more at the other. One ground on both sides, and a blank beside it | a dot with a word is a state, one in the middle or on a longer ground a slider |
| trough, segments | the widget is `clickable` and does not capture the mouse; labels on one ground, about as far apart all along and from the ends, one of them alone on another ground (and one more under the pointer). `click_element` tells the labels apart, or there are three or more and it says nothing. Of two, the chosen one is in the accent | bars of menus and of states have room at one end or uneven gaps; the head of a table goes from side to side |
| badge | the same ground, one row and at most two blanks beside the text, where the widget is not `clickable` or the row holds other text too. At the end of a list's rows also right above one another, if `click_element` says rows, all have the same room left and right, and nothing follows them. Of those in one column with one ground all are badges, or none. Digits with a blank either side get the count's shape, in the ground they have | a column of a table on one ground has more room on one side in some row; a word selected with its blanks: see selections below |
| field | the widget has the keyboard and one ground holds one cell of another ground, or `▏` in the accent: the caret. The ground is the whole widget, or has a ground of its own beside it and nothing right above or below it but a frame's edge; what is typed begins at the left. Or the ground is the theme's own field colour, unlike the panel's, at least 8 wide, with its room at the right. In a form, where one field is known, also the grounds in the same column that have a label to their left | an editor's text has the ground of its surroundings, or other lines above and below; line numbers are no label |
| sign | chevrons: first or last in a control's label, beside a blank; or first in a row that `click_element` calls an element. Tick boxes and radio signs `☐ ☑ [ ] [x] ( ) (•)`, before a blank and a text: in the same places, behind the row's bar or chevron, or first in a clickable widget one row high that does not capture the mouse. `× + − ⌕ ◧ ◨ ⬓ ◫ ✓ ✗ ↑ ↓ ← → ↗ ↵`: only first or last in a control's label; one that is a button's whole label is drawn in the button's middle | a `+` before a row's text is text, as in a diff; `›` between words, bullets, folds in an editor's gutter; the tasks of a note, which is clicked as one whole; `[x]` alone, which closes. `● ○` and `■ □` stay, also where they are the theme's `glyphs`: they say other things too (`■` is a stop button) |
| thumb | the last column of the widget, of a frame in it or of its overlay's box. On a track of `│` in one ink, 3 rows or more together: one run of `█`, `▐`, `┃` or of the braille a thumb is made of, in one ink, partly filled in its first and last row alone. Without a track: such braille, 3 rows or more, or 2 rows or more of the others in the theme's accent, border, dim or faint, where the rest of the column is blank. With a track it is the library's scrollbar, its thumb where the cells have it, to the quarter row; without one a thumb alone, as round. In the accent it is held; in a grey of lines it has the look's own colour, in any other its own | a chart has more of its kind to the left; the sides of boxes and tables end in corners and junctions; a ring round what has the keyboard has its other half; one row alone may mark that row |

**Buttons and fields have one look (§4), also those written by hand.** A button in the accent is the main
one. One in a grey is a button like any other: the look's own grey takes the place of the app's, if its
text reads as well on that. A field in a grey has the fill of the library's own field in the same way. The
app's grey stays where it says something: when it differs between the buttons, or the fields at rest, of a
widget, or has changed at rest or under the pointer (a field: with the keyboard) since it was first seen,
as that of a button turned on. One in a colour (a red "Delete", a field with a mistake in it) keeps it.
The chosen segment keeps its colour too, as its text goes with it.

Half blocks `▐` before and `▌` behind a ground, in its colour, are its rounded ends and belong to it.
Half blocks `▌` `▐` in the accent at both ends of a ground, or right beside it, say that it has the
keyboard, and count as blanks.

**In doubt the cells stay.** Losses, for which a widget names the part: a card in the middle of a view
without a ground of its own, a stretched button with its label at the left, buttons and tabs without a
ground, a list's current row before the pointer was over it when the list has neither a bar nor
`click_element`, a form's fields before one had the caret (one alone beside its label, with room behind
its text, is found before), choices whose labels have separators or uneven gaps, a button turned on by
its grey alone until it was seen both ways, tick boxes and radio signs in a widget of several rows that
does not say with `click_element` what is clicked, counts on rows that touch in such a widget, and
scrollbars that are grounds without characters or lie on a frame's edge.

**A text field is no button.** Both can be one ground with a text in the middle, when a field is filled to
its last cells. A field that lets the mouse select text sets `captures_mouse`; a button does not. So a
ground that is the whole of such a widget, or the only one in its one row, is never a control. Once seen
with a caret it is remembered as a field. What is left is a field without mouse selection that never had
the keyboard and is filled to its end: it would name its part.

**Named wins.** A guess that touches a cell of a named part's shapes is dropped, unless it lies wholly
inside the outline of a named box of 3 rows or more (rows in a `canvas.frame`). `Flags::as_painted`
switches guessing off for a widget. The library's own widgets set it: they name their parts (§8).

**Selections, and a blinking caret.** A widget keeps the fields, controls and badges found at its last
paint. While it keeps its size and such a place still has its ground, it stays what it was, caret on or
off, focused or not. A new ground set apart is taken only if the widget has no `selected_text`; this is
asked only when there is a new one. A change of theme forgets all of it, since every ground is another.

**What lies behind.** A guess is known only after the cells are painted over. Inside the widget the
ground behind is that of the cells beside it, read at every paint. At the widget's edge it is what was there before: only the
rim is read before the paint, when it is painted afresh, and if it is not all one ground, nothing that
is the whole widget is guessed.

**State.** Hover and pressed go to the guess the pointer is in; focus to a control that is the whole
widget or has the half blocks, and to the field with the caret; disabled to all. They are read with the
paint. A widget is painted again when the pointer comes and goes; one in which controls were found also
when it goes from one of them to the next, so that hover is never left behind. The row of a list the
pointer has left stays in the list of shapes, unlit, so that it fades out (§5.1).

**Cost.** Nothing for a widget that is not repainted, or that is `as_painted`: one test of a flag. For
the others one pass over the finished cells, which stops only at a change of ground and at frame
characters; everything else is looked at only where that pass stopped. The lists keep their capacity, so
nothing is allocated once they have their size. The text look, which is every other terminal and all
scenes of `make perf`, runs without the recogniser and pays only the test of that flag.

Whole frames of an app, median of 2,900 each way, with widgets that fill the screen repainted in every
one of them, which is the worst case:

| | with | without | more |
|---|---|---|---|
| plain page of text, 120x40 | 9.3 µs | 4.3 µs | 5.0 µs |
| the demo's page of hand-made widgets, 120x40 | 47.3 µs | 9.7 µs | 37.6 µs |
| full screen of code, all of it new, 200x60 | 73.6 µs | 63.1 µs | 10.5 µs |

On text that is about 1 ns for each cell painted. On the page of hand-made widgets about 13 µs are the
recogniser's own, by a profile; the rest is drawing the 58 shapes it found, which costs the same where
widgets name them. A frame at 144 Hz has 6,900 µs.

**Tests.** `guess/tests.rs` has made-up widgets for each line of the table, with the part, rect and state
expected, and beside them look-alikes that must lay nothing. `guess/tests/apps.rs` has the cells that
xidian's, Edi's and QxGit's own widgets paint: their buttons, forms, menus, lists, file tree and bars, and
the editor, note, diff and graphs, which stay. Random cells: no panic, no cell changed, no shape outside
the widget. `core/ui/tests/by_hand.rs` has whole screens: a button by hand looks as a named one whatever is
done to it, a field as the library's, a page after a change of theme as one that never had another, and a random script on such widgets shows the same cells and does the same with shapes and
without.

## 5. Pop-ups, scrolling, clipping, redrawing

**Order.** The list is in paint order: the tree, then each pop-up layer. A pop-up writes into a
buffer of its own, so what lies behind it is only known where the layers are laid (`lay_over`).
There, before a layer is copied onto the screen, the library does for it what `canvas.shape` does
for a widget, with the same rule: for the strip its shadow will reach and the cells its inset box
leaves open, every cell not bg-marked and not default gets a ground record, appended after all the
lower layers' records and before this layer's; a cell a lower shape marked gets none, so that
button's corners stay round under the shadow. It is done again whenever those rows are laid again,
as the shadow is. Then come the layer's shadow, its box and the rest of its records. A layer's box
record is always there, also for a pop-up that draws no frame, and hides what is under it; with a
see-through ground (`overlay = Some(Color::DEFAULT)`) it paints the pane's own ground anew, in
place of what is below, as the cells do.

**Shadows.** Where a pop-up's soft shadow is drawn, the library does not shade the cells: hyq
would show the shaded ones in steps over it. So the two looks differ in those cells, and a copy at
a takeover or crash has no shadow. The cells the shadow can be seen on, two columns to each side of
the box and a row above and below (hyq cuts it there), are bg-marked and have their grounds in the
list as above, and the shadow is drawn over them and over lower shapes. Text under it keeps its
colour. On a default ground the graphical shadow shows where the TUI's can't. A pop-up casts it
also where the theme has cell shadows off; a theme takes it away with a `shadow_strength` of 0,
and then the cells are shaded as in the TUI. The list under a field casts none on the field: there the
shadow is that of a smaller box, whose blur ends before it.

**One case through.** A text field with a selection, in a modal, over a panel of ground P, the
modal's shadow across a button (fill B) on that panel. M and F are the modal's and field's grounds, S
the selection's. The list: (1) ground P under the panel's border cells, (2) the panel's border,
(3) ground P under the button, (4) the button's box B, (5) ground P for the shadow's
and strip's cells not marked by 1 to 4, (6) the modal's shadow, (7) the modal's box M, (8) the
field's box F.

| cell | marks | what paints it, bottom first |
|---|---|---|
| panel, out of reach | none | its ground P, its character |
| panel's border line in the shadow | bg ch | 1, 2, 6 |
| plain panel cell in the shadow | bg | 5, 6; its character |
| button's corner in the shadow | bg | 3, 4 (round), 6; its character |
| modal's border cell | bg ch | 5, 7 |
| modal, blank inside | bg | 7 |
| field, not selected | bg | 7, 8; its character |
| field, selected | none | 7, 8, then ground S; its character |

**A dimmed backdrop** (`Backdrop::Dim`) fades the composed cells, and the library does the same to
the colours of every record below that layer, grounds included, with the same function. A picture
over the cells keeps its colours and has half its alpha, so the faded page comes through it, and one
in cells is shown as faintly (docs/PICTURES.md, section 2). The window knows of no other dimming.

**Over a picture** in cells the same holds as over a button: the corner shows it and the shadow lies on
it. The window paints a picture's cells after all shapes, so where a pop-up reaches (its box and the
cells its shadow can be seen on) the library puts the picture's part into the list instead, below the
shadow, and marks those cells bg and ch (`AMONG`, docs/PICTURE-PROTOCOL.md A.13). The rest of the
picture stays in its cells. A terminal that doesn't know that record gets the pop-up with whole cells
cut out of the picture, as every terminal without shapes does.

**Opening, closing, dragging.** Shapes live with the buffer they were painted into, not only with
their widget. While a pop-up opens, its box and shadow take the revealed rect (a whole small card,
corners round, where the TUI shows a cut of the content) and the shapes inside are cut to it. A
closed one folds on as a ghost after its widgets are gone: the ghost takes the list along with the
buffer and cuts it the same way. A drag's ghost likewise.

**Clipping.** The app cuts a shape to the canvas's clip itself and says which sides were cut, so
that no corner or border appears at a cut. No clip shape.

**Scrolling.** Shapes are in screen coordinates and are not moved by a `Frame`'s moves. The cells
move as today; a shape that changed place is found in the list, one that didn't is drawn where it
was. Where the terminal lets rows glide, the frame also says what of it scrolled (5.4).

**Only what changed.** hyq takes damage from two places. Runs say which cells changed, as today.
Shapes are **not** damaged by runs: hyq keeps a row's old line, not reading it again, when the row's
bytes are what they were, run or not (`zemes/board.rs`, `held_at`), so a change of a shape alone (a
hovered scrollbar widening) would never show. hyq instead compares the new list with the last one,
by key, and redraws the rect of every record added, removed or changed, old and new, a shadow's
reach included. The library sends a frame when the list differs even if no cell does. So a focus
change on a panel copies no cells. hyq's kept picture joins parts whose rows touch into one rect
(`kept.rs`, `join`), so it redraws the panel's whole rect for a border change, as it does today for
the border's cells; over a quarter of the window it draws the whole scene. In hyq the shapes of a
grid are a second instance list in the kept grid (`Grid`), so that the scene keeps its number and
only the changed parts are drawn (a new scene is drawn whole).

**In the library** each buffer keeps the shapes painted into it, by widget, in lists it reuses, as
it keeps its cells. Only when a repainted widget's list differs are the lists put together
again and written. While shapes are on, the screen is composed whole on every frame that is
composed: shapes lie under all of it, so no band of rows can be laid again alone.

**Speed.** Shapes off: one test of a flag in `shape`, `frame` and `fill`, nothing else. A quiet
frame: nothing painted, no frame sent, nothing allocated, as now. A frame with shapes writes the
list (a few KB) beside its cells. Budgets to hold, measured in step 1: no `bench` scene slower with
shapes off; hover and typing within 5 % of today's shared cells with them on (**guess** that this is
met), and hyq's time for a one-cell change still about 0.9 ms (PICTURES.md §7).

### 5.1 Hover: on at once, a short fade out

Entering shows the hover look at once. Leaving fades it over about 100 ms (`ShapeLook`, 0: none).
The window runs the fade; the app sends one frame and then does nothing.
An app that turns animation off (`OverlaySettings::animate`) sends `fade` 0.

**The message** is that frame's record for the shape: its new colour and `fade` in milliseconds,
"go to this in this time". It is not a message of its own, so that it arrives with the cells and
cannot be lost with a passed-over frame.

- The window knows a shape again by its **key**, a number unique in the whole list, which the library
  hands out to each shape and keeps across frames (two shapes may have the same kind and place: the hovered row and the
  current one), and by its kind. A shape whose rect changed does not fade. A fade starts when a record's colour or
  alpha differs from the one it is going to, and has `fade` > 0; with 0 it is there at once. A
  record sent again unchanged leaves a running fade alone.
- **Cut short**, it goes on from the colour it has: a new fade starts there; `fade` 0 (the mouse is
  back) jumps to the hover colour.
- **Text with the box:** the record's flag *text too* asks the window to fade the text colour of the
  cells in the rect as well. No part sets it, and hyq does not draw it yet.
- A fade ends at once, at its target, when its record is gone or its place or size changes, or the
  look is turned off.
- **Scrolling under a resting mouse fades nothing:** a list that scrolled keeps no row the light
  left.
- **A shape that only hover shows** (a row's fill) stays in the list with alpha 0 after it is left,
  until the light moves again. No timer and no frame for it: left in the list, it shows nothing.
- **Redrawn:** the window draws once a refresh while a fade runs; after the last step it asks for no
  further frame.

A fade is not in the cells: copy, agents and `both_looks` see the target colours from the start,
and the TUI look has no fade. hyq tests the colours at 0, 50 and 100 ms with a set clock, and a fade
cut short halfway.

### 5.2 Drawings

A graph or a chart can have thousands of lines and dots at any angle, more than the list has records and
none of them on whole cells. `canvas.drawing` lays all of them as **one** shape, at its place in the
list: over what was laid before it, under what comes after it and under the text on it.

- **What it is made of** are two lists the app keeps: `Points`, and `Marks` that name points by
  number. Each has a version, another after every change. Only a buffer that lacks a version is
  written that list, so moving the camera sends no list, dragging a dot only the points, and a still
  drawing nothing at all. Drawings may share lists: a ring that pulses is a small one of its own over
  the large one's points.
- **A curve**, or a line that changes its colour on the way, is made of many lines, one behind the
  other in the list. Each but the first says with `Mark::joined` that it goes on from the one before.
  Then no joint shows, however see-through they are, and each goes from the colour and the alpha of
  the one before to its own. In braille this changes nothing.
- **Where it is seen from** is the `Camera`, in the record. Its unit is half a cell's width across
  and down, so a circle stays one in every font. `Canvas::units` says how high a row is in
  units, `Tree::units_at` where the pointer is, to the pixel where the terminal reports that.
- **The cells behind it stay blank** where the window draws it; they are not filled with braille for
  whoever reads them. An app that wants it read writes the names on it as text, which lies over it.
- **In braille** (no `DRAW`, or from the frame in which Zemes is lost): lines are one dot wide,
  marks fainter than a quarter are left out, as a cell has one ink and a glow would take it; other
  faint marks are mixed with the ground, as the terminal says its own looks. A mark in the ground's
  own colour takes away the dots under it.
- **Disabled** goes all the way to the dim colour, **below a dialog** half way to the backdrop: the
  record's tint, so no list is sent for it.
- **Size:** 8 drawings on a screen, with as many points and marks as the lists have. The buffers
  grow with them; where a terminal refuses the room, the drawings that no longer fit beside those
  painted before them are in braille. An older hyq takes
  32,768 points in a list and 65,536 marks together, and what is past them is not drawn.
- What an app paints over a drawing is not guessed at (4.1).

### 5.3 Free text

A name beside a dot, a number on an axis or in a diagram's box belongs at a place that no cell has.
`canvas.free_text` takes a point in cells, as fine as wanted, a line, its style, and whether the line
begins, is centred or ends there. It knows nothing of drawings; `Units::cells` turns a drawing's
units into such a point.

- **It is always in the cells**, at the place nearest to its own, on every terminal and in both
  looks. So copy, search, links, the pointer and agents find it as any text.
- **The library uses it itself** for labels, titles and values whose place no cell has (§4). Their
  cells are those the text look has.
- **Where the window draws it** (`TEXT`), those cells are marked, ground and character, and the text
  stands at its point, in the cell's size, as wide as its columns.
- **It is drawn only while its cells show exactly it.** Written over or lit up in part, or on a
  ground that is not its style's, it is the plain cells: what is seen never says something else than
  what is read. This is worked out anew from the composed screen in each frame, so the app has
  nothing to say about it; only it paints the text after what it lies on. Cut at the widget's edge or
  partly under a pop-up, what is left of it is still drawn.
- **A ground of its own stays in the cells.** Between cells the text would hang off it, so it is drawn
  there only if every cell it reaches into has that ground: paint the chip or card first, larger than
  the text.
- **Moving it** rewrites cells only when it comes nearer to another one, and sends its string once:
  the string is in the store, the record has the point.
- **Disabled and below a dialog** it has the ink of its cells.
- **Limits:** 256 bytes a text, 1,024 texts and 32,768 bytes together; what is past them, or has a
  control character, is plain cells.

### 5.4 What glides

Two things move on the way to their new place where the terminal has the feature `GLIDE`: rows that
scrolled, and a few marks. In both the app has its new state at once, as everywhere: the cells of
the frame are those of the end, and are the same with and without `GLIDE`. The terminal alone draws
the way there; the app sends one frame and does nothing more.

**Rows.** A widget says in each paint which of its cells scroll and which row or line is the first
of them: `canvas.scrolls(area, offset)`. The area holds the rows alone: what stays (a header, a
frame, a scrollbar) lies outside. It is absolute, so a frame that is passed over loses nothing. The
tree, picker, finder, settings, menu, suggestions and text field say it, and an app's own widget
does with the same line. On a terminal of escape codes it is what tells the renderer to move lines
instead of printing them.

- Each area is a record of its own behind the shapes, kind 8, with a key that stays as long as the
  widget and its place among the widget's areas do.
- No area is sent where something lies over it, a pop-up or its shadow or another widget that is
  not inside it: gliding rows would take it along. Of two that overlap, one in the other, the outer
  one is sent.
- The rows are there at once while a button is held that was pressed outside the area: the hand on
  a scrollbar leads them.

**Marks.** The bar of the current row, the front tab and the knob of a switch go from their old
place to the new one. Their records carry flag 128 and a key of their role, which stays as they
change their place. An app's own mark does the same with `Shape::glides`, a number of the widget's
choice below 32768, in the time of its `fade`. A mark in rows that scroll rides with them. For that
a switch or a tab there is known by its row in the content, not on the screen, where a notch of the
wheel can bring another to the same place: `scrolls` is called before the rows are painted, and a
number of the app's own names the thing too, not its place.

`ShapeLook::glide` is how long both take (0: none); the library's marks have it as their `fade`, and
an app gives it to its own. An app without animation (`OverlaySettings::animate`) sends neither
areas nor flags. The demo's page of own widgets has both in its list of choices.

### 5.5 Icons

QxTui has a set of 64 icons of its own (`core/canvas/icons.rs`): the signs above, the steps of the
spinner's ring, and settings, folder, file, save, warning, info, error, git branch, terminal, bell,
edit, delete and play, and those of an app that shows files: home, picture, film, music, archive,
code, PDF, text, download, drive, USB stick, network server and clock. Strokes can't draw these. Boxes
side by side and rows, for the two ways to show a list, are named by the widget and have strokes. Each is a mask, one byte of coverage for a pixel, drawn
by hand for each of five sizes. It is sent as the protocol's mask record; neither the protocol nor a
terminal knows that it is an icon, and an app's own widget lays a mask of its own in the same way
(`canvas.shape`, for the size `View::mask_cell` gives).

| cells of at least | 12x24 | 14x28 | 16x32 | 16x36 | 20x40 |
|---|---|---|---|---|---|
| height of the drawings | 16 | 20 | 22 | 24 | 28 |

The largest that is no wider and no higher than the cell is taken, in device pixels. For smaller cells
(10x22, 11x23), and where the terminal has not both features (cell size and masks), nothing changes: the
same strokes, cells and records as without icons. Icons are never stretched. When the cell gets another
size every widget paints again, with the masks for that.

- **Place:** in the middle of the area the widget names; an odd pixel left over goes to the right and
  below. The ink of most icons reaches a pixel or two into the cells beside it.
- **The strokes stand by.** With each mask the list has the strokes that were drawn until now, marked
  `spare`. They rest while the mask is sent, and are drawn in its place when it can't be: when its cells
  say something else (something was written over them, or nothing is there), when the cells it reaches into aren't blank or
  lie off the screen, when a shape laid later covers it, or when the store of shared bytes is full. An
  icon with no strokes then shows its character.
- **By character or by name.** `Sign::of` takes a character only where it means one thing. `▤ ▯ ▣ ◔ ⌫`,
  `>` and most of the files' signs (`▨ ▥ ▦ λ ¶ ≡ ↧ ⊟ ⏏ ⇄ ◷`) say other things as well: for those the widget names the sign. A sign that is named
  (`Part::Mark`) stands for whatever the widget writes in its area, which the library notes once the
  widget has painted; one found by its character stands for that alone.
- **In an app's own pictures.** `Sign::mask(cell)` gives the drawing itself, for a picture an app makes
  in pixels: what it drags, a page's card, a chart.
- **A switch has no icon.** It keeps its strokes at rest and on its way: they fill the room it has and
  glide. The set's two drawings of one are not used.
- **Colour:** one ink, the sign's. A tick box or radio button that is on has the accent.

## 6. The protocol addition, and falling back

A feature bit `6 SHAPES`, meaningful only with `CELLS`; on when both `Hello`s have it.

- `Buffers` gains two fields at its end: where the shape area lies in a buffer, and how many
  records it holds (at most 4096).
- With `SHAPES`, T30 and P17 (a screen looks as the same cells printed) hold for a grid without
  shapes or marks only; the protocol text says so. The printed screen is the TUI look.
- The area: a count (4 bytes), 4 zero bytes, then records. It is written between the two writes of
  the frame's number (P18), and every buffer holds the whole list.
- Second plane, two new bits (24 and 25 are in use, 26 on are free): **26** a shape stands for this
  cell's ground, **27** for its character, only ever with 26. A terminal without `SHAPES` ignores them (hyq's decoder
  reads only the bits it knows, `zemes/screen.rs`). The second plane is read only where the cell's
  bit 31 is set (A.4), so a marked cell has bit 31 too. **Cost in hyq:** such rows leave `bring`'s
  fast path for the character-by-character one, and `look` reads 8 more bytes for each marked cell.
  Step 1 measures it on a screen full of marks; if it shows, hyq gets a fast path for cells whose
  second plane holds marks only. Marks in the cells are kept over marks in the list because a pop-up
  that overwrites cells then removes the marks under it by itself.

A record, 40 bytes:

| at | size | |
|---|---|---|
| 0 | 8 | column, row (i16), columns, rows (u16) |
| 8 | 4 | kind (1 box, 2 shadow, 3 line, 4 ground, 5 stroke, 6 drawing, 7 text, 8 what scrolls, 11 a picture's part), flags, radius, line width (quarter pixels); docs/PICTURE-PROTOCOL.md A.8 has all of it |
| 12 | 4 | inset left, top, right, bottom in sixteenths of a cell |
| 16 | 12 | fill, line colour, encoded as a cell's colour; 4 zero bytes |
| 28 | 4 | box: the title gap's first column and width; shadow: blur and strength |
| 32 | 8 | fade in ms (u16), fill alpha, line alpha, 1: text too, 1 zero byte, key (u16) |

**Limits**, so that a program can do no more than with text: the terminal copies the list before it
looks at it, clamps every number, clips every shape to its pane, skips unknown kinds, and stops
drawing shapes once their summed area is eight times the screen (overdraw). No shader, path,
pointer or length from outside.

**Falling back** needs no special path, because the cells are the whole TUI screen:

- A terminal without `SHAPES`: the feature is off, `shape` does nothing, no cell is marked.
- Zemes ends mid-run (`Gone`, hang-up): the app prints its screen (P29); escape codes know nothing
  of the two bits, so it is the TUI look.
- Another window takes over, one without shapes: it ignores the bits and the list and shows the
  TUI look at once. The app stops making shapes at that window's `Hello` and sends the screen
  whole. A window with shapes taking over gets them with the whole screen of P22.
- What the terminal copies into its own screen at `Drop` or a crash (T34) is the cells **without
  their marks**. hyq puts the decoded cells into the pane's own screen (`pane.rs`, `copy_screen`),
  which has no list: a mark carried along would leave that ground or border unpainted for good. The
  copy clears the marks. Test: a program with marked cells ends without a last print, and the pane
  shows every ground and border character.

## 7. Copying, selecting, screenshots, agents

- **Copy, selection, search, links, agents reading a pane**: the cells, unchanged, border
  characters included. Nothing about them differs between the looks.
- **Selection highlight** is hyq's and is drawn over shapes and under characters, as over grounds.
- **Screenshots** of a window or pane show the graphical look, as they show pictures.
- **hyq's drawn-text tests** must treat bit 26/27 cells as their characters.

## 8. Order of work

Each step is of use alone and leaves both looks working.

1. **The shared part, splits and the first widgets.** The protocol bit, area and stroke; hyq draws
   the five shapes and runs the hover fade; the parts module; panel, split, divider, menu, pop-ups,
   text field, tree rows and chevrons, plain controls. A demo with both looks. Measured: bytes a
   frame, hyq's time for a hover and for opening a pop-up against shared cells, the copy of rows
   full of marks, a quiet frame's allocations. The user looks at it.
2. **All the rest, one task:** every "rest" row of §4's table. Each widget names parts in a line or
   two; what is new is only how the parts module draws a switch's and a tab's state, and the icons.
3. `ShapeLook` in the theme files, tuning on the real screen.

Not in any step: pixel layout, movement between cells. The hover fade is the one thing
the window animates.
