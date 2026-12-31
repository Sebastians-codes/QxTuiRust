# Pictures and frames

How an app built on QxTui shows a picture, a video or a game in any terminal, and the reasons behind
a faster way that hyq gets first and any other terminal can have too. Its messages are in a document
of their own, [PICTURE-PROTOCOL.md](PICTURE-PROTOCOL.md); T and P numbers here are rules there.

Built are the interface with its ways but sixel (§2, §3), shared buffers in memory and on the card with
`Next` and `Hidden` (§4 to §6), the screen as cells (§7), and the test client: all of §10 but step 6.
Sixel is design. Each claim says
where it comes from: **measured** (§1), **tried** (the trial of §1.3), **read** in code or a
specification, or **guess**.

In short:

- An app hands over a picture or a frame and never sees how it travels (§2). Placement stays the
  placeholder cells of `render/image.rs`, so scrolling, clipping and overlays keep working.
- **An app works the same in every terminal.** A fast way is used only after the terminal has said
  it has it, and is left again without the app noticing (§3).
- **The terminal makes every buffer and hands it out; it never takes one from a program** (§4). The
  program draws into it, says "frame n is ready", and gets it back when the terminal is done. A bad
  buffer can't take the terminal down because no program can give it one.
- The same few messages serve every stage: memory a program writes with the CPU (§5), memory its
  graphics card draws into (§6), and the screen's own cells (§7), which is how QxTui draws every
  frame in a terminal that has it. hyq's loop never touches a pixel, or even sees a frame go by.

## 1. Today

Ryzen 7 7840HS, RTX 4070 Laptop (driver 620.85), Radeon 780M (Mesa 26.3). hyq's own build with time
marks, its window in a headless desktop of 60 Hz, two panes: one shows the frames, the other asks
the terminal a question over and over and times the answers. One run at a time, no other load.

### 1.1 One frame, step by step

1920x1080, 60 a second, kitty through shared memory, as QxEngine sends it (milliseconds, half of the
frames take less):

| Step | Where | NVIDIA | AMD |
|---|---|---|---|
| read back from the program's card, and map | the card | 1.2 | 0.2 |
| copy into `/dev/shm` | program | 0.4 | 0.6 |
| read the file | **server, session's loop** | 0.7 | 1.0 |
| RGB to RGBA | **loop** | 1.5 | 1.6 |
| clone | **loop** | 0.5 | 0.8 |
| encode for the window | **loop** | 1.3 | 1.2 |
| through the socket | server's writer, window's reader | 2.7 | 2.2 |
| decode | window's reader | 0.8 | 0.4 |
| wait for the next repaint | | 14.7 | 6.0 |
| clone and swap to BGRA | **window's UI thread** | 1.7 | 1.5 |
| copy for the atlas | **UI thread** | 0.8 | 0.5 |
| make a texture, upload | **UI thread** | 3.4 | 1.0 |
| submit | **UI thread** | 0.4 | 0.4 |
| **frame in memory to submitted, without the wait** | | **14.5** | **11.1** |

(NVIDIA and AMD: the window's card; in the first row the program's.) That is 11 copies by the CPU
and 2 by the card. The wait depends on when in the window's step a frame arrives. QxEngine reads
back one frame late, which adds a whole frame.

### 1.2 What it holds

| Frames sent | Shown a second | Frame to submitted, ms | CPU of server + window, ms/s | Another pane waits: 95 % / longest, ms |
|---|---|---|---|---|
| none | | | 55 | 0.25 / 0.5 |
| 960x540, 60/s | 60 | 9.5 | 348 | 0.3 / 2.2 |
| 1080p, 30/s | 30 | 28.5 | 481 | 3.1 / 5.2 |
| 1080p, 60/s | 60 | 29.2 | 1020 | 4.0 / 8.6 |
| 1080p, 60/s, RGBA instead of RGB | 49 | 12.4 | 772 | 2.4 / 3.9 |
| 1080p, 240/s | 60 (127 reach the window) | 27.4 | 2492 | 7.4 / 11.5 |
| 4K, 60/s | 21 | 124 | 2778 | 47 / 108 |
| 960x540, 60/s, compressed | 51 | 30 | 1339 | 9.9 / 12.8 |
| 1080p, as many as go, compressed | 15.5 | 119 | 1362 | 43 / 46 |
| AMD window: 1080p, 60/s | 60 | 17.1 | 744 | 4.7 / 5.7 |
| AMD window: 1080p, 240/s | 60 (135) | 26.0 | 2403 | 5.7 / 9.3 |
| AMD window: 4K, 60/s | 21 | 96 | 2605 | 57 / 117 |

- **A 1080p video makes the session's other panes wait** up to 9 ms for every frame through shared
  memory and up to 46 ms compressed, as QxCord sends it; 4K up to 117 ms. The loop that reads and
  converts the pixels is the one that takes the keys.
- A 1080p frame costs 16 ms of CPU in hyq alone.
- Compressed, the program is as busy as hyq: 29 ms to compress a 1080p frame, 6 to encode, and 29
  until the terminal has taken the text.
- Shown is capped by the 60 Hz of this desktop.

### 1.3 The trial: a picture shared on the card

Two processes, one with plain Vulkan as the program, one with wgpu 31 set up the way hyq does it,
every pixel compared.

**The window makes the buffers, the program draws into them**: no pixel wrong on any pair of cards.

| Program → window | Buffer | Window draws it, 1080p / 4K, ms |
|---|---|---|
| NVIDIA → NVIDIA | the card's memory, tiled | 0.28 / 0.55 |
| AMD → AMD | the card's memory, tiled | 0.39 / 1.30 |
| AMD → NVIDIA | main memory, plain rows | 1.10 / 4.38 |
| NVIDIA → AMD | main memory, plain rows | 0.45 / 1.15 |

- These times are with buffers the program made. With the window's own they are the same: 0.32 ms
  against 0.33 over 600 frames at 1080p, NVIDIA to NVIDIA (a second person's run).
- 120 frames a second, NVIDIA to NVIDIA: 1.1 to 1.3 ms from the program's submit to drawn by the
  window over 600 frames, 2.9 to 3.2 over 3400 while other programs were busy. Both sides' work on
  the card is in that.
- A ring of three takes 0.1 to 7.5 ms to make and 0.1 to 7.3 ms to take, at 1080p.
- The program can also map the window's buffer and write it with the CPU: a 1080p frame in 1.0 to
  1.8 ms on AMD, 2.3 on NVIDIA in cached memory (22 in uncached). The card reads it where it lies.
- Against the rule of §4.3, with the window handing out the NVIDIA card's own memory to an AMD
  program: the *program* lost its device; the window went on.

## 2. What an app sees

```rust
let cover = cx.ui.picture(Still::png(bytes));            // or Still::pixels(size, format, bytes)
let (screen, mut frames) = cx.ui.video(size, Format::Bgrx);
canvas.picture(rect, cover.id(), clip, bg);              // in paint: the picture's cells
let can = cx.ui.pictures_can();          // colours (Full | Blocks | None), a video's size and rate
```

`Picture` is a handle: dropping it takes the picture off the terminal. The library keeps a still's
bytes and sends them again when the terminal has forgotten them, so `GraphicsReset` is no app's
business any more. A widget still returns `graphics()` from `watch` (docs/APP.md), for the size of a
cell and for drawing something else where pictures would only be blocks of colour.

**A picture that takes the place of something** (another picture, a sign, a coarser version) comes by
`picture_then`. Its cells are blank until the terminal has its pixels, so an app that paints it at once
shows a gap. `then` makes a message of it when painting it shows it, and what was there stays until then:

```rust
cx.ui.picture_then(still, cells, Msg::Cover);   // update: self.cover = Some(cover), and paint again
```

`cells` is how many it is going to cover: the terminal has to know that too before it can show it.

A widget's own comes to its `received` the same way (`cx.ui.picture_then(still, cells, |own| Box::new(own))`
from the widget), or goes with the widget. A terminal that says nothing is given five seconds. There is
no cancelling: an app that no longer wants the picture drops it when it comes. The image of a picture
that was dropped stays in the terminal for another 100 ms, since the frame that paints over its cells
may arrive after the word that deletes it.

**Below a layer that dims** (a question over the page) every picture stays, at half its strength, and a
video goes on. Its cells are made faint like the text around them. A terminal with the feature `FAINT`
(docs/PICTURE-PROTOCOL.md, section 6) shows them so by itself; to any other the library sends the
picture again with half its alpha, and as it was once the layer has gone. A terminal has one image
for each picture, so one that the layer shows too stays bright in both places.

`Frames` is `Send`: the decoder's or renderer's thread owns it, and the loop has no part in a frame.

```rust
impl Frames {
    fn size(&self) -> Size;               // draw at this size: smaller than asked over a slow way
    fn begin(&mut self) -> Option<Frame>; // None: every buffer is in use; draw later, never block
    fn put(&mut self, pixels: &[u8], stride: usize) -> bool;   // pixels that already lie somewhere
    fn wait(&mut self, limit: Duration) -> Wait;               // Draw | Hidden | Late | Over
    fn shown(&self) -> Option<Shown>;     // which frame was last on screen, when, and the refresh
    fn resize(&mut self, size: Size);     // same picture, same cells; the old frame stays meanwhile
    fn on_card(self, card: Card) -> CardFrames;                // for a program that draws with one
}
impl Frame<'_> {
    fn rows(&mut self) -> Rows<'_>;       // the shared buffer itself, with its stride
    fn age(&self) -> u32;                 // frames since this buffer was drawn; 0: draw all of it
    fn show(self, changed: &[Rect]) -> u64;                    // empty: all of it. The frame's number
}
```

**The latest frame wins.** `show` replaces a frame that was not taken yet; nothing queues. `put`
takes pixels of the size the app asked for, scales them where `size` is smaller, and turns other
pixel orders into the one the terminal takes; false means every buffer is in use. `Rows::whole` is
the buffer in one piece with its stride, for a decoder that writes it itself. `Over` means the app
dropped the picture itself; a terminal that goes away is not the app's concern.

**With a card** a frame lies in one of two places, and the program is told which each time:

```rust
struct Card { device: u64, modifiers: Vec<u64> }           // which card draws, and what it can write
impl CardFrames {                         // size, wait, shown and resize as above
    fn begin(&mut self) -> Option<Target<'_>>;
    fn lost(&self) -> bool;               // the terminal hasn't the last frame any more: draw it again
}
enum Target<'a> {
    Memory(Frame<'a>),                    // read back and write the rows, as without a card
    Card(CardFrame<'a>),
}
impl CardFrame<'_> {
    fn ring(&self) -> &Arc<CardRing>;     // another `id` than last time: take its buffers in anew
    fn buffer(&self) -> usize;            // draw into ring().buffers[this], all of it
    fn show(self, changed: &[Rect]) -> u64;                    // the card is done
    fn show_when(self, done: OwnedFd, changed: &[Rect]) -> u64; // it still draws: this says when
    fn unusable(self);                    // the card can't draw into these: memory from here on
}
struct CardRing {
    id: u32, buffers: Vec<OwnedFd>,
    size: Size, format: Format, stride: u32, offset: u64, modifier: u64,
    window: Option<u64>,                  // the card that shows them, where the terminal says it
}
```

There is no way to have only `Card`: the compiler asks for the other arm, which is the one every
other terminal needs. Pixels can't be written to a `CardFrame`, for it may be memory the CPU can't
reach. A frame a card drew can't be sent again from memory either: after another window has taken the
session over, `lost` is true and `wait` says `Draw`.

| App | Today | With this |
|---|---|---|
| Xidian, QxSpot, QxFiles (previews, thumbnails, PDF) | `Kitty.cs`: PNG once, place, place again on a new size, send again after a reset | `picture` + `canvas.picture`; fitting to cells is one function here |
| QxCord, QxFiles video | decode off thread, compress, base64, a new id on each resize | `video`, `begin`/`show` on the decoder's thread, `resize` |
| QxCord animated pictures | one kitty image per GIF frame | one `video` that only runs while `wait` says `Draw` |
| QxEngine | own ring of files, tiles, no word back from the terminal | `video`; `on_card` in stage two; `wait` paces the game |

Where it lives: the ways are in `terminal` (bytes, sockets, descriptors), the handles and their
keeping in `core`. No new dependency: `rustix` has the calls (features `net` and `mm`), and only the
mapping is `unsafe`.

## 3. The same in every terminal

The rule before all others here: an app works the same in every terminal and only goes without the
faster way.

- **Only after a yes.** The app starts in the ordinary way and changes over when the terminal has
  answered. No answer, SSH, tmux, a refusal: it stays where it is. The terminal's name is never
  looked at for this.
- **Back at any moment.** The connection ends, a ring is refused or withdrawn, a message can't be
  sent: the library takes the next way down for that picture. It still has a still's bytes and,
  mapped, a video's last frame, and sends them again; only a frame that lies on a card must be drawn
  anew, and `wait` says `Draw`. The picture's cells don't change, so nothing moves.
- **Nothing only in hyq.** Every call of §2 works over every way. What a way can't do well it does
  smaller or slower, and `pictures_can` and `Frames::size` say so beforehand. An app may use that to
  show a still instead of a video; it is never told why.

### 3.1 The ways, and how one is chosen

The first that works:

1. **shared buffers on the card**, if the program draws with one;
2. **shared buffers in memory**;
3. **kitty, shared memory**, if the terminal is on this machine: it is asked once to read a small
   file and says whether it could (`a=q`), which also settles SSH;
4. **kitty, compressed text**;
5. **sixel** (§8);
6. **blocks**: two colours a cell with `▀`. The library makes them when a frame is shown, on the
   app's thread. This works wherever text does, so no app needs an answer of its own for terminals
   without pictures, as QxCord has today.

`Ui::allow_pictures(Ways)` can switch one off, as `KittyGraphics` does now.

A PNG goes as it is wherever the terminal reads PNGs itself (3 and 4 come before 2 for it): it is
small, and nobody here has to decode it. The library decodes one only for the ways that need pixels,
and not the interlaced ones, which are shown only by a terminal that reads PNGs.

For kitty through memory the library asks for an answer to each frame, which QxEngine doesn't, so
that it needn't trust eight files to be enough. (That kitty and Ghostty answer `a=f` like other
commands is **read** in the protocol, not tried.) An RGBA frame costs hyq about 15 % less CPU than
an RGB one: 14.5 ms against 17.0. (The totals in §1.2 say a quarter, but fewer RGBA frames were
shown.) What suits kitty and Ghostty is to be measured there.

Over compressed text `Frames::size` is at most 960x540: §1 shows what a 1080p frame costs there. The
terminal scales it up to the same cells, so nothing moves.

### 3.2 The test that proves it

`every_way_shows_the_same`, in `crates/qxtui/src/terminal/pictures/tests.rs`: hundreds of seeded
scripts, each with a terminal that has some of the ways. Videos and stills come, go and change their
size, frames change in parts and are drawn only where the buffer lacks something. At any step the
way may break: no answer at all, a ring refused or taken back, a `Move`, the window closed, a
hang-up, a terminal that stops reading, frames it says it couldn't show, the app suspended, and the
same app going on in another terminal. The shared buffers go over a real socket.

The rule it checks is one: however the script went, in the end the terminal shows the last frame of
every video and every still. Pixels must be equal, where the way carries them all; as blocks, equal
to the same picture in blocks. The terminal in the test also notes every rule the program broke (a
buffer written that wasn't its own, a message out of turn), and there may be none.

What a picture's cells look like is the same over every way but blocks, since all of them are placed
by `render/image.rs`; moving, clipping and covering them are tested there. `core/pictures/tests.rs`
goes the whole way from an app's `canvas.picture` to the terminal.

Two more stand beside it: in hyq its own tests of the part that keeps the buffers, and the test
client of §10, for hyq and for terminals that aren't ours.

## 4. Shared buffers: why they are as they are

### 4.1 A protocol for any terminal

hyq gets it first, but nothing in it is hyq's: no name, no wgpu, no split into server and window. A
terminal in one process never uses `Move`; one with OpenGL makes its buffers with GBM instead of
Vulkan (**guess**: EGL can take them in, NVIDIA's included); one that only wants stage one leaves
out `CARD` and never deals with a graphics card's memory. macOS and Windows would swap what is
attached to a message, not the messages (annex B there; from knowledge, not tried).

**The question** is XTGETTCAP, because a descriptor can't travel through a terminal, an environment
variable is wrong inside tmux, and hyq and several other terminals answer it already (**read** for
hyq). It is a new question for QxTui, asked with the others at the start.

**The name** is Zemes, `zemes` on the wire. Each side has it in one constant. Whether something else
already goes by it has not been looked up.

### 4.2 hyq's parts

```
program ──(pty: cells and placement)──▶ hyq's server ──▶ hyq's window
   ▲                                      │    ▲              ▲
   │                                      │    │              │
   ├──── first connection: Move, Hidden ──┘    └─ hands out ──┤
   └──── one connection for each window: frames ──────────────┘
```

The server takes the first connection, checks the token, and keeps it, on a thread of its own. For
each window that attaches it makes a **fresh pair of sockets**, gives one end to the window and
sends the other to the program with `Move`. (Were the program's own connection handed on, an old
window and a new one would read from the same queue and take each other's messages.) The window gets
its end over a connection it opens to the same socket, since the stream it attaches with carries
bytes only. So:

- the session's loop does nothing per frame: a video can't make another pane wait (§1.2);
- a window that closes or hangs doesn't hang the program up: the first connection stays, and the
  server says `Hidden` there while nobody is attached;
- a new window is a new start, on whatever card it is;
- a pane that ends has its connections shut down by the server.

The window reads on **a thread of its own for pictures**. Its UI thread learns only "picture 7 has a
new frame, repaint", and never copies or converts pixels. That one thread serves all panes, so it
never blocks: not on sending (T8), not on a fence (T22), not on decoding a still (T25).

hyq's server must also learn to keep the placement of a picture whose pixels it never sees (T26).

### 4.3 No program's buffer ever gets into the window

The trial showed why: an NVIDIA buffer in the card's own memory is accepted by AMD's driver without
an error, and the first use loses the whole device, the window with it (**tried**). Checking what
comes in would never be complete, so nothing comes in (T18). The window picks memory, layout and
modifier, and counts what it gives out: 256 MiB a pane (a 4K ring of three is 95 MiB).

The danger moves to the program, which takes the window's buffer into *its* driver. So where the
window is on another card, or doesn't say on which, the program **tries the first ring on a throwaway
device** (P13; `crates/zemes-card` shows how): the trial lost that device and the real one went on
working. That took a second; a good buffer passes in 1 to 2 ms, but NVIDIA's driver takes about
0.08 s to make and end the device when alone on the machine, 0.2 to 0.3 s beside a game, and the
whole program stands still meanwhile. On the window's own card there is as a rule nothing to guard
against, for the driver made these buffers itself: they are taken in at once, and an error there
ends in memory all the same. The exception: two Vulkan drivers can serve one AMD card (radv and
amdvlk) under the same render node, so window and program may each use another. An error still falls
back to memory then, but a lost device would not be caught.

What else could come in from outside, and what stops it:

| | |
|---|---|
| A buffer number, generation or rectangle that isn't true | checked before use: ignored, or the connection ends (T10, T13, T14) |
| Memory made shorter under the window's hands | sealed before it is handed out (T17) |
| A PNG changed while it is decoded | copied first (T25) |
| A sync file that never ends | `poll` on it, never the driver; costs the program its frame (T22) |
| A descriptor that isn't one | only sync files and eventfds are taken, for with a file from some file systems `poll` itself waits; anything else ends the connection |
| A program that is stopped, or never reads | the window never waits to send, and keeps only the latest (T8) |
| `Ready` before the card is done, or drawing after `Ready` | tears this one picture (§6.3) |
| Another program of the user | nothing has a name in the file system, unlike today's files in `/dev/shm`, and it doesn't know the token |
| A program that keeps the whole card busy | **nothing.** That is so today with any game on the same card (§6.3), and hyq's gpui makes itself a new device after a loss (**read**) |

### 4.4 Life and death

| What happens | Then |
|---|---|
| The program dies | The connections hang up. The window keeps the last shown frame while its cells are there (**tried**: it can still be drawn) and lets go of the rest. |
| The window closes, or another takes the session over | `Hidden`, or `Move` to the new one. The library asks for new buffers there, copies the last frame over from the old ones (still mapped) and sends stills again; a program that draws with its card draws once more. |
| hyq's server ends | The pane ends with it, as now. |
| Several windows on one session | hyq attaches one at a time today. With more, the server would send the program to one of them, which shares with the others: the protocol sees one terminal. |
| tmux inside hyq | tmux doesn't pass the question on (**guess**; the library never wraps it, P2), so another way is used. |
| The size changes | The old ring stays and the terminal scales its last frame until the first frame of the new one (T15), so nothing flickers. The library asks for a new ring at once; a size that comes within 100 ms of another first has to rest as long, so a window dragged by its edge costs a ring at the first step and one at the last. The window makes it on the picture thread: on NVIDIA, making and freeing buffers holds up other threads' submits for some milliseconds (known from an earlier project). A frame `put` meanwhile is kept, and shown when the ring is there: what stands still need not be put again. |

### 4.5 What is taken from Wayland and PipeWire

From knowing these protocols, not from reading them again for this.

| Idea | From | Brings | Costs |
|---|---|---|---|
| The viewer names its card and what it can take first | linux-dmabuf feedback | the right buffer at once, the rule of §4.3 | one message |
| The viewer makes the buffers | PipeWire lets either side allocate | no foreign buffer in the window; it counts the memory | a little Vulkan in hyq's gpui (§6.2) |
| Draw when told, nothing when hidden | frame callbacks | no frame drawn for nothing (at 240 a second hyq now throws three of four away, for 2.5 cores); a hidden game costs nothing; a frame begun on time doesn't wait for a repaint, up to 16 ms at 60 Hz | `Next`, `Hidden` |
| Say when it was shown | presentation-time | a video keeps to its sound, a game to its step | a time in `Next`; the exact one needs that protocol in gpui, until then it's the time of the frame callback |
| An explicit "done drawing" | drm-syncobj, sync files | the window never shows half a frame | one descriptor a frame |
| Changed rectangles with the age of a buffer | damage, buffer age | §5: a small change to a big picture uploads only that | bookkeeping in the library |

Left out, because they bring nothing here:

- **Timelines for getting buffers back** (syncobj's release points). They save the program one trip
  through the CPU, which a third buffer hides, and they don't cross from one driver to another as
  sync files do.
- **Queues of frames with times to show them** (fifo, commit-timing). The latest frame wins; a video
  that wants to be on time has `Next`.
- **A Wayland surface of its own for each picture.** It would save the window one draw (0.3 to 1.1
  ms at 1080p), but text over a picture and clipped or scrolled pictures would each need special
  care.

## 5. Stage one: memory the CPU writes

A ring of three buffers, made by the window: sealed `memfd`s in the pixel order the window uploads
(B, G, R, A), rows padded as the card wants them. `begin` gives a free one, already mapped.

Of the eleven copies two are left: the program's write and the window's own into memory the card
reads.

1. The program writes its pixels: the only write there is if it draws into the buffer itself.
2. `Ready` (about 100 bytes).
3. The window's picture thread uploads the changed rectangles into a texture that stays, one per
   picture, and wakes the UI thread. They go through staging buffers of the thread's own that stay
   mapped: with `write_texture` the UI thread's submits wait, up to 6 ms (**measured**).
4. `Free`, at once: the pixels are on their way in the window's own memory.

What hyq's gpui needs: a surface primitive that draws a texture it is given (`PaintSurface` and its
pipeline exist, but do nothing on Linux: **read**), which replaces the atlas for this. Mapping the
ring is `unsafe`, which hyq allows only in `hyq-pty` and in the vendored gpui, so it goes there.

**Changed areas.** Because the ring has several buffers, one of them lacks what changed since it was
last drawn. `age` tells the program how far back that is; `put` works it out by itself. It pays in
this stage: a 1080p desktop where a tenth changes uploads a tenth. In stage two there is no upload
and the rectangles only shorten the repaint.

**The step between the stages.** On both cards the window can also make the buffer as main memory of
its own card, which the program maps and writes and the card reads where it lies (**tried**, all
pixels right). The upload is gone and nothing changes for the program but the time to write: 1.0 to
1.8 ms for a 1080p frame on AMD, 2.3 on NVIDIA, where a copy into other memory takes 0.5. It must be
cached memory on NVIDIA. Taken when stage two is in, since it needs the same code in gpui; `memfd`
stays for cards without it. Handing a `memfd` itself to the card works on NVIDIA and is refused by
AMD (**tried**), so it is no way for both.

## 6. Stage two: memory the program's card draws into

### 6.1 The path of a frame

The program's renderer draws into, or copies into, the buffer it was given and calls `show` once its
card is done (or `show_when` with a sync file before that). The frame is then the newest, and the
next repaint samples it. When that repaint's work on the card is finished, the buffer before it is
`Free`.

Reading back, packing, both copies through memory and the upload are gone. What remains is one draw
of the window.

| Program's card → window's card | Buffer | State |
|---|---|---|
| NVIDIA → NVIDIA, AMD → AMD | in the card's memory, tiled | **tried**, all pixels right |
| AMD → NVIDIA, NVIDIA → AMD | in main memory, plain rows | **tried**, all pixels right |

**Two cards.** A window on NVIDIA fetches an AMD program's frame over the bus each time it repaints:
1.1 ms at 1080p, 4.4 at 4K. Copying it once into a texture of its own and drawing that takes 1.2 and
4.6, and each further repaint only 0.3 and 0.6. So a card with memory of its own copies once a frame
and gives the buffer back at once. An integrated card draws from where it lies (0.45 against 0.69
ms): its memory is the same.

### 6.2 What each side needs

- **hyq's gpui** (wgpu 31): wgpu turns on the needed extensions by itself (**tried**: hyq's way of
  making its device is enough). It has no call to make a buffer for others, so `gpui_wgpu` makes the
  image with raw Vulkan on wgpu's device and hands it to wgpu as a texture (**tried**, about 100
  lines). Errors there are plain return values, so a card without room means `Refused`. All `unsafe`
  stays in the vendored gpui. wgpu doesn't record the change of owner that Vulkan asks for around
  foreign use; it is recorded by hand, as the trial does. (Leaving it out gave right pixels too on
  all three pairs; the specification still asks for it.)
- **QxTui**: nothing beyond the messages; it has no graphics code. `CardRing` only passes
  descriptors and numbers on. What a program has to do with them is in `crates/zemes-card`, about 800
  lines with plain Vulkan: the example to copy from, and the program the tests and timings run.
- **A program with wgpu 31 or Vulkan** can take those as they are. **QxEngine can't yet**: the wgpu
  library it uses (Silk.NET 2.23) has no way to a texture's Vulkan side (**read**). It needs a newer
  one or a small Rust helper; until then it uses stage one, where only the read-back stays.
- **A video decoder on the card** (VA-API, NVDEC) makes its own surfaces: it copies them into the
  ring on the card.

### 6.3 Synchronisation

The window is told of a frame when the card is done, or with a sync file that says when. The usual
way is the plain one: the program waits for its own fence on a thread and then says `Ready`. It is
not slower to speak of (1.3 ms from submit to drawn, 1.1 with the sync file) and avoids a trap: on
an older driver, NVIDIA's submit call stalled for 10 to 120 ms now and then when it had to make a
sync file (an earlier project's measurement; in 3400 frames here the longest was 3.2 ms). The sync
file is for programs that have one already, such as decoders.

**A `Ready` that comes too early** tears the program's own picture. **Tried** with frames that are
wrong until their last command, 1080p, six frames each ("wrong": five or six of them):

| Program → window | Used at once | After `poll` on the buffer's descriptor (T21) |
|---|---|---|
| AMD → AMD, compute queue | wrong | all right |
| AMD → AMD, graphics queue | all right: the card works through one queue in order | all right |
| AMD → NVIDIA | wrong | all right |
| NVIDIA → NVIDIA | wrong | wrong: the driver always says "done" |
| NVIDIA → AMD | wrong | wrong, for the same reason |

So the window polls each buffer before it uses it. That costs 2 to 7 µs when it is done and catches
the mistake of an AMD program. A program that draws *after* `Ready` does the same to itself, and
`poll` catches it only if the drawing had begun.

**A busy card is another matter, and no protocol helps.** While an AMD program kept the card's one
graphics queue busy for 400 ms, the window waited as long to draw its shared buffer (422 ms) as to
draw only a texture of its own that nobody shares (401 ms); `poll` changed nothing about that. With
the same work in the card's compute queue the window drew in about 1 ms all the while. So it isn't
the buffer that holds the window up, and any program with such frames freezes hyq today. On NVIDIA
it doesn't happen (1.2 to 2.2 ms). Whether a queue of higher priority would help the window on AMD
is in §11.

## 7. Stage three: the screen as cells

**Decided by the user:** in a terminal that has it, this is how QxTui draws every frame, not only one
full of colour. Escape codes stay for all other terminals, with the same screen.

A program's whole screen lies in the ring as cells, and it says which runs of them changed. The window
gives just those to its card, which draws them from a store of letters. Nothing is written as escape
codes, sent through the pty, parsed, compared again or laid out again. The messages are annex A of the
protocol. **Tried** in a program of its own, not in hyq: the library's own frames, and a window with
this drawing and nothing else. Every picture was the same, pixel by pixel, as the same screen drawn
whole.

From the program's finished paint to handed to the card, in milliseconds, half of the frames take less
(hyq as in §1, with its faster window; the trial with what hyq's window adds, 0.67 on NVIDIA and 0.58
on AMD):

| today → shared cells | 320x90, NVIDIA | 320x90, AMD | 600x180, NVIDIA | 600x180, AMD | 1920x540, NVIDIA | 1920x540, AMD |
|---|---|---|---|---|---|---|
| one changed cell | 1.22 → 0.90 | 1.12 → 0.96 | 1.66 → 0.90 | 1.83 → 0.89 | 7.21 → 0.90 | 7.04 → 0.85 |
| a full page scrolled | 1.97 → 0.96 | 2.13 → 1.02 | 3.40 → 1.12 | 3.68 → 1.22 | 19.5 → 3.00 | 19.9 → 2.34 |
| a new page of code | 3.99 → 0.99 | 3.47 → 1.03 | 8.59 → 1.21 | 8.04 → 1.29 | 79.9 → 3.49 | 68.6 → 3.28 |
| a new page of Chinese | 2.47 → 0.96 | 2.50 → 1.01 | 5.45 → 1.15 | 5.72 → 1.20 | 42.4 → 3.59 | 43.2 → 2.70 |
| a picture in half blocks | 5.63 → 0.95 | 5.42 → 1.00 | 16.1 → 1.13 | 16.0 → 1.07 | 150 → 3.58 | 141 → 2.47 |

What the numbers say:

- **Two steps, and each pays alone.** hyq's window paints the whole pane again for each frame: 5.4 of
  the 7.2 ms of one changed cell at 1920x540 on NVIDIA, 57 of the 80 of a page of code. A window that
  keeps the pane's picture on the card and draws only the changed cells into it helps **every**
  program, and needs no protocol. Shared cells then take away the way there, through pty and server:
  23 ms of that page of code, 121 of the 150 of a picture in half blocks.
- One changed cell costs 0.23 to 0.38 ms in the trial, whatever the size. Today it costs more the
  larger the pane is. What hyq's window adds was measured once, with an almost empty pane of 40x10 cells
  in a small window, and is the same number in every column: that it doesn't grow with the window is
  **not measured**.
- **The card itself gains everywhere only on NVIDIA.** On AMD it needs more in 20 of 39 rows: up to a
  fifth more at 1920x540 (Chinese 10.1 → 12.4 ms), and much more at the small sizes (320x90: a scrolled
  page 0.13 → 0.25, Chinese 0.27 → 0.48, particles 0.06 → 0.15; 600x180: 0.50 → 0.81 for the page, 1.04
  → 1.60 for Chinese). The letters are drawn into the kept picture, and that is then drawn to the
  window. With the card's time added on both sides, cells stay ahead in every scene, size and card.
- The program's own part gets cheaper wherever much changes (that page of code: 12 ms to 1.6). For one
  changed cell it costs 10 to 20 µs more.

### 7.1 In hyq

- **The server makes the ring**, and hands copies of its descriptors to the program and to the window.
  So a window may end, and another come, without the program noticing more than a new connection.
- The window's picture thread takes the frames: it copies the changed runs into a staging buffer of its
  own, says `Free`, and draws into the pane's texture. A letter the store on the card doesn't have yet
  is drawn by the UI thread, as today, and the frame waits for it.
- **The UI thread only shows the texture.** GPUI can show its last scene once more without laying out
  or painting anything (`needs_present` without a dirty window; stage two uses it already). In an almost
  empty pane that took 0.2 ms off 0.6 on NVIDIA; on AMD one run gave as much and another next to
  nothing. Of what is left, 0.35 ms are the renderer's, most of it the submit.
- With no window, or a hidden one, the server's picture thread takes the frames, notes the newest and
  frees the others.
- The server's loop reads the ring only when somebody asks: attach, `read_pane`, search, copy,
  screenshots. Whether the screen changed at all, for the sidebar and for agents that wait on a pane,
  it sees by the frame's number.
- A copy that a new frame got into is taken again. The window sends `Free`, not the server, so after
  three times in vain the server asks the window to hold: the window keeps back its next `Free` for this
  pane and answers with that buffer's number, the server copies and tells it to go on. The window frees
  the buffer by itself after 50 ms, so a server that is stuck doesn't hold up the program. This is a
  last resort: a buffer is written again only after a whole further frame went into the other.
  **Not tried.**
- For a pane that has cells the loop reads the pty, then looks at the program's first connection, then
  parses (T34). **Measured** in this order: a program's end, by a signal, by its own fault or with eight
  threads, and a message sent before the text, were all there once the text after it had been read,
  1000 of 1000 each. The same for a program stopped by `SIGSTOP` (T37): when the prompt of bash or zsh
  had been read, the shell was the pty's foreground again, 100 of 100 each, and after `fg` the program
  was before it ran on.

What stage two leaves to build for this: the door takes `Cells`, `Frame` and `Drop` on the first
connection and makes that ring itself; the loop holds a copy of that connection; the picture thread
takes the moves and runs of a frame it passes over; the store of letters and its shader, which hyq's
grid (`shaders_grid.wgsl`) is the start of.

### 7.2 What must be kept

| To keep | How |
|---|---|
| ligatures, fallback fonts, colour letters | the window shapes and draws them once, as today, and keeps them in the store; a run drawn again takes its neighbours along where letters join. **Not tried** |
| wide and combined characters | the right half is a cell of its own; several code points stand in the store of texts. The second **not tried** |
| underlines of every kind and colour | bits in the cell, the colour in the second plane |
| cursor, selection, search marks | drawn over the kept picture, never into it; they are the window's |
| links | the address is a text in the store; an address in plain text is looked for under the pointer, as today |
| pictures between cells | placeholder cells, found among the changed runs |
| scrollback, reflow, lines for the history | only the alternate screen is shared, which has none of them; the rest is printed |
| detach, attach, several windows | §7.1 |
| a program that also writes escape codes | they go to the terminal's own alternate screen, unseen; title, clipboard, modes and questions work as always |
| a program that dies, also in the middle of a frame | the last whole frame is copied into the emulator's grid; the shell goes on from there |
| two sides at one buffer | a buffer belongs to one side at a time; a program that breaks the rule garbles its own screen |
| a program stopped from outside | when the shell is in front again, the last whole frame goes into the emulator's grid and its prompt below; the program's next frame shows the cells again (T37). **Not tried** |
| a new size | new memory each time; the last frame stays, with its buffers, until the first of the new size |
| recorders, `script`, tmux, ssh in between | no cells: the text must pass through |
| every other terminal | escape codes, the same screen |

The library picks the way when a connection has `CELLS`, and leaves it again without the app noticing.
**The test that proves the rule** runs one script through every way, as escape codes, as cells, and
with a change from one to the other in the middle, and asks each time for the same screen:
`every_way_shows_the_same_screen`.

**Text another program prints** onto the same alternate screen, a child's error message say, stays
unseen (annex A.5). In an ordinary terminal it lies on top until the app happens to paint there. So no
app can count on it, and none loses anything. One that wants it seen reads its child's output and
shows it, or leaves the alternate screen for it, as for an editor.

### 7.3 Two buffers

One screen that the program keeps up to date would do, with one copy less. **Tried:** it takes as
long for a small frame and 0.5 to 0.8 ms longer for a large one (1920x540, NVIDIA), because the
changed cells are copied into it before `Ready` and not after. On most frames it saves the program
10 to 25 % of its processor time. But with one, a program that dies while it writes leaves half a
frame behind; with two there is always a whole one. So two. In memory: 12 bytes a cell and buffer,
25 MB at 1920x540 and 0.2 MB at 200x50; the second plane adds 8 bytes, but only for pages somebody
wrote to.

### 7.4 Order

1. hyq's window draws cells on the card into a picture it keeps, and shows it without laying out.
2. The server stops comparing rows it knows to be unchanged. Both help every program.
3. Shared cells, in the library and in hyq.

## 8. Sixel, built last

For foot, Windows Terminal, xterm, Konsole and others with sixel and without kitty pictures. Until it
is built they show half blocks.

**Detected** by `4` in the answer to the device attributes question (`CSI c`), and only used when
the terminal also tells the size of a cell in pixels (`CSI 16 t`); without that a picture can't be
fitted to cells. A terminal with kitty pictures never gets here.

**Colours.** At most 256. Video: a fixed palette of 6x7x6 colours and an ordered pattern to hide the
steps, the same for every frame so that it doesn't flicker; the pattern is plainly visible in dark
areas (**tried** in foot). Stills: a palette from the picture (median cut) and the same pattern.

**Cost.** One thread, a picture with much flat colour (**measured**; foot in a headless desktop,
from the first byte written until it answers the question sent after it):

| Size | Reduce colours | Encode | Text | foot takes it in |
|---|---|---|---|---|
| 480x270 | 0.4 ms | 0.5 ms | 129 KiB | 1.4 ms |
| 960x540 | 1.6 ms | 1.9 ms | 466 KiB | 10.7 ms |
| 1920x1080 | 6.4 ms | 8.9 ms | 1.8 MiB | 31 ms |

Pure noise, the worst case, is five times that: 632 KiB and 2.7 ms to encode at 480x270. Over a
network the text decides: 480x270 at 15 a second is 2 MB/s.

**Without placeholder cells.** Sixel paints pixels at the cursor, and the terminal ties them to the
cells beneath. The app still paints picture cells into the buffer, as for kitty, and the renderer
treats them differently on the way out:

| | How | |
|---|---|---|
| Clipping | the visible rectangle is cut from the picture before it is coded; it always begins at a cell | works |
| Overlay on top | its text, blanks too, replaces the pixels in those cells | works (**tried** in foot; xterm and Windows Terminal: **guess**) |
| New frame under an overlay | a sixel also covers the text it is painted over (**tried**), so the overlay's cells are cut out: the frame goes out as the rectangles around them | works, more text to encode |
| Overlay closes, picture moves or was covered | the diff sees cells become picture cells; the smallest rectangles around them are cut and sent again | works, and costs a piece of picture each time |
| What a picture covered | it leaves cells whose new content is text; writing them clears the pixels, blanks included | works; such cells must always be written, even if the text beneath is the same |
| Scrolling | foot moves the pixels along with its lines (**tried**), but not every terminal may, so the terminal's own scrolling isn't used where a picture is; the picture is sent again in its new place | works, slowly: the whole picture for each step |
| Transparency | the library blends with the cells' background first | works over one colour, not over text |
| Tearing | between the marks of mode 2026 | not in terminals without it (xterm) |
| The last screen row | a sixel that goes past it scrolls the whole screen (**tried** in foot) | a picture is cut to end above it |

**What can't work**: large video. The terminal decodes it as text, mostly on the thread that does
everything else, so frames are dropped until it has answered the last one, and `Frames::size` starts
at 480x270 and grows to 960x540 at most, where the answers come fast enough. Also not: true colours;
several moving pictures at once; a picture shown again after a detach without sending it anew; text
over a picture that still shows between the letters.

## 9. Targets

The bar is kitty through shared memory as measured in §1 on an NVIDIA window; the other columns are
targets, not results.

| | Bar | Stage one | Stage two |
|---|---|---|---|
| Copies by the CPU after the read-back | 11 | 2 | 0, and no read-back |
| Copies by the card | 2 | 2 | 0; 1 from AMD to NVIDIA |
| 1080p: frame done to drawn by the window, without the wait for a repaint | 14.5 ms | ≤ 3 ms | ≤ 1.5 ms; ≤ 3 across cards |
| 4K: the same | about 100 ms | ≤ 14 ms | ≤ 2.5 ms; ≤ 6 across |
| Wait for a repaint | up to 16 ms | ≤ 3 ms with `Next` | the same |
| 1080p a second | 60 shown, 127 at most | the screen's rate, to 240 | the screen's rate |
| 4K a second | 21 | 60 | the screen's rate |
| Server's CPU, 1080p at 60 | 427 ms/s | 0 | 0 |
| Window's CPU, 1080p at 60 | 538 ms/s | ≤ 150 ms/s | ≤ 60 ms/s |
| Window's UI thread per frame | 6.4 ms | ≤ 0.5 ms | ≤ 0.5 ms |
| Another pane's longest wait | 9 ms, 4K 108 | as when idle, ≤ 1 ms | the same |
| A tenth of the picture changed | everything again | a tenth uploaded | |

Where the stage-one times come from: 0.5 ms for the program's copy, 0.5 to 0.8 for wgpu's, and an
upload that took 0.9 (AMD) to 3.3 ms (NVIDIA) with a texture made anew for each frame. Stage two's
come from §1.3.

That keeping the texture makes up the difference on NVIDIA was a guess, and is **tried** now. From
the frame lying in shared memory to its upload being submitted, 60 a second, half and 95 % of the
frames in milliseconds:

| | A new texture a frame | Kept, `write_texture` | Kept, own staging buffers |
|---|---|---|---|
| NVIDIA, 1080p | 3.7 / 6.9 | 2.4 / 6.9 | **2.0 / 6.5** |
| NVIDIA, 4K | 9.5 / 10.1 | 7.9 / 9.1 | **6.0 / 9.1** |
| AMD, 1080p | 7.6 / 8.1 | 7.7 / 8.3 | **0.8 / 1.0** |
| AMD, 4K | 6.6 / 7.0 | 6.6 / 6.8 | **4.4 / 4.5** |

So hyq keeps one texture for each picture and fills it from staging buffers of its own that stay
mapped. In this trial that met the target for half of the frames on NVIDIA. In hyq itself it didn't
at first (§9.1); with those buffers in main memory it does (§9.2).

### 9.1 Stage one as first measured

Before the changes of §9.2. hyq and QxTui as built then, alone on the machine, 6 seconds a run, a
window of 2560x1440 on a screen of 60 Hz, a second pane that answers keys all the while. Times are
half / 95 % / longest of the frames, in milliseconds. **Bold misses the target.** "Own clock" is a
program that draws 60 a second whether or not the window is ready; "with `Next`" one that waits to
be asked.

| | Target | NVIDIA | AMD |
|---|---|---|---|
| 1080p: frame done to upload submitted, own clock | 3 | **5.9 / 6.2 / 6.2** | 0.6 / 0.7 / 1.1 |
| 1080p: the same with `Next` | 3 | **5.9 / 5.9 / 13.0** | 0.6 / 1.0 / 7.1 |
| 4K: the same, own clock | 14 | 8.6 / 14.0 / 26.4 | 10.2 / 12.7 / 13.9 |
| 4K: the same with `Next` | 14 | 11.7 / 11.8 / 24.2 | 2.2 / 2.4 / 6.2 |
| 960x540: the same, own clock | | 1.5 / 1.8 / 2.0 | 1.3 / 5.1 / 8.5 |
| Upload submitted to drawn, 1080p with `Next` | 3 | **10.0 / 13.5 / 16.0** | **15.1 / 15.4 / 16.0** |
| The same at 4K | 3 | **4.1 / 8.1 / 12.3** | **11.0 / 11.2 / 11.7** |
| 1080p shown a second, made at 60 and at 240 | the screen's 60 | 59.8, 59.7 | 59.7, 59.7 |
| 4K shown a second | 60 | 59.0 | 59.3 |
| Server's CPU, 1080p at 60, beyond a window without pictures | 0 | 0 | 0 |
| Window's CPU, 1080p at 60 (49 and 43 without pictures) | 150 ms/s | **389 ms/s** | 75 ms/s |
| Window's CPU, 4K at 60 | | 566 ms/s | 201 ms/s |
| Window's UI thread per frame, beyond a window without pictures | 0.5 | 0 | 0 |
| Another pane's longest wait, over all runs (0.5 when idle) | 1 | 0.5 to 0.8, **1.1** once | 0.4 to 0.5 |
| A tenth changed, 1080p: copy and upload | a tenth | 0.6, whole 5.9 | 0.1, whole 0.6 |
| A tenth changed, 4K: copy and upload | a tenth | 2.4, whole 6.2 to 11.7 | 0.5, whole 2.5 |

Beside it the same video in the same hyq by files, kitty's way (server's and window's CPU, frames
shown a second, another pane's 95 % / longest):

| | NVIDIA | AMD |
|---|---|---|
| 960x540 | 148 + 187 ms/s, 60.0, 0.3 / 2.0 | 154 + 99 ms/s, 59.9, 0.3 / 1.9 |
| 1080p | 444 + 685 ms/s, 59.8, 4.3 / 8.7 | 361 + 406 ms/s, 59.8, 0.8 / 5.8 |
| 4K | 1246 + 1289 ms/s, 49.0, 38 / 50 | 1247 + 1394 ms/s, 49.1, 41 / 47 |

What it says:

- Other panes hardly feel it any more: on AMD their longest wait is that of a window without
  pictures, on NVIDIA up to twice that, at 4K too (kitty's way: 9 and 50 ms). The server does
  nothing for a frame.
- **On NVIDIA the copy into the staging buffer misses its target at 1080p**, and nearly all of the
  window's CPU is that copy. It takes 5.9 ms for 8 MB, and at 4K 6 to 12 for 33 MB; a rare frame at
  4K takes 24 to 26, past that target too. By its speed the buffer lies in the card's own memory:
  wgpu asks for that for what the processor writes, and gets it when the card lets the processor
  reach all of it. So the copy goes at the speed of the bus, and with this little to do the driver
  keeps the bus slow: 2.5 GT/s in 70 of 80 readings while the video played, never above 5, on a link
  that can do 16. The usual times at 4K fit a faster bus, the rare slow ones the slowest. Staging
  buffers in main memory would spare the processor this, but the card would then fetch the pixels in
  the queue the window draws with. Measured, main memory is better: §9.2.
- **`Next` doesn't shorten the wait for a repaint yet.** It is said when a frame was drawn, so the
  program draws at once and its frame then waits for the rest of the refresh. Said later, as late as
  the frame can still make it, the wait would shrink to what is left over.
- With its own clock a program that is out of step with the screen waits for its turn as well: the
  window copies one frame of a picture for each repaint, so at 4K on AMD a frame lies up to 10 ms
  before a copy of 2.5.

Both misses looked like work on hyq's side only, with the messages as they are. The picture is the
same by both ways: screenshots of a still through Zemes and through kitty's protocol differ in no
pixel, on either card.

### 9.2 Both stages as measured

hyq with both stages and its staging buffers in main memory. The window and the screen as in §9.1, one
run of 5 to 6 seconds each, every program with its own clock, 60 a second. NVIDIA was alone on the
machine; AMD was measured while a game used the other card. Times are half / 95 % / longest, in
milliseconds. **Bold misses the target.**

| Stage one, through memory | Target | NVIDIA | AMD, beside a game |
|---|---|---|---|
| 1080p: frame done to upload submitted | 3 | 0.6 / 0.7 / 1.1 | 2.0 / **5.9 / 6.5** |
| of it copy and upload | | 0.6 / 0.7 / 1.1 | 1.0 / 1.2 / 1.5 |
| 4K: frame done to upload submitted | 14 | 2.8 / 3.4 / **16.7** | 4.6 / **16.6 / 17.1** |
| of it copy and upload | | 2.8 / 3.4 / 8.8 | 3.6 / 5.0 / 9.5 |
| Window's CPU, 1080p (43 and 36 without pictures) | 150 ms/s | 75 | 110 |
| Window's CPU, 4K | | 233 | 283 |
| Another pane's longest wait, 1080p and 4K | 1 | 0.5, **1.1** | 0.5, **1.1** |

| Stage two, on the card | Target | NVIDIA | AMD, beside a game |
|---|---|---|---|
| 1080p: frame done to copy submitted | 1.5 | 0.1 / 0.2 / 0.2 | 0.2 / 0.2 / 0.4 |
| 4K: the same | 2.5 | 0.1 / 0.1 / 0.2 | 0.2 / 0.6 / 2.4 |
| 1080p, drawn by the other card | 3 | 0.1 / 0.1 / **5.3** | not measured |
| 4K, drawn by the other card | 6 | 0.1 / 0.2 / 0.2 | not measured |
| Window's CPU, 1080p | 60 ms/s | 35 | 58 |
| Window's CPU, 4K | | 34 | 55 |
| Another pane's longest wait, 1080p and 4K | 1 | 0.6, 0.5 | 0.7, 0.3 |

- **The copy on NVIDIA meets its target**: 0.6 ms at 1080p where it took 5.9, and the window's CPU
  fell from 389 to 75 ms a second.
- Every run showed 58.6 to 59.9 frames a second, those of programs that draw 120 or 240 a second too;
  half of the frames came 16.7 ms after the one before.
- A frame of a program faster than the screen waits before its copy begins, 2 to 4 ms on NVIDIA and up
  to 8 on AMD, since the window takes one frame of a picture for each repaint. The copy itself stays at
  0.6 to 0.7 ms at 1080p on NVIDIA.
- On AMD the frames that miss waited for their copy to begin. Without a game, §9.1 has 0.6 / 0.7 / 1.1
  there; whether the game is the reason was not measured.

## 10. Building it

Each step stands on its own and ends in a number.

1. **The interface** with kitty through memory, compressed text and blocks (§2, §3). Done when the
   screens of all five apps can be written with it, `every_way_shows_the_same` passes, and a frame
   costs no more than QxEngine's.
2. **Shared buffers in memory** (§4, §5): in hyq the question, the first connection and `Move`, the
   picture thread, the surface primitive; here the messages. Done at the targets of §9, and when
   another pane's wait is the same with and without a video.
3. **A test client** for the protocol, a small program that runs in any terminal: it goes through
   the T rules one by one, plays the broken program of §4.3 as well, and says which rule failed.
   With it the document stops being a draft. It is `crates/zemes-check`, which shares no code with
   QxTui, so that the two can't be wrong together:

   ```
   zemes-check              every rule, a line each: ok, not seen, or BROKEN and why
   zemes-check T13 T23      only these
   zemes-check show         the same picture twice, over Zemes on the left and kitty on the right
   zemes-check resize       a picture that keeps changing its size
   zemes-check watch FILE   shows a moving picture and logs what the terminal says about it
   ```

   It ends with 0 when no rule is broken, 1 when one is, 2 where the terminal has no Zemes. "Not
   seen" is what a program can't see from its side, or what this terminal doesn't offer. The rules
   of buffers on the card (§6) are in it as far as that goes without a graphics library: it looks at
   what the terminal says and gives, and uses fences of its own. What only a drawing card shows is
   for `crates/zemes-card`, which draws a picture that wanders evenly, and with `early=60` says each
   frame is done while the card is still at it.
4. **Pacing**: `Next`, `Hidden`, times. Done when a hidden game draws nothing.
5. **Shared buffers on the card** (§6): the ring in `gpui_wgpu`, the try on a throwaway device where
   the cards differ, `on_card` in QxTui and `crates/zemes-card` on it. Done at the targets on both
   cards and across.
   A QxEngine that draws into it comes after (§6.2).
6. **Sixel** (§8).
7. **The screen as cells** (§7), in the order of §7.4. Done when one changed cell costs the same at
   every size, no scene is slower than as escape codes, and `every_way_shows_the_same_screen` passes.

Apart from this, hyq should stop reading and converting the frames of a kitty *animation* (`a=f`) on
the session's loop: that is what QxEngine and QxCord's video send, and it holds up the session's
other panes today. Pictures sent whole (`a=t`, `a=T`) already go to a worker of their own
(**read**).

## 11. Not known yet

- Why one upload in twenty takes three times as long as the others on NVIDIA (§9).
- The delay from `Ready` to light on the screen. §1 ends at the upload; what the compositor adds is
  the same for every way.
- Cards other than these two, and Intel's: **guess** that they behave like AMD's, same driver
  family.
- How the shared buffers behave when the window's card is short of memory.
- Whether a queue of higher priority (`VK_EXT_global_priority`) keeps the window drawing on AMD
  while a game fills the card's graphics queue. wgpu doesn't ask for one.
- Whether a terminal other than hyq prints something when it is asked XTGETTCAP for a name it
  doesn't know.
- Ligatures, fallback fonts, colour letters and combined characters drawn from shared cells (§7.2):
  the trial had none of them.
- How terminals other than foot treat a sixel that is partly overwritten or scrolled.
