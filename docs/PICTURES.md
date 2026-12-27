# Pictures and frames

How an app built on QxTui shows a picture, a video or a game, and how hyq gets a way of its own for
it. Nothing here is built yet. Each claim says where it comes from: **measured** (§1), **tried**
(the trial of §1.3), **read** in code or a specification, or **guess**.

In short:

- An app hands over a picture or a frame and never sees how it travels (§2). Placement stays the
  placeholder cells of `render/image.rs`, so scrolling, clipping and overlays keep working.
- **hyq's window makes every buffer and hands it out; it never takes one from a program.** The
  program draws into it, says "frame n is ready", and gets it back when the window is done (§3). A
  bad buffer can't take the window down because no program can give it one.
- The same few messages serve both stages: first memory a program writes with the CPU (§4), then
  memory its graphics card draws into (§5). Neither the session's server nor its loop touches a
  pixel, or even sees a frame go by.
- kitty through shared memory, kitty as compressed text and, last, sixel stay behind the same
  interface for other terminals and for SSH (§6, §7).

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

- The times were taken with buffers of the same kinds made by the program; with the window's own the
  few frames of the pixel check were in the same range.
- 3400 frames at 120 a second, NVIDIA to NVIDIA: 2.6 ms from the program's submit to drawn by the
  window. Both sides' work on the card is in that, at the low clock a light load gives.
- A ring of three takes 0.1 to 7 ms to make and 0.1 to 3 ms to take, at 1080p.
- The program can also map the window's buffer and write it with the CPU: a 1080p frame in 1.0 to
  1.8 ms on AMD, 2.3 on NVIDIA in cached memory (22 in uncached). The card reads it where it lies.
- Against the rule of §3.4, with the window handing out the NVIDIA card's own memory to an AMD
  program: the *program* lost its device; the window went on.

## 2. What an app sees

```rust
let cover = cx.ui.picture(Still::png(bytes));            // or Still::pixels(size, format, bytes)
let (screen, mut frames) = cx.ui.video(size, Format::Bgrx);
canvas.picture(rect, cover.id(), clip, bg);              // in paint: the placeholder cells
```

`Picture` is a handle: dropping it takes the picture off the terminal. The library keeps a still's
bytes and sends them again when the terminal has forgotten them, so `GraphicsReset` is no app's
business any more. A widget still returns `graphics()` from `watch` (docs/APP.md), for whether there
are pictures at all and for the size of a cell.

`Frames` is `Send`: the decoder's or renderer's thread owns it, and the loop has no part in a frame.

```rust
impl Frames {
    fn size(&self) -> Size;               // draw at this size: smaller than asked over a slow way
    fn begin(&mut self) -> Option<Frame>; // None: every buffer is in use; draw later, never block
    fn put(&mut self, pixels: &[u8], stride: usize);           // pixels that already lie somewhere
    fn wait(&mut self, limit: Duration) -> Wait;               // Draw | Ring | Hidden | Late | Gone
    fn shown(&self) -> Option<Shown>;     // which frame was last on screen, when, and the refresh
    fn resize(&mut self, size: Size);     // same picture, same cells; the old frame stays meanwhile
    fn on_card(&mut self, card: &Card) -> Option<CardRing>;    // stage two; None: write by the CPU
}
impl Frame<'_> {
    fn rows(&mut self) -> Rows<'_>;       // the shared buffer itself, with its stride
    fn age(&self) -> u32;                 // frames since this buffer was drawn; 0: draw all of it
    fn show(self, changed: &[Rect]);      // empty: all of it
    fn show_when(self, done: OwnedFd);    // a sync file: the card is still drawing
}
```

**The latest frame wins.** `show` replaces a frame that was not taken yet; nothing queues.

`put` turns other pixel orders into the one the terminal takes. `on_card` is told the program's card
and what it can write, and gives the ring's descriptors, format, stride and modifier; `Wait::Ring`
says there is a new ring (another size, another window) and to ask again.

| App | Today | With this |
|---|---|---|
| Xidian, QxSpot, QxFiles (previews, thumbnails, PDF) | `Kitty.cs`: PNG once, place, place again on a new size, send again after a reset | `picture` + `canvas.picture`; fitting to cells is one function here |
| QxCord, QxFiles video | decode off thread, compress, base64, a new id on each resize | `video`, `begin`/`show` on the decoder's thread, `resize` |
| QxCord animated pictures | one kitty image per GIF frame | one `video` that only runs while `wait` says `Draw` |
| QxEngine | own ring of files, tiles, no word back from the terminal | `video`; `on_card` in stage two; `wait` paces the game |

Which way is used: `App::pictures(Ways)` can switch one off, as `KittyGraphics` does now. Text half
blocks stay what they are in QxCord: a widget's own answer to `graphics()` being `None`.

Where it lives: the ways are in `terminal` (bytes, sockets, descriptors), the handles and their
keeping in `core`. No new dependency: `rustix` has the calls (features `net` and `mm`), and only the
mapping is `unsafe`.

## 3. hyq's own way

### 3.1 Asking

A descriptor can't travel through a terminal, so the program asks through the terminal and then
connects beside it:

1. The program sends XTGETTCAP for `hyq-pictures`, with its other questions at the start. hyq
   already answers XTGETTCAP (**read**); other terminals answer "unknown" or nothing. An environment
   variable would save the question, but it is wrong inside tmux.
2. hyq answers with a version, the path of a socket in its runtime folder and a random token that
   stands for this pane.
3. The program connects and says the token. The socket's folder is the user's alone, and the other
   side's user id is checked (`SO_PEERCRED`).
4. No answer, no such path, a refused token: the next way. **This is all SSH needs**: the path is
   not there on the other machine, and if another hyq runs there the token is not its own.

### 3.2 Who talks to whom

```
program ──(pty: cells and placement)──▶ hyq's server ──▶ hyq's window
   ▲                                                        │
   └──────── one SOCK_SEQPACKET connection: frames ─────────┘
```

The server accepts the connection, checks the token, and passes **the connection itself** on to the
window, keeping a copy, all on a thread of its own. From then on program and window talk directly.
So:

- the session's loop does nothing per frame: a video can't make another pane wait (§1.2);
- a window that closes doesn't hang the program up: the server's copy keeps the connection, and
  while there is no window the server answers `Hidden`;
- a pane that ends has its connection shut down by the server.

The window reads on **a thread of its own for pictures**. Its UI thread learns only "picture 7 has a
new frame, repaint", and never copies or converts pixels.

### 3.3 The messages

Fixed little-endian words, one message a packet, 4 KiB at most, descriptors attached to the message
they belong to. A picture's id is the one its placeholder cells carry. Seqpacket keeps messages
whole, so either end can be handed over between two of them.

| From | Message | Says |
|---|---|---|
| window | `Hello` | version, features; the window's card (its device number); limits; also sent by each new window: "tell me again what you show" |
| program | `Hello` | version, features |
| program | `Picture` | id, size, pixel format, colour, alpha (none, straight, premultiplied), buffers wanted; written by the CPU, or by *this* card with *these* modifiers; or a still of so many encoded bytes |
| window | `Buffers` | id, generation, stride, offset, modifier, the descriptors |
| window | `Refused` | id, why: the library takes the next lower way for this picture |
| program | `Ready` | id, generation, buffer, frame number, when it was begun, up to 16 changed rectangles, maybe a sync file |
| window | `Free` | id, generation, buffer |
| window | `Next` | id, the frame last shown, when (`CLOCK_MONOTONIC`), the refresh time: draw the next one |
| window | `Hidden` | id: nobody sees it, draw nothing until `Next` |
| program | `Drop` | id |

**Growing without breaking.** A side sends only what the other's `Hello` lists. An unknown message
is skipped, and words after the known ones are ignored, so a message can gain fields. Formats are
DRM's four-letter codes and colour is a number (0: sRGB). 10-bit and floating point pictures have
codes there already, so HDR needs a feature bit and no new message. Until hyq's own window can be
more than 8 bit it refuses them.

**Placement stays in the terminal**: kitty's own virtual placement (`a=p,U=1,c=,r=`) and placeholder
cells, whichever way the pixels go. They are in the same output as the text around them, so a
picture never moves before or after its text. (hyq's server must learn to accept the placement of a
picture whose pixels it never sees.) The window draws the newest ready frame over the cells it sees,
scaled on the card.

**Several pictures** share the connection; each has its own ring and its own pace.

### 3.4 Rules that can't be broken from outside

**No program's buffer ever gets into the window.** The trial showed why: an NVIDIA buffer in the
card's own memory is accepted by AMD's driver without an error, and the first use loses the whole
device, the window with it (**tried**). Checking what comes in would never be complete, so nothing
comes in:

1. The window tells its card in `Hello`, before anything is shared.
2. The program says which card would draw, and what that card can write.
3. The window picks and *makes* the buffers. Same card: the best modifier both know, in the card's
   memory. Any other card, or the CPU: plain rows (`LINEAR`) in main memory. The program has no say
   in the memory. Only modifiers with one plane and without compression, whose extra data a program
   could garble (both cards' best ones in the trial are of that kind).
4. The only descriptor the window takes is a sync file, which it waits for with `poll` and never
   gives to the driver. A wrong one only means this picture shows no new frame.

The danger moves to the program, which takes the window's buffer into *its* driver. There the
library **tries a new kind of buffer on a throwaway device first**: the trial lost that device and
the real one went on working. If it fails, the program asks again for memory written by the CPU.
Should hyq ever have to take a buffer it didn't make, the same goes for the window. **Tried** too:
the throwaway device was lost after a second, the window's own lived; a good buffer passes in 1 to
2.5 ms.

What no protocol can prevent: a program that hangs the whole card. That is so today with any game on
the same card, and hyq's gpui already makes itself a new device after a loss (**read**).

Also:

- **Memory.** The window makes the buffers, so it counts them: 256 MiB a pane (a 4K ring of three is
  95 MiB), and no picture larger than the card's largest texture. Past that, `Refused`.
- **Shrinking.** Memory for the CPU is sealed against shrinking and growing before it is handed out,
  so a program can't make the window's read fault.
- **Who may open whose buffers.** Nobody: nothing has a name in the file system. A descriptor goes
  to the program that knows the pane's token and to no other. (Today's `/dev/shm` files can be
  opened by every program of the user.)
- **Tearing.** A buffer belongs to one side at a time, from `Ready` to `Free`. A program that breaks
  this tears its own picture and nothing else.

### 3.5 Life and death

| What happens | Then |
|---|---|
| The program dies | The connection hangs up. The window keeps the last shown frame while its cells are there (**tried**: it can still be drawn) and lets go of the rest. |
| The window closes, or another takes the session over | No `Next` comes, so nothing is drawn. The new window says `Hello`; the library asks for new buffers, copies the last frame over from the old ones (still mapped) and sends stills again. A program that draws with its card is told `Ring` and draws once more. New buffers, because the new window may be on another card. |
| hyq's server ends | The pane ends with it, as now. |
| Several windows on one session | hyq attaches one at a time today, and so does this. More would need buffers per window. |
| tmux inside hyq | tmux should not pass the question on (**guess**), so one of the other ways is used. |
| The size changes | The old ring stays and the terminal scales its last frame until the first frame of the new one, so nothing flickers. A new ring is made once the size has rested for 100 ms, on the picture thread: on NVIDIA, making and freeing buffers holds up other threads' submits for some milliseconds (known from an earlier project). |

### 3.6 What is taken from Wayland and PipeWire

From knowing these protocols, not from reading them again for this.

| Idea | From | Brings | Costs |
|---|---|---|---|
| The viewer names its card and what it can take first | linux-dmabuf feedback | the right buffer at once, the rule of §3.4 | one message |
| The viewer makes the buffers | PipeWire lets either side allocate | no foreign buffer in the window; it counts the memory | a little Vulkan in hyq's gpui (§5.2) |
| Draw when told, nothing when hidden | frame callbacks | no frame drawn for nothing (at 240 a second hyq now throws three of four away, for 2.5 cores); a hidden game costs nothing; a frame begun on time doesn't wait for a repaint, up to 16 ms at 60 Hz | `Next`, `Hidden` |
| Say when it was shown | presentation-time | a video keeps to its sound, a game to its step | a time in `Next`; the exact one needs that protocol in gpui, until then it's the time of the frame callback |
| An explicit "done drawing" | drm-syncobj, sync files | the window never waits for a slow game and never shows half a frame | one descriptor a frame |
| Changed rectangles with the age of a buffer | damage, buffer age | §4: a small change to a big picture uploads only that | bookkeeping in the library |

Left out, because they bring nothing here:

- **Timelines for getting buffers back** (syncobj's release points). They save the program one trip
  through the CPU, which a third buffer hides, and they don't cross from one driver to another as
  sync files do.
- **Queues of frames with times to show them** (fifo, commit-timing). The latest frame wins; a video
  that wants to be on time has `Next`.
- **A Wayland surface of its own for each picture.** It would save the window one draw (0.3 to 1.1
  ms at 1080p), but text over a picture and clipped or scrolled pictures would each need special
  care.

## 4. Stage one: memory the CPU writes

A ring of three buffers, made by the window: sealed `memfd`s in the pixel order the window uploads
(B, G, R, A), rows padded as the card wants them. `begin` gives a free one, already mapped.

Of the eleven copies two are left: the program's write and wgpu's own on the way to the card.

1. The program writes its pixels: the only write there is if it draws into the buffer itself.
2. `Ready` (about 100 bytes).
3. The window's picture thread uploads the changed rectangles into a texture that stays, one per
   picture, and wakes the UI thread.
4. `Free`, at once: the pixels are on their way in wgpu's own memory.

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

## 5. Stage two: memory the program's card draws into

### 5.1 The path of a frame

The program's renderer draws into, or copies into, buffer *i* of the ring and calls `show` once its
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

### 5.2 What each side needs

- **hyq's gpui** (wgpu 31): wgpu turns on the needed extensions by itself (**tried**: hyq's way of
  making its device is enough). It has no call to make a buffer for others, so `gpui_wgpu` makes the
  image with raw Vulkan on wgpu's device and hands it to wgpu as a texture (**tried**, about 100
  lines). Errors there are plain return values, so a card without room means `Refused`. All `unsafe`
  stays in the vendored gpui. wgpu doesn't record the change of owner that Vulkan asks for around
  foreign use; it is recorded by hand, as the trial does. (Leaving it out gave right pixels too on
  all three pairs; the specification still asks for it.)
- **QxTui**: nothing beyond the messages; it has no graphics code. `on_card` only passes descriptors
  and numbers on.
- **A program with wgpu 31 or Vulkan** can take those as they are. **QxEngine can't yet**: the wgpu
  library it uses (Silk.NET 2.23) has no way to a texture's Vulkan side (**read**). It needs a newer
  one or a small Rust helper; until then it uses stage one, where only the read-back stays.
- **A video decoder on the card** (VA-API, NVDEC) makes its own surfaces: it copies them into the
  ring on the card.

### 5.3 Synchronisation

The window is told of a frame when the card is done, or with a sync file that says when. **Tried**
with a frame that is wrong until its last command: announced too early, the window showed frames
with up to all pixels wrong on every pair but AMD to AMD; done either right way, none.

The usual way is the plain one: the program waits for its own fence on a thread and then says
`Ready`. It is no slower (2.6 ms from submit to drawn, 2.8 with the sync file) and avoids a trap: on
an older driver, NVIDIA's submit call stalled for 10 to 120 ms now and then when it had to make a
sync file (an earlier project's measurement; 3400 frames here showed none). The sync file is for
programs that have one already, such as decoders.

On AMD the kernel also makes the window's work wait for a program's unfinished work on the same
buffer (seen in the trial as longer waits and no wrong pixel). The window only uses finished frames,
so it meets this only with a program that writes to a buffer it has given away.

## 6. The ways, and how one is chosen

The first that works:

1. **hyq, card**, if the program draws with a card;
2. **hyq, memory**;
3. **kitty, shared memory**, if the terminal is on this machine: it is asked once to read a small
   file and says whether it could (`a=q`), which also settles SSH;
4. **kitty, compressed text**;
5. **sixel**.

For kitty through memory the library asks for an answer to each frame, which QxEngine doesn't, so
that it needn't trust eight files to be enough. RGBA costs hyq a quarter less than RGB (§1.2); what
suits kitty and Ghostty is to be measured there. (That they answer `a=f` like other commands is
**read** in the protocol, not tried.)

Over compressed text `Frames::size` is at most 960x540: §1 shows what a 1080p frame costs there. The
terminal scales it up to the same cells, so nothing moves.

## 7. Sixel, built last

For foot, Windows Terminal, xterm, Konsole and others with sixel and without kitty pictures.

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
| 960x540 | 1.6 ms | 2.0 ms | 466 KiB | 10.7 ms |
| 1920x1080 | 6.7 ms | 9 to 10 ms | 1.8 MiB | 31 ms |

Pure noise, the worst case, is five times that: 632 KiB and 3.1 ms to encode at 480x270. Over a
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

## 8. Targets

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
upload that took 0.9 (AMD) to 3.3 ms (NVIDIA) with a texture made anew for each frame. That keeping
the texture makes up the difference on NVIDIA is the one **guess** in it. Stage two's come from
§1.3.

## 9. Building it

Each step stands on its own and ends in a number.

1. **The interface** with kitty through memory and compressed text (§2, §6). Done when the screens
   of all five apps can be written with it, and a frame costs no more than QxEngine's.
2. **hyq, memory** (§3, §4): in hyq the question, the hand-over of the connection, the picture
   thread, the surface primitive; here the messages. Done at the targets of §8, and when another
   pane's wait is the same with and without a video.
3. **Pacing**: `Next`, `Hidden`, times. Done when a hidden game draws nothing.
4. **hyq, card** (§5): the ring in `gpui_wgpu`, the try on a throwaway device, a QxEngine that can
   draw into it. Done at the targets on both cards and across.
5. **Sixel** (§7).

Apart from this, hyq should stop decoding kitty frames on the session's loop: every program that
uses kitty pictures holds up its session's other panes today, and will until it changes.

## 10. Not known yet

- Whether `write_texture` on the picture thread makes the UI thread's submit wait (wgpu takes a
  lock; how long is to be measured in step 2).
- The delay from `Ready` to light on the screen. §1 ends at the upload; what the compositor adds is
  the same for every way.
- Cards other than these two, and Intel's: **guess** that they behave like AMD's, same driver
  family.
- How the shared buffers behave when the window's card is short of memory.
- How terminals other than foot treat a sixel that is partly overwritten or scrolled.
