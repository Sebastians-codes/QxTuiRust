# What is ported

C# paths are under `parity/.ref/src/QxTui` after `make oracle`; tests under
`~/source/projects/QxTUI/tests/QxTui.Tests`. States: —, wip, done.

## 1. Pure parts

| C# | Rust | parity | state |
|---|---|---|---|
| Core/Color | color | color | done (no C# unit tests for it) |
| Layout/Primitives | geom | — | done (plain data) |
| Render/Cell | render/cell | through render | done |
| Render/CellBuffer, RenderClip, UnicodeWidth, Text, TextWrap, Box | render/{buffer,width,text,wrap,frame} | width, buffer, text | wip: buffer and width done |
| Render/Renderer, SpanWriter, DamageRect, KittyPlaceholder, Caret | render/{renderer,writer,damage,image,caret} | render | — |
| Layout/LayoutNode, Placement, Dsl | layout | layout | — |
| Animation/*, Reactive/Signal, Core/SmoothedSampler | anim, signal | anim | — |
| Terminal/KeyParser, MouseEvent, CprSniffer | terminal/{keys,mouse} | keys | — |
| Terminal/TerminalCaps, TerminalSequences | terminal/{caps,sequences} | caps | — |
| Render/Syntax, SyntaxLines | text/syntax | syntax | — |
| Render/Markdown, LineDiff, Core/Fuzzy | text/{markdown,diff,fuzzy} | text tools | — |
| Core/Theme, ThemeFile | core/theme | theme | — |
| Render/KeyHints, StatusLine, HalfBlockSurface, Sparkline, Bar, RingHistory | render/… | painters | — |

## 2. The app (after 1's renderer, layout and keys)

Terminal/{ITerminal, PosixTerminal, FramePresenter, StreamTerminal}, Render/FramePacer,
Core/{App, AppHost, CoreScheduler, Widget, Canvas, KeyboardState, DragDrop, menus, tooltips,
Clipboard, FileWatcher, DesktopNotify}, Testing/Bench. How widgets are owned and talk to the app
is designed before this starts.

## 3. Widgets (after 2)

First those xidian and Edi use, then the rest.

## Left out for now

Inline mode (InlineTerminal, InlineSequences, IInlineHost), Windows (WindowsTerminal,
WindowsInput), hot reload. The renderer keeps `relative_rows` so inline mode can be added.
