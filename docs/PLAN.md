# The plan

For the overseer. AGENTS.md has the rules, PORTING.md the map of modules. The user's goals, in
their words: port QxTui, "really strong parity tests", and performance gained "everywhere we
can". They tuned the C# version hard, so expect some scenes to be close: say so when they are.
Afterwards xidian (26k lines of C#) and Edi (61k, without its MCP layer) are rebuilt on this.

Done: geometry, colours, the 16-byte cell, the parity harness (oracle, scripts, one example).

## First wave: three tracks that don't touch each other

**T1, worker1: cells to bytes.** render/{width,buffer,damage,writer,renderer,image,caret}, a
Rust port of the test emulator (tests' TerminalScreen.cs) under `testing`, and `make perf` with
the render scenes. The hard one; most of the speed is won or lost here. Do the buffer with its
parity test first and hand that in on its own, others need it. Notes below.

**T2, worker2: layout and time.** layout (LayoutNode, Placement; from Dsl only what is still
useful in Rust), signal, anim. Layout parity: random trees, random constraints, every rect, and
RectChanged after a second pass at another size. Then **T4**: text, wrap, frame, and the small
painters (key hints, status line, half blocks, sparkline, bar, ring history), which need T1's buffer.

**T3, worker3: input and terminal facts.** terminal/{keys,mouse,caps,sequences}. Key parity:
random byte streams, whole and cut at every place, with the clock passed in; the C# fuzz tests
show the ground. Then **T5**: text/{syntax,markdown,diff,fuzzy}, the biggest piece by lines.
Syntax also gets benchmark scenes: long files, one edited line.

**T6, whoever is free:** core/theme, theme files.

## Notes on T1

Read Renderer.cs whole before writing: nearly every odd branch has a comment naming the terminal
or the bug it is there for. All of them stay.

- **Cells differ in memory.** C# keeps a UTF-16 char, with an emoji's low surrogate in the pad
  cell beside it (or in `Low` when it is one column wide). Ours holds the whole character, and a
  pad holds nothing. So `EndsWide` is just "width is 2", and what C# asks of a high surrogate
  (`Plain`, `MeasuresOddly`) is asked of any character past U+FFFF.
- **A likely mismatch from that:** 😀 to 😁 changes only the pad cell in C# (same high half) and
  only the first cell here. The damage run starts one column apart, so neighbouring runs can
  merge differently. Match it if that is cheap; otherwise bring it to the overseer with a script
  that shows it, and check those frames through the emulator instead.
- **Width tables:** generate the combining marks (Mn, Me) from the oracle, so both sides have
  the same Unicode version. The `width` module already answers whole ranges.
- **Ideas to measure once parity holds,** each kept only if `make perf` shows it: comparing cells
  as u128 or several at a time; one growing `Vec<u8>` reserved for the worst case of a row, so
  digits and SGR go in without a check per byte; precomputed SGR digits as in C#; a pool of
  threads kept for the bands of big frames, instead of starting them per frame. With bands, the
  bytes must stay the same as C#'s for the same number of cores.
- **Scenes:** idle, one changing cell, 500 particles, a page of text scrolling, code-like text
  with many colours, a full-screen truecolor plasma, a resize repaint. At 200x60 and 600x180.

## Second wave: the app and widgets

Needs a design before any code, and the user's yes to it, since both apps will be written against
it. The proposal to start from: the app owns every widget in one arena and hands out typed ids;
parents hold their children's ids; a widget gets a context (theme, focus, clock, ways to repaint,
send, start work) for as long as a call lasts and never keeps it; what a widget wants to say goes
out as a message to the app's one update function. C# events, `Func` hooks into the parent and
`App?.Something` from inside a widget all become one of those. Try it on a list, a text field and
a modal with a demo, before the rest.

The parity of this wave is whole screens: the same widget tree, the same keys, mouse and clock on
both sides, compared as cells and as bytes.
