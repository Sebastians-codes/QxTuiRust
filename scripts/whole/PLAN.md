# The whole package, side by side

The same scenes from the C# QxTui and from the Rust port, in four terminals, against the hyq in
use until now.

| column | terminal | program | Zemes |
|---|---|---|---|
| old | hyq until now (a copy) | C# | no |
| hc, hr | hyq, local main | C#, Rust | no |
| hz | hyq, local main | Rust | yes |
| gc, gr | ghostty | C#, Rust | no |
| fc, fr | foot | C#, Rust | no |
| ac, ar | alacritty | C#, Rust | no |
| ho, hp | hyq, local main | Rust in its own look; pop-up only | no, yes |

old → hc is what the new hyq brings, hc → hr what the port brings, hr → hz what Zemes brings.

The programs are `parity/whole` and `crates/qxtui/examples/whole.rs`: the same scenes from the
same generators. In hr the Rust program is told to take nothing over shared memory (`escapes`);
everywhere else it runs as an app would and finds out for itself. The Rust program draws with the
port's original look (`OverlaySettings::original_look`), as the parity scripts do: behind the pop-up
flat grey, as the C#, and nothing glides. With that the pop-up is in the text look also in hz, so
popup and drag don't show Zemes' graphical look. ho and hp (rows `Rust (as you use it)`) are the
port's own look: the page faded and live, which is more work and another picture. A run fails if Zemes is on where
it shouldn't be, or off where it should be on.

## The same for all

Every run is a headless KWin of its own with one window filling it, at 144 Hz, and folders of its
own: no user settings, no open windows. The font is FiraCode Nerd Font Mono at 18 px (13.5 pt),
the colours those of VeryVague as hyq gives them to its panes (`theme_terminal = on`). The output
is as large as the grid needs in the terminal's own cell (the width rounded up to eights, which
KWin's own modes need), and a run fails if the output isn't at 144 Hz or the program saw another
grid. Each terminal keeps its defaults otherwise; hyq also has no bar, borders, gaps or
padding (one pane), and no opacity or blur. `cells.json` has each terminal's cell in pixels.

A run fails if a terminal that draws on the card (all but foot) was not seen on the card the run
is for.

## Scenes

| scene | input | timed until |
|---|---|---|
| keys | a key while a mark crosses the header | its echo in the footer |
| scroll | a key that scrolls a screen of code by one line | the first line number has changed |
| burst | a key; the program then posts 200,000 lines to itself | the end is shown |
| hover | the pointer to another row of a list of 200 | that row is lit |
| popup | open a pop-up; drag it by its title (row `drag`) | first change; its edge has moved |
| picture | a 640×360 video in 80×22 cells, and a key | the key's echo |
| still | nothing for 5 s | (processor time and memory only) |
| log | a key; a plain program then prints a log of 200,000 lines | the bar after it is shown |

log has no QxTui in it, so it runs once in each terminal (program `plain`). picture runs in hyq and
ghostty; foot and alacritty take no pictures by kitty's protocol, the only one both libraries
send, so their rows say `can't`. A picture run fails if no picture is on the screen.

Start to first screen is one sample a run, from the moment the program is started inside a terminal
already open, so the `start` rows pool a column's scenes (log apart). The terminal's own start is
not timed.

## Running it

    scripts/whole.sh                                     # builds both programs
    cargo build --release --locked (in hyq's repository, at local main)
    timing.sh scripts/whole/run.py --installed COPY --main HYQ-MAIN --out DIR --samples 2
    timing.sh scripts/whole/full.sh COPY HYQ-MAIN HYQ-MAIN-COMMIT DIR

`full.sh` runs, in this order, NVIDIA at 200×60 (everything), NVIDIA at 600×180 (without old) and AMD
at 200×60 (keys, scroll, hover, popup and picture, without old), 20 samples a run: three rounds, each
in an order shuffled anew, then on NVIDIA up to three more (120 samples in all) of only those scenes and
columns where two columns are between 3 % and 25 % apart and the difference is not yet larger than
both columns' `+-` joined. `+-` is twice the standard error of the runs' middles; unlike low-to-high
it gets smaller with more rounds.

A run is noted as disturbed and repeated, up to three tries, if a disk had a request in flight for
over 35 % of it (idle beside the agents' own writes it is 6 to 14 %, beside a writer over 90 %), or
if its own KWin, terminal and program all stood still for memory for over 10 % (their cgroup's
`memory.pressure`; `run.py` starts itself again in a systemd user scope for that). The disk's busy
time and the pages swapped are in `results.jsonl`. Not `io.pressure`: the kernel counts a thread
asleep in io_uring as waiting for I/O, so ghostty's runs read 30 to 50 % on an idle disk.

`touch DIR/stop` lets the run going on finish and stops; a TERM or Ctrl+C stops at once; both end
with 3. Started again with the same DIR it leaves out what `results.jsonl` already has and repeats
what failed. DIR must be short (a run's folder has at most 82 characters).

In DIR: `results.jsonl` (every run), `table.txt`, `summary.csv`, `versions.txt`, and under `r/`
each run's folder with its pictures (`first.png`, `popup.png`, `dragged.png`, `last.png`).

## What the numbers are and are not

- "To KWin" ends when the compositor's own picture has the change (read every 1-2 ms). That is
  earlier than the refresh that shows it: by up to one refresh period, more on a monitor. The
  same for all columns. "without %" counts the same pictures: stretches of a refresh period in
  which KWin got no new one, not refreshes a monitor was seen to miss.
- Not the same pixels everywhere: the cells' height differs a little between terminals; behind a
  scenes other than the pop-up the port may look different with Zemes (rounded corners, pixel text).
- The picture: each library takes its own best way. The C# program sends deflated text by
  kitty's protocol; the port picks files or shared memory. So this scene's processor time is
  mostly that choice.
- burst posts 200,000 messages inside the program, of which the screen shows the end: it is the
  library's inbox and drawing, and hardly any output through the terminal.
- The C#'s burst takes about a second from the first time its library loses a wake-up (it empties
  its wake pipe after clearing the flag; the port does it in the other order). The library in use
  does this, so it is left in.
- Processor time and memory leave out KWin and the card's own memory.

Whole runs can come out slow (in the first trials scroll took about 6 ms in most runs and about 16
in others, in every column, with KWin itself then taking twice the processor time; cause unknown).
So a difference counts only where it is larger than both rows' `+-` joined.
