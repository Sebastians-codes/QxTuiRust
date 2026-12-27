# QxTuiRust: rules for working here

A Rust port of the C# QxTui (`~/source/projects/QxTUI`, pinned at the commit in
`parity/REFERENCE`). xidian and Edi will be rebuilt on it. PORTING.md says what is ported.

Two promises, both checked by machine:

1. **The same behaviour.** Given the same script, the port answers byte for byte what the C#
   original answers.
2. **Faster everywhere.** On every benchmark scene the port is at least as fast as the C#
   version built native (AOT), and allocates nothing per frame where C# allocates nothing.

Only read the C# repository: never build in it, never change it. `make oracle` exports the
pinned commit into `parity/.ref`; read the source there. Ignore QxTuiZig.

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

## Parity

- A module is done when its code, the C# tests for it (ported as Rust unit tests, same cases)
  and its parity test are in. Parity tests are additional; they don't replace the ported tests.
- To add a module: `parity/oracle/<Name>.cs` (a handler reading a `Script`, answering a
  `Reply`), one line in the table in `parity/oracle/Program.cs`, and
  `crates/parity/tests/<name>.rs` with the same script run by the port. `color.rs` is the example.
- Scripts are random but seeded: many short scenarios over the whole input space, weighted to
  the edges (off screen, zero sizes, wide characters cut in half, resizes between frames). Aim
  for thousands of scenarios and a test under ten seconds.
- **Show that the test can fail**: break the port in three places that matter, see each caught,
  say in your report which. A break nobody notices means the scripts miss that ground.
- A mismatch is a bug in the port until proven otherwise. When the C# is what is wrong, or can't
  be matched (lone surrogates), don't soften the test on your own: put it to the overseer. What
  is agreed goes in `parity/DIVERGENCES.md`, with the reason and the test that pins it.

## Speed

- Scenes live twice, the same: `parity/oracle/Bench.cs` (and files beside it) and
  `crates/parity/src/bench/`. Both hash their output; a scene counts only when the hashes agree.
- `make perf` (made in T1) runs both and prints C#, Rust and the ratio per scene. Slower than C# on any scene
  is a failure, not a note.
- Port first, with the C# version's own shortcuts (its comments say what each one bought), then
  measure, then improve. Keep an improvement only when `make perf` shows it. No speed claims
  without the numbers.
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
