# Two looks of one app

Where the terminal has Zemes, a QxTui app is drawn with rounded boxes, thin borders and soft
shadows; everywhere else it is the text interface it is today. The app is the same. This is a
design; nothing of it is built. What is a guess is marked **guess**.

## For the user to decide

1. **On by default where the terminal can?** Recommended: yes, with `allow_shapes(false)` for an
   app and a setting in hyq to turn it off.
2. **How strong a look?** Recommended: as in the picture: small radii, one soft shadow under
   pop-ups, no gradients, the theme's own colours. The gain is modest, because nothing moves off
   the cell grid: buttons, fields, rows, pills and pop-ups get better, running text does not.
3. **May a theme set the graphical look (radius, shadow, control ground)?** Recommended: yes, all
   with defaults derived from the colours it has, so no theme has to change.

Pictures: `demo-both.png` (today above, shapes below, same content), in
`~/.cache/hyq/scratch/qxtui/worker3/gfx1/`, drawn by a script, not by any of the code. It shows the
end of the table in §4 (chevrons and pills too), not the first step.

## 0. The rule: both looks behave the same

Whole cells, one layout, the same keys, mouse and text. A shape changes how cells look, never where
a widget is, what hits it, or what can be selected. No pixel coordinates, no text sizes, no motion
between cells. This is decided. Hover counts at once in both looks; only its fading out (§5.1) is
the graphical look's own.

**The test** (`both_looks`, in qxtui, headless): one script of keys, mouse, pastes and resizes is
run on two apps, shapes off and on. After every step: the cell buffers are equal once bits 26 and
27 of the second plane (§6) are masked off (and a cell's bit 31 with them where nothing else is
left in that plane); cursor and focused widget are equal; every widget has
the same rect; a hit at every cell finds the same widget; the same messages came out. It runs over
the demo and over one screen with every widget, as `every_way` does for pictures. Parity with C#
is untouched: shapes are off there.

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

## 4. Widgets as shapes

A widget paints its cells as now, and adds shapes with `canvas.shape(...)`, which does nothing when
shapes are off. It marks the cells a shape stands for: **bg** (don't paint this cell's ground) or
**ch** (don't paint its character). The cells themselves stay exactly what the TUI would show,
characters, colours and shadow included.

**The ground of a marked cell** is painted from the list, never from the cell, which holds the
widget's own fill and no longer what was behind it. So with every bg mark the library sends **ground
records**: flat rects, one for each run of one colour, saying what lies behind. Without them a
rounded button on a coloured panel would have corners in the pane's colour. A default ground needs
none. `canvas.shape` reads the colours from the cells before the widget paints over them (it is
called first) and keeps them with the widget's shapes for later paints of that widget alone. When
the parent repaints, the child reads them afresh. Whether this holds for every way a widget is
repainted is to be shown by step 1's `every_way` run.

| widget | shapes | cells marked | hover / focus / pressed |
|---|---|---|---|
| clickable custom widget, modal chip | rounded fill | bg | the fill's colour, as its cells have it / a ring inside the cells / darker fill |
| text field | rounded box with border | bg | border brighter / accent border |
| panel, `canvas.frame` | rounded box through the border cells, gap for the title | ch on the border | accent border when focused |
| panel header chip and lead | rounded fill | bg | as buttons |
| tree, list rows | rounded fill under the current and the hovered row, accent strip on the current; pill behind a detail | bg (the `▌`: ch) | hover fill, fading out; the current row follows focus |
| split, divider | 1 px line in the cell's middle | ch | accent, 2 px, while hovered or dragged |
| scrollbar | rounded track and thumb, at the braille's quarter-cell steps | ch | wider when hovered, inside its column |
| menu bar, menu | pop-up box, shadow, rounded current row, separator line | bg, ch | current row |
| tab strip | rounded-top tab for the current one, strip line | bg, ch of `▎` | hover ground; × gets a round ground |
| modal, picker, prompt, finder, settings, key guide | pop-up box, shadow; fields, rows and buttons as above | bg, ch on borders | as their parts |
| toast, hint, suggestion list | pop-up box, shadow | bg, ch | a toast's role colour as a left strip |
| check, radio, chevrons (settings, tree, panel) | stay characters in step 1; later `icon` shapes | - / ch | |
| spinner, label, braille graphs, pictures | none | - | |

**An app's own `paint(canvas)` keeps working**, unchanged. What it draws with `canvas.frame` gets
the box. What it fills with a non-default ground over its whole rect, on a widget that is
`clickable` and `focusable` (the demo's `Button`), gets the rounded control surface. Box characters
it writes by hand stay characters. So an app's own drawing may look square next to the rest.

**The theme gains** `shapes: ShapeLook`: radius of a control, panel and pop-up, border width,
border colour, shadow blur and strength, control ground. Defaults come from the theme's colours.
(`Theme` is a struct with public fields; one made with `Theme::new` is not affected.)

## 5. Pop-ups, scrolling, clipping, redrawing

**Order.** The window paints cell grounds, then the shapes in list order, then characters and
lines. The list is in paint order: the tree, then each pop-up layer. A pop-up's box is opaque, so
it covers the shapes under it; its cells already replaced the text and the marks under it. A see-through pop-up
(`overlay = Some(Color::DEFAULT)`) lets shapes show as it lets the ground show.

**Shadows.** The library shades the cells as today (`darken`, `soft` with its `▌▀▘` in blank
cells), so both looks have the same cells, and a copy at a takeover or crash still has a shadow. In
the graphical look those cells are marked: bg, with ground records holding the colours from before
the shading, and ch where `soft` put a half block. The window draws the soft shadow shape over that
ground. Text under a shadow keeps its dimmer colour. A shadow reaches at most two columns sideways
and one row down (today's reach); hyq cuts it there.

**A dimmed backdrop** (`Backdrop::Dim`) fades the composed cells, and the library does the same to
the colours of every record below that layer, grounds included, with the same function. The window
knows of no dimming.

**Opening, closing, dragging.** Shapes live with the buffer they were painted into, not only with
their widget. While a pop-up opens, its box and shadow take the revealed rect (a whole small card,
corners round, where the TUI shows a cut of the content) and the shapes inside are cut to it. A
closed one folds on as a ghost after its widgets are gone: the ghost takes the list along with the
buffer and cuts it the same way. A drag's ghost likewise.

**Clipping.** The app cuts a shape to the canvas's clip itself and says which sides were cut, so
that no corner or border appears at a cut. No clip shape.

**Scrolling.** Shapes are in screen coordinates and are not moved by a `Frame`'s moves. A shape that
passes straight through the moved rows (both its ends outside them) looks the same after the move
and needs nothing; one that starts, ends or has a corner inside them needs runs over its old and new
cells.

**Only what changed.** Runs stay the only damage, and MUST cover every cell where the picture
changes, also when the cell's own bytes are the same: for a box with a fill whose fill changes, all
its cells; for a box that is only a border, its edge cells; for a shadow, the strip it reaches. So a
focus change on a panel copies no inside cells, and a scroll inside it stays a move. hyq's kept
picture joins parts whose rows touch into one rect (`kept.rs`, `join`), so it redraws the panel's
whole rect for a border change, as it does today for the border's cells; over a quarter of the window
it draws the whole scene. In hyq the shapes of a grid are a second instance list in the kept grid
(`Grid`), so that the scene keeps its number and only the changed parts are drawn (a new scene is
drawn whole).

**In the library** each buffer keeps the shapes painted into it, by widget, in lists it reuses, as
it keeps its cells. Only when a repainted widget's list differs are the lists put together
again and the changed rects added to the runs.

**Speed.** Shapes off: one test of a flag in `shape`, `frame` and `fill`, nothing else. A quiet
frame: nothing painted, no frame sent, nothing allocated, as now. A frame with shapes writes the
list (a few KB) beside its cells. Budgets to hold, measured in step 1: no `bench` scene slower with
shapes off; hover and typing within 5 % of today's shared cells with them on (**guess** that this is
met), and hyq's time for a one-cell change still about 0.9 ms (PICTURES.md §7).

### 5.1 Hover: on at once, a short fade out

Entering shows the hover look at once. Leaving fades it over about 100 ms (`ShapeLook`, 0: none).
The window runs the fade; the app sends one frame and then does nothing.

**The message** is that frame's record for the shape: its new colour and `fade` in milliseconds,
"go to this in this time". It is not a message of its own, so that it arrives with the cells and
cannot be lost with a passed-over frame.

- The window knows a shape again by its **key**, a number the library gives each shape of a widget
  and keeps across frames (two shapes may have the same kind and place: the hovered row and the
  current one), and by its kind. A shape whose rect changed does not fade. A fade starts when a record's colour or
  alpha differs from the one it is going to, and has `fade` > 0; with 0 it is there at once. A
  record sent again unchanged leaves a running fade alone.
- **Cut short**, it goes on from the colour it has: a new fade starts there; `fade` 0 (the mouse is
  back) jumps to the hover colour.
- **Text with the box:** the record's flag *text too* makes the window fade the text colour of the
  cells in the rect, from the colour it shows to the one the cells now have, in step with the box.
  It needs no data: the window has both. So dark text on a light hover ground never stands on the
  dark ground. Lines without a colour of their own follow the text.
- A fade ends at once, at its target, when a character in its rect changes, a move takes its rows,
  its record is gone, the grid changes size, the pane is hidden or another window takes it over.
- **Scrolling under a resting mouse fades nothing:** the library gives a `fade` only when hover
  left because the mouse moved. When content moved instead, it says 0.
- **A shape that only hover shows** (a row's fill) stays in the list with alpha 0 after it is left.
  The library drops it at that widget's first paint more than the fade time later. No timer and no
  frame for it: left in the list, it shows nothing.
- **Redrawn** is the shape's own rect, once a refresh while the fade runs; after the last step the
  window asks for no further frame. (hyq's kept picture draws the first small change whole,
  `kept.rs`; whether a fade starts with one such frame is to be measured.)

A fade is not in the cells: copy, agents and `both_looks` see the target colours from the start,
and the TUI look has no fade. hyq gets a test with a set clock: colours of box and text at 0, 50
and 100 ms, and a fade cut short halfway.

## 6. The protocol addition, and falling back

A feature bit `6 SHAPES`, meaningful only with `CELLS`; on when both `Hello`s have it.

- `Buffers` gains two fields at its end: where the shape area lies in a buffer, and how many
  records it holds (at most 4096).
- With `SHAPES`, T30 and P17 (a screen looks as the same cells printed) hold for a grid without
  shapes or marks only; the protocol text says so. The printed screen is the TUI look.
- The area: a count (4 bytes), 4 zero bytes, then records. It is written between the two writes of
  the frame's number (P18), and every buffer holds the whole list.
- Second plane, two new bits (24 and 25 are in use, 26 on are free): **26** a shape stands for this
  cell's ground, **27** for its character. A terminal without `SHAPES` ignores them (hyq's decoder
  reads only the bits it knows, `zemes/screen.rs`). The second plane is read only where the cell's
  bit 31 is set (A.4), so a marked cell has bit 31 too. **Cost in hyq:** such rows leave `bring`'s
  fast path for the character-by-character one, and `look` reads 8 more bytes for each marked cell.
  Step 1 measures it on a screen full of marks; if it shows, hyq gets a fast path for cells whose
  second plane holds marks only. Marks in the cells are kept over marks in the list because a pop-up
  that overwrites cells then removes the marks under it by itself.

A record, 40 bytes (**proposed**):

| at | size | |
|---|---|---|
| 0 | 8 | column, row (i16), columns, rows (u16) |
| 8 | 4 | kind (1 box, 2 shadow, 3 line, 4 ground), flags (cut sides, one side's strip), radius, line width (quarter pixels) |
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
- What the terminal copies into its own screen at `Drop` or a crash (T34) is the cells.

## 7. Copying, selecting, screenshots, agents

- **Copy, selection, search, links, agents reading a pane**: the cells, unchanged, border
  characters included. Nothing about them differs between the looks.
- **Selection highlight** is hyq's and is drawn over shapes and under characters, as over grounds.
- **Screenshots** of a window or pane show the graphical look, as they show pictures.
- **hyq's drawn-text tests** must treat bit 26/27 cells as their characters.

## 8. Order of work

Each step is of use alone and leaves both looks working.

1. **Trial: one window.** Protocol bit and area; hyq draws box and shadow and runs the hover
   fade; library has ground records, `canvas.shape`, `canvas.frame`, the menu, the text field, the clickable surface
   and a list's rows. A small demo with a list, some buttons, a panel, a field and a pop-up, to
   feel the hover. Measured: bytes a frame, hyq's time for a hover and
   for opening the pop-up against shared cells, the copy of rows full of marks, a quiet frame's
   allocations. `both_looks` comes
   with this step. The user looks at it.
2. The tree's pills and strip, split and divider lines, scrollbar.
3. Tabs, menu bar, modal, picker, prompt, finder, settings, key guide, toasts, hints.
4. `ShapeLook` in the themes, tuning on the real screen.
5. Icons for chevrons, checks and radios.

Not in any step: pixel layout, free text, movement between cells. The hover fade is the one thing
the window animates.
