# The whole package, side by side

| column | hyq | program | how it draws |
|---|---|---|---|
| A | the installed one (a copy, folders of its own) | C# QxTui, native | escape codes |
| B | hyq's local main | the Rust port | Zemes |
| C | the installed one | the Rust port | escape codes |

A→C is what the port brings, C→B what Zemes and the new hyq bring.

The programs are `parity/whole` and `crates/qxtui/examples/whole.rs`: the same scenes from the
same generators. Every run is a hyq of its own in a headless KWin, one pane filling the window.

## Scenes

| scene | input | timed until |
|---|---|---|
| keys | a key while a mark crosses the header | its echo in the footer |
| scroll | a key that scrolls a screen of code by one line | the first line number has changed |
| burst | a key; the program then posts 200,000 lines to itself | the end is shown |
| hover | the pointer to another row of a list of 200 | that row is lit |
| popup | open a pop-up; drag it by its title | first change; its edge has moved |
| picture | a 640×360 video in 80×22 cells, and a key | the key's echo |
| still | nothing for 5 s | (processor time and memory only) |

## The table

One block per card, rate, size and scene; columns A, B, C; lines: key to screen (middle, 95 %),
pictures a second and refreshes missed (keys, picture), processor time of program and of hyq
(server and window), their memory, start to first screen, and how much of the first screen
differs from A's.

One round's keys row can turn the order around (the program's clock against the screen's
refresh), so keys and picture get three rounds in the full run.

Sizes 200×60 and 600×180 (the benchmarks' largest), 60 and 144 Hz, NVIDIA and AMD: 168 runs,
about half an hour alone on the machine. Columns go A B C in one round and C B A in the next; other
scenes get more rounds only where the first leaves the order in doubt. Both programs use the C#
library's theme.

    scripts/whole.sh
    timing.sh scripts/whole/run.py --installed COPY --main HYQ-MAIN --out DIR \
        --sizes 200x60,600x180 --hz 60,144 --cards nvidia,amd --samples 40
    ... the same with --scenes keys,picture --rounds 2

## What the numbers are and are not

- "To screen" ends when the compositor shows it (its picture is read every 1–2 ms), not when a
  monitor lights up. The same for all columns.
- Not the same pixels everywhere: behind a pop-up the C# covers the screen in flat grey where the
  port dims it (an agreed divergence), and B draws the graphical look.
- The picture: each library takes its own best way. The C# program sends deflated text by
  kitty's protocol; the port picks files or shared memory. So this scene's processor time is
  mostly that choice.
- Processor time and memory leave out KWin and the card's own memory.
