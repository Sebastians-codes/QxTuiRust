# QxTuiRust: rules for working here

A terminal UI framework, begun as a port of the C# QxTui (`~/source/projects/QxTUI`). xidian and
Edi will be rebuilt on it. PORTING.md says what came over, docs/DIVERGENCES.md where it answers
differently on purpose. It goes its own way now: nothing is compared with the original any more.

Two promises:

1. **The same behaviour tomorrow.** What an app built on it relies on is pinned by a test, and
   changes only on purpose.
2. **Fast, and never slower.** No benchmark scene gets slower by a change, and a steady frame
   allocates nothing (`crates/qxtui/tests/alloc.rs`).

Only read the C# repository: never build in it, never change it. Ignore QxTuiZig.

## Layers

    geom, color   shared values
    render        cells, buffer, diff, bytes. Knows nothing of layout, widgets, terminals
    layout        a tree and constraints in, rects out. No I/O, no global state
    signal, anim  values that change, and the one clock that changes them
    text          syntax, markdown, fuzzy: strings in, spans out
    terminal      keys, mouse, tty, the writer thread. No framework logic
    core          app, widgets, themes: uses all of the above
    widgets       uses core

Nothing depends upward or sideways except on geom and color.

## Tests

- A module is done when its code and its unit tests are in.
- Random input is seeded: many short scenarios over the whole input space, weighted to the edges
  (off screen, zero sizes, wide characters cut in half, resizes between frames), in under ten
  seconds.
- **Show that the test can fail**: break the code in three places that matter, see each caught,
  say in your report which. A break nobody notices means the test misses that ground.

## Speed

- The scenes are in `crates/bench/src/scenes/`. `make perf` prints each one's times, what it wrote
  and what it allocated in a frame.
- Measure before and after a change. The same bytes and hash say that both did the same work;
  slower on any scene is a failure, not a note. No speed claims without the numbers.
- Keep an improvement only when `make perf` shows it.
- Never run `make perf` while others build or test: ask the overseer for a quiet moment.

## Rust

- Edition 2024, no warnings, `make check` green. rustfmt decides the layout.
- Write Rust, not C# in Rust: owned data, enums, slices, iterators. No `Rc<RefCell<…>>` webs, no
  traits with one implementor, no builder where a struct literal does.
- UTF-8 throughout. Where the C# counts UTF-16 units, count what the caller needs (bytes,
  chars or columns) and say which.
- Coordinates are `i32`, as in C#: rects may lie off screen. Arithmetic that C# lets wrap must
  not panic here.
- `unsafe` only where a measurement shows it pays or the system needs it, in as few lines as
  possible, with a `// SAFETY:` comment.
- Dependencies: `rustix` for the terminal, `libc` for signals only. Any other needs the
  overseer's yes.
- Comments say why, never what, and never tell the port's history ("in C# this was…").
- Tests never touch a real terminal, clock, home folder or config.
