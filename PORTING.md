# What is ported

C# paths are under `~/source/projects/QxTUI/src/QxTui`; tests under
`~/source/projects/QxTUI/tests/QxTui.Tests`. States: —, wip, done. The column parity names the
tests that compared a part with the C# until 2027-01-01 (`crates/parity`, in git before that).

## 1. Pure parts

| C# | Rust | parity | state |
|---|---|---|---|
| Core/Color | color | color | done (no C# unit tests for it) |
| Layout/Primitives | geom | — | done (plain data) |
| Render/Cell | render/cell | through render | done |
| Render/CellBuffer, RenderClip, UnicodeWidth, Text, TextWrap, Box | render/{buffer,width,text,wrap,frame} | width, buffer, text | done (Box is render/frame) |
| Render/Renderer, SpanWriter, DamageRect, KittyPlaceholder, Caret | render/{renderer,writer,damage,image,caret} | render | done |
| Layout/LayoutNode, Placement, Dsl | layout | layout | done |
| Animation/*, Reactive/Signal, Core/SmoothedSampler | anim, signal | anim | done |
| Terminal/KeyParser, MouseEvent, CprSniffer | terminal/{keys,mouse,cpr} | keys, caps | done |
| Terminal/TerminalCaps, TerminalSequences | terminal/{caps,sequences} | caps | done |
| Terminal/{ITerminal, PosixTerminal, StreamTerminal, HeadlessTerminal, FramePresenter}, Render/FramePacer | terminal/{posix,stream,headless,presenter}, render/pacer | stream, presenter, pacer | done (the C# cases that drive an `App` come with it) |
| Render/Syntax, SyntaxLines | text/syntax | syntax | done |
| Core/Fuzzy | text/{fuzzy,chars} | fuzzy, chars | done |
| Render/LineDiff | text/diff | diff | done |
| Render/Markdown | text/markdown | markdown | done |
| Core/Theme, ThemeFile | core/theme | theme | done |
| Core/Canvas | core/canvas | canvas | done |
| Render/KeyHints, StatusLine, HalfBlockSurface, Sparkline, Bar, RingHistory | render/… | painters | done (the menu test comes with the menus) |

Of Layout/Dsl nothing is carried over: a `Style` literal does what its setters do, and its
`Compose` helpers build widgets, so they come with those.

## 2. The app (after 1's renderer, layout and keys)

Core/{App, AppHost, CoreScheduler, Widget, Canvas, KeyboardState, DragDrop, menus, tooltips,
Clipboard, FileWatcher, DesktopNotify}, Testing/Bench. How widgets are owned and talk to the app
is designed before this starts.

| C# | Rust | parity | state |
|---|---|---|---|
| Core/{App, Widget}: the tree, messages, layout, painting | core/{ui,widget} | ui | done |
| Widgets/{Container, Label} | widgets/{container,label} | ui | done |
| The whole screen, driven by a script (`parity/oracle/Screens.cs`) | core/ui | screen | wip: cells, bytes, resize, keys, mouse, paste, timers, messages, jobs, external programs, reattach, held keys |
| `App.SendGraphics` and what each app does around it (`Kitty.cs`) | terminal/pictures, core/pictures | none: made anew, see docs/PICTURES.md | done without sixel and the graphics card |
| Core/KeyboardState (`app.Keys`): held keys, and their releases when the terminal is handed on | core/{keyboard,ui} | screen | done; `TerminalFocused`, `TerminalFocusChanged` to come |
| Core/Clipboard, copying a selection, pastes into the focused input | core/{clipboard,ui} | clipboard | done; Windows left out |
| Core/{AppHost, CoreScheduler}: several apps on a thread, the work beside them | core/ui/hosted | scheduler | done; a timer cancelled by an earlier one of its pass stays unrun (DIVERGENCES) |
| Core/FileWatcher | core/watch | (tests) | done on Linux; elsewhere it cannot be made |
| Core/DesktopNotify | core/{notify,ui/notice} | (tests) | done |
| Overlays, tooltips, context menus, resting (`App.cs`, `ContextMenuPopup`), Widgets/Modal | core/ui/{overlay,menu,tip,rest}, widgets/modal | screen | done; the C# tests of prompt, picker, inline mode, `TreeView` fit and list hints come with those |

## 3. Widgets (after 2)

First those xidian and Edi use, then the rest.

| C# | Rust | parity | state |
|---|---|---|---|
| Widgets/Toast, `App.{ToastArea, ToastPlacement, DesktopNotifications}` | core/ui/toast | screen | done; `Toast.Colors`, the old filled look for callers that paint their own, left out |
| Widgets/TextField | widgets/{text_field,line_edit} | screen, lineedit | done |
| Widgets/{VScroll, TreeView} | widgets/{vscroll,tree_view} | screen | done |
| Widgets/Split | widgets/split | screen | done |
| Widgets/{Panel, Divider} | widgets/{panel,divider} | screen | done |
| Widgets/KeyGuide | widgets/key_guide | screen | done |
| Widgets/{Prompt, Picker} | widgets/{prompt,picker} | screen | done; the field's right-click menu is not in the parity script yet |
| Widgets/Finder | widgets/finder | screen | done |
| Widgets/{MenuBar, TabStrip} | widgets/{menu_bar,tab_strip} | screen | done |
| Widgets/Spinner | widgets/spinner | spinner | done |
| Widgets/SettingsView | widgets/settings | screen | done |

Plasma brings its allocation case with it: a steady frame makes none (`PlasmaTests.cs:175`), in
`crates/qxtui/tests/alloc.rs`.

A whole frame of a tree, a field and a modal allocates nothing, with nothing new and with the
three painted again (same file). Measured in the original (`notes-*` scenes, 200x60): none with
nothing new, 4,224 bytes a frame with the three painted again.

## Additions

What the C# has no twin of. With none of it in use, the bytes and the shared cells are as
without it, so parity stands unchanged.

- Link addresses: `Canvas::link` and `CellBuffer::set_link` make cells lead to an address. It
  goes out as OSC 8 (with an `id` made of the address, so what lies apart is one link; bytes
  past printable ASCII percent-encoded) and through Zemes' shared cells (as given, in the store
  of texts). An address that is empty, longer than 8192 bytes or has a control character links
  to nothing. No widget sets one by itself. As with an underline's colour, the address goes with
  the cell and not with what is written there: text written over a linked cell keeps the link, until
  a fill takes it away or an empty address does.
- Drawings: `Canvas::drawing` shows lines, discs and rings at any angle and size, for graphs,
  charts and the like: at the screen's pixels where the terminal has `DRAW`, else in braille
  (docs/GRAPHICS.md 5.2). With none on the screen no list is kept, and a buffer of cells is as
  without them.
- Free text: `Canvas::free_text` writes a line at a point between cells, for a chart's axis, a
  diagram's box or a name beside a dot. The nearest cells have it on every terminal; one with `TEXT`
  draws it at its point (docs/GRAPHICS.md 5.3).
- Icons: where the terminal paints masks and its cells are at least 12x24 pixels, the widgets' signs are
  drawn from an icon set of the library's own (docs/GRAPHICS.md 5.5). The cells are the same with and
  without. `Part::Mark` lays one in an app's own widget, `BarButton::sign` in a menu bar.

## Left out for now

Inline mode (InlineTerminal, InlineSequences, IInlineHost), Windows (WindowsTerminal,
WindowsInput), hot reload. The renderer keeps `relative_rows` so inline mode can be added.
