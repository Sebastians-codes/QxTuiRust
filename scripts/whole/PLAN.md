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
| log | a key; a plain program then prints a log of 200,000 lines | the bar after it is shown |

log is output through hyq, with no QxTui in it, so it has columns A and B only: C runs in the
same hyq as A.

## The table

One block per card, rate, size and scene; columns A, B, C; lines: input to KWin (middle, 95 % from
20 samples on, largest, and the lowest and highest of the runs' own middles), new pictures a second and refresh periods with none (keys, picture),
processor time of program and of hyq (server and window; a second, in burst and log by the one), their memory, and how much of the first
screen differs from A's. Start to first screen is one sample a run, so it has a block of its own
for each card, rate and size, pooled over the scenes.

One run can turn the order of columns around (the program's clock against the screen's refresh),
and the spread inside a run does not show it, so every scene gets three rounds, A B C, C B A and
A B C. Sizes 200×60 and 600×180 (the benchmarks' largest), 60 and 144 Hz, NVIDIA and AMD: 504
runs, and 48 of log. Both programs use the C# library's theme.

Whole runs can come out slow: scroll's middle is about 6 ms in most runs and about 16 in others,
in every column, and in those KWin itself takes about twice the processor time. The cause is not
known. So a difference counts only where the columns' ranges of run middles lie apart.

A run of column B, log apart, fails unless its program shares a screen with hyq (Zemes), and a run of A or C
fails if it does.

    scripts/whole.sh
    timing.sh scripts/whole/run.py --installed COPY --main HYQ-MAIN --out DIR \
        --sizes 200x60,600x180 --hz 60,144 --cards nvidia,amd --samples 40 --rounds 3

## What the numbers are and are not

- "To KWin" ends when the compositor's own picture has the change (read every 1-2 ms). That is
  earlier than the refresh that shows it: by up to one refresh period, more on a monitor. The
  same for all columns. "Periods with none" counts the same pictures: stretches of a refresh
  period in which KWin got no new one, not refreshes a monitor was seen to miss.
- Not the same pixels everywhere: behind a pop-up the C# covers the screen in flat grey where the
  port dims it (an agreed divergence), and B draws the graphical look.
- The picture: each library takes its own best way. The C# program sends deflated text by
  kitty's protocol; the port picks files or shared memory. So this scene's processor time is
  mostly that choice.
- burst posts 200,000 messages inside the program, of which the screen shows the end: it is the
  library's inbox and drawing, and hardly any output through hyq.
- A's burst takes about a second from the first time its library loses a wake-up (it empties its
  wake pipe after clearing the flag; the port does it in the other order). The library in use
  does this, so it is left in.
- Processor time and memory leave out KWin and the card's own memory.
