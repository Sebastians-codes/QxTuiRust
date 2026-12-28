# Zemes: shared pictures for terminals

Version 1, **draft**: anything here may still change.

A program in a terminal shows pictures, video or a game without sending pixels through the
terminal's text stream. The terminal makes a few buffers and hands them to the program; the program
draws into one and says "frame n is ready"; the terminal shows it and gives the buffer back. *Where*
a picture stands stays in the text stream, as cells, so it moves, scrolls and is covered like text.

- **Terminal** means whatever shows the program's output, in one process or in several.
- **Program** means whatever runs in it and has a picture to show.
- MUST, SHOULD and MAY are meant as in RFC 2119. Rules a test can check are numbered: **T** for the
  terminal, **P** for the program.

This text is enough to implement either side, together with the "Unicode placeholders" part of
[kitty's graphics protocol](https://sw.kovidgoyal.net/kitty/graphics-protocol/).

## 1. What is needed, what is optional

| | A terminal | A program |
|---|---|---|
| **needed** | the question (§2), the connection (§3), buffers in memory (§5.1), placeholder cells (§6), `Hello`, `Buffers`, `Refused`, `Free`, `End` | `Hello`, `Picture`, `Ready`, `Drop`; it understands every message of §4.2 |
| `CARD` | buffers in a graphics card's memory (§5.2) | |
| `FENCE` | takes a frame the card is still drawing (§5.3) | |
| `PACE` | says when to draw the next frame (§5.4) | |
| `ENCODED` | takes a still picture as a PNG file (§5.5) | |
| `CELLS` | takes changed text cells (annex A) | |

A terminal with only the needed part is a complete one. It needs no graphics card and no particular
graphics library.

**P1.** A program MUST still show its picture, or do sensibly without, where any of this is missing.
It decides by the terminal's answers only, never by the terminal's name or version.

## 2. The question

The program asks through the terminal with XTGETTCAP, the name in hexadecimal:

```
ESC P + q 7a656d6573 ESC \            "zemes"
```

A terminal that has the protocol answers with name and value in hexadecimal, separated by `=`:

```
ESC P 1 + r 7a656d6573 = <value> ESC \
```

(The spaces are for reading; none are sent.) Before it is turned into hexadecimal, the value is
ASCII:

```
1;0f1e2d3c4b5a69788796a5b4c3d2e1f0;unix:/run/user/1000/term/frames
│ │                                └ address: a scheme, ":", and the rest of the value
│ └ token: 32 characters of 0-9 a-f, random
└ the highest version of this protocol the terminal speaks
```

Any other answer, or none, means no. A program SHOULD send a question every terminal answers right
behind it (`ESC [ c`): when that answer comes first, there is none to this one.

- **T1.** The token MUST be made from at least 128 random bits, and stand for one terminal screen
  (one pane, tab or window with a pty of its own). It is good as long as that pty, for any number
  of connections.
- **T2.** A terminal that runs inside another one and doesn't speak the protocol itself MUST NOT
  pass the question on.
- **P2.** A program MUST NOT wrap the question to get it past a multiplexer. The answer would come
  from a terminal that doesn't know where the multiplexer puts the cells.
- **P3.** A scheme the program doesn't know, or an address that can't be reached, means no. This is
  what happens over SSH, where the path isn't there; if another terminal listens at the same path on
  that machine, the token isn't its own.
- **P4.** A program SHOULD NOT wait for the answer before it draws: it starts in the ordinary way
  and changes over.

## 3. The connection

On Linux the scheme is `unix`: a socket of the type `SOCK_SEQPACKET` at that path. One message is
one packet, and buffers travel as descriptors beside it (`SCM_RIGHTS`). Other systems: annex B.

- **T3.** The socket MUST lie in a folder only its user can enter, and both sides MUST check that
  the other runs as the same user (`SO_PEERCRED`).
- The program speaks first, with `Hello` and the token. The terminal answers `Hello`, or `End` and
  hangs up.
- **T4.** Until a good `Hello` the terminal only reads, one message at a time, and keeps nothing
  of them. It skips messages it doesn't know, as everywhere, and SHOULD hang up when no `Hello`
  has come within a second.
- **P5.** Until `Hello` has come, and for good if it hasn't within a second, the program uses its
  other ways.

### 3.1 A terminal in several parts

A terminal may keep its screens in one process and draw them in another, which may come, go and be
replaced. Such a terminal takes the first connection where the screen is and sends `Move`, with one
end of a new connection attached; the other end goes to the part that draws. A terminal in one
process never needs this.

- **P6.** Every program MUST understand `Move`. From then on pictures go over the new connection:
  the terminal says `Hello` there first, the program answers with a `Hello` whose token is all
  zeros, and tells every picture again. Buffers from before are the terminal's no longer; the
  program SHOULD keep what it needs of them to fill the first new one with the last frame.
- The first connection stays open, for the next `Move`. A connection that came with a `Move` is
  closed by the program at the next one.
- **T5.** A terminal MUST NOT let two of its processes read the same connection: they would take
  each other's messages.
- **T6.** A terminal that will only take pictures after a `Move` sets `ELSEWHERE` in its first
  `Hello`. It then MUST send `Move`, or `Hidden` for picture 0 while nobody looks, or `End`. The
  limits in that `Hello` are 0 and say nothing: the one behind the `Move` has them. While it can't
  tell yet, because the part that draws is still starting, it says nothing. `End` is for a part that
  *said* it draws no pictures, never for one that is slow: it would cost the program its shared
  pictures for good.
- When a moved connection hangs up and the first is still open, the part that drew is gone, not the
  screen. The program waits for the next word on the first one (`Move`, `Hidden` or `End`), and uses
  another way if none has come within a second.
- **P24.** A program that went another way after such a second keeps the first connection open and
  MUST follow a `Move` that comes later. On a busy machine a window can take many seconds.

Several windows on one screen are the terminal's own affair. The program sees one: a buffer is free
when the last window is done with it, and the next frame is wanted when any window wants it.

### 3.2 The end of a connection

- **T7.** A screen that ends hangs up all its connections.
- When the program hangs up, or dies, the terminal lets go of its buffers. It SHOULD keep the last
  frame shown for as long as cells show it.
- **P7.** When the terminal hangs up, the program goes on in another way, and MAY ask again.
- **T8.** Sending MUST NOT block the terminal, for a program may be stopped and read nothing. What
  can't be sent now is held as the latest state of each picture, not as a queue, or the terminal
  hangs up.
- **P8.** Sending SHOULD NOT block the program either: a `Ready` that can't be sent is a frame not
  shown.

## 4. Messages

All numbers are little-endian and unsigned. Offsets are in bytes from the start of the message. A
field called *zero* is sent as 0 and not looked at. Every message begins with:

| Offset | Size | |
|---|---|---|
| 0 | 4 | length of the whole message, a multiple of 8, at most 4096 |
| 4 | 2 | type |
| 6 | 2 | how many descriptors are attached |

- A message may be longer than given here: what follows the known fields is skipped. That is how
  messages grow.
- A message of an unknown type is skipped, and its descriptors closed.
- **T9, P9.** A side sends nothing that belongs to a feature the other's `Hello` doesn't have.
- **T10.** A message that is too short, lists more than it holds, or has the wrong number of
  descriptors is answered with `End`, and the terminal hangs up. It MUST check every number that
  came in before using it.

### 4.1 From the program

**`Hello`, 0x0001**, 48 bytes

| Offset | Size | |
|---|---|---|
| 8 | 2 | the highest version the program speaks |
| 10 | 2 | zero |
| 12 | 4 | features (§4.3) |
| 16 | 32 | the token, as in the answer |

**`Picture`, 0x0002**, 72 bytes and 8 for each modifier. "I want to show this: give me buffers."
Sent again with a new generation when the size or anything else changes.

| Offset | Size | |
|---|---|---|
| 8 | 4 | picture: 1 to 2³²-1, the id its cells carry (§6) |
| 12 | 4 | generation: chosen by the program, larger each time for this picture |
| 16 | 4 | kind: 1 memory, 2 card, 3 encoded |
| 20 | 4 | width in pixels |
| 24 | 4 | height |
| 28 | 4 | format (§4.4); for kind 3 the encoding: 1 PNG |
| 32 | 4 | colour: 0 sRGB |
| 36 | 4 | alpha: 0 none (its byte says nothing), 1 straight, 2 premultiplied |
| 40 | 8 | for kind 3: length of the file; otherwise 0 |
| 48 | 8 | for kind 2: the card that will draw (§5.2) |
| 56 | 4 | what kind of number that is; 0: none |
| 60 | 4 | how many buffers are wanted; 0: as the terminal likes |
| 64 | 4 | n: modifiers that follow, 0 to 64 |
| 68 | 4 | zero |
| 72 | 8 n | for kind 2: the modifiers this card can draw into, best first |

**`Ready`, 0x0003**, 48 bytes and 16 for each rectangle; one descriptor if flag 1 is set.

| Offset | Size | |
|---|---|---|
| 8 | 4 | picture |
| 12 | 4 | generation |
| 16 | 4 | buffer: 0 for the first of the ring |
| 20 | 4 | flags: 1 the attached fence says when the frame is done (`FENCE`) |
| 24 | 8 | frame: 1 or more, larger each time for this picture |
| 32 | 8 | when the program began the frame, in nanoseconds (§5.4); 0: not said |
| 40 | 4 | n: rectangles that follow, 0 to 16 |
| 44 | 4 | zero |
| 48 | 16 n | what changed since the frame sent before: x, y, width, height, 4 bytes each. None: all of it (T14) |

**`Drop`, 0x0004**, 16 bytes: the picture is over, its buffers and its last frame can go. A picture
told later under the same number is a new one, its generations and frames start anew.

| Offset | Size | |
|---|---|---|
| 8 | 4 | picture |
| 12 | 4 | zero |

### 4.2 From the terminal

**`Hello`, 0x8001**, 56 bytes and 4 for each format, filled up to a multiple of 8.

| Offset | Size | |
|---|---|---|
| 8 | 2 | the version both will speak: at most the program's |
| 10 | 2 | zero |
| 12 | 4 | features (§4.3) |
| 16 | 8 | bytes all buffers of this screen may take together |
| 24 | 4 | the widest picture |
| 28 | 4 | the highest |
| 32 | 4 | how many pictures at a time |
| 36 | 4 | what kind of number the card below is; 0: not said |
| 40 | 8 | the card that shows the pictures (§5.2) |
| 48 | 4 | zero |
| 52 | 4 | n: formats that follow, beyond the two of §4.4 |
| 56 | 4 n | the formats |

**`Buffers`, 0x8002**, 64 bytes, a descriptor for each buffer. The answer to `Picture`; each
`Picture` gets one, in order. All buffers are the program's to draw into, and what is in them is not
said.

The **current** generation of a picture is the newest one that got its `Buffers`. A `Picture` that
has no answer yet, or was refused, changes nothing: the program goes on drawing into the current
ring, and the terminal goes on showing it. **P15.** The program keeps the descriptors of a
generation until a later one is current, `Gone` took it back, or the picture is dropped, and then
closes them. Those that arrive for a picture it has dropped it closes at once.

| Offset | Size | |
|---|---|---|
| 8 | 4 | picture |
| 12 | 4 | generation, as in `Picture` |
| 16 | 2 | how many buffers, 1 to 8, whatever was asked for; for kind 2 never 1 |
| 18 | 2 | flags: 1 these are dma-bufs, see §5.1 |
| 20 | 4 | kind, as in `Picture`; 4 cells |
| 24 | 4 | width |
| 28 | 4 | height |
| 32 | 4 | format |
| 36 | 4 | stride: bytes from one row to the next |
| 40 | 8 | offset of the first row |
| 48 | 8 | for kind 2: the modifier |
| 56 | 8 | size of each buffer |

**`Refused`, 0x8003**, and **`Gone`, 0x8004**, 24 bytes. `Refused` is the other answer to `Picture`;
the current generation stays as it was. `Gone` takes back buffers that were given: the program may
ask again.

| Offset | Size | |
|---|---|---|
| 8 | 4 | picture |
| 12 | 4 | generation |
| 16 | 4 | why: 1 no room, 2 too large, 3 format, 4 kind, 5 too many pictures, 6 no memory both cards can use, 7 the file can't be read, 8 the card was lost |
| 20 | 4 | zero |

**`Free`, 0x8005**, 32 bytes: the buffer is the program's again.

| Offset | Size | |
|---|---|---|
| 8 | 4 | picture |
| 12 | 4 | generation |
| 16 | 4 | buffer |
| 20 | 4 | flags: 1 the frame was passed over, a newer one had come |
| 24 | 8 | frame |

**`Next`, 0x8006**, 40 bytes (`PACE`): draw the next frame now.

| Offset | Size | |
|---|---|---|
| 8 | 4 | picture |
| 12 | 4 | zero |
| 16 | 8 | the frame last shown; 0: none |
| 24 | 8 | when it was shown, in nanoseconds; 0: not known |
| 32 | 4 | nanoseconds between two refreshes of the screen; 0: not known |
| 36 | 4 | zero |

**`Hidden`, 0x8007**, 16 bytes (`PACE`, or picture 0 for all): nobody sees it.

| Offset | Size | |
|---|---|---|
| 8 | 4 | picture |
| 12 | 4 | zero |

**`Move`, 0x8008**, 16 bytes, one descriptor: a connection (§3.1).

| Offset | Size | |
|---|---|---|
| 8 | 8 | zero |

**`End`, 0x8009**, 16 bytes; the terminal then hangs up.

| Offset | Size | |
|---|---|---|
| 8 | 4 | why: 1 the token isn't known, 2 no common version, 3 a message that can't be read, 4 a rule broken, 5 the terminal wants no more of it |
| 12 | 4 | type of the message it is about; 0: none |

### 4.3 Versions and features

| Bit | Feature | |
|---|---|---|
| 0 | `CARD` | §5.2 |
| 1 | `FENCE` | §5.3 |
| 2 | `PACE` | §5.4 |
| 3 | `ENCODED` | §5.5 |
| 4 | `CELLS` | annex A |
| 5 | `ELSEWHERE` | §3.1; from a terminal only |

A feature is on when both `Hello`s have it (`ELSEWHERE`: when the terminal's has). Unknown bits are
ignored. New things come as features and as fields at the end of a message. The version changes only
when something here would come to mean something else, and a terminal that speaks version 3 SHOULD
speak 1 and 2 too.

### 4.4 Formats

A format is a DRM four-character code, its first character in the lowest byte. Every terminal takes
these two for kinds 1 and 2:

| Code | Number | Bytes of a pixel in memory |
|---|---|---|
| `XR24` | 0x34325258 | blue, green, red, unused |
| `AR24` | 0x34325241 | blue, green, red, alpha |

Others are listed in the terminal's `Hello`. Deep colour and HDR have codes there already
(`XR30`, `AB4H`); they also need a colour number other than 0, which version 1 doesn't give out.

Rows run from the top down.

## 5. Frames

A buffer always belongs to one side. `Buffers` gives all of a ring to the program, `Ready` gives one
to the terminal, `Free` gives it back.

- **P10.** The program MUST NOT write to a buffer between `Ready` and `Free`. If it does, its own
  picture is torn.
- **P11.** It MUST NOT send `Ready` before the frame is written, unless a fence says when.
- **T11.** The newest frame wins. A frame not shown yet when a newer one is done is passed over, and
  its buffer is free. Nothing queues.
- **T12.** With two buffers or more, the terminal MUST NOT keep all of them: when a newer frame can
  be shown, the older one's buffer is free as soon as the terminal has stopped reading it.
- **P12.** A program with no free buffer skips the frame or waits, as it likes. It MUST NOT ask for
  a larger ring to get around it.
- **T13.** `Ready` for a generation older than the current one (§4.2), or for one that `Gone` took
  back, is ignored: the two crossed, and its buffers went with it. `Ready` for the current one
  counts, also while a newer `Picture` waits for its answer. What can't come from two messages
  crossing is answered with `End`, why 4: `Ready` for a picture the terminal wasn't told of, for a
  generation newer than the current one, for a buffer that doesn't exist or isn't the program's, or
  with a frame number not larger than the last; `Picture` with the number 0, a width or height of 0,
  or a generation not larger than the last one asked for.
- **T14.** Rectangles are a hint. One that reaches outside the picture makes the whole frame count
  as changed. So does being the first frame of a generation, whatever it says: there is none before
  it that its rectangles could be told against, and a program SHOULD name none.
- **T15.** When a new generation becomes current, the terminal shows the last frame of the old one,
  scaled into the same cells, until the first of the new one is done. Nothing flickers.
- **T16.** No picture may hold up another one, or the terminal's text, keys and other screens. That
  means above all: no copying or decoding of pixels where the text stream is read.

### 5.1 Kind 1: memory

Descriptors that can be mapped, shared, for reading and writing.

- **T17.** The terminal makes them. It MUST NOT use memory a program made, nor memory a program
  could make shorter while the terminal reads it: on Linux a `memfd` sealed with `F_SEAL_SHRINK`,
  `F_SEAL_GROW` and `F_SEAL_SEAL` before it is sent.
- The terminal chooses the stride, at least four bytes a pixel, for its own card's sake.
- With flag 1 the descriptors are dma-bufs of the terminal's card, and the program puts each write
  between two `DMA_BUF_IOCTL_SYNC` calls (`WRITE` with `START`, then with `END`).
- What is in a buffer can change at any time, if the program breaks P10. Pixels may be read in
  place; anything that is *parsed* MUST be copied first.

### 5.2 Kind 2: a graphics card's memory (`CARD`)

dma-bufs with one plane, which the program takes into its own graphics library.

The numbers that name a card: kind 1, Linux: the device number (`st_rdev`) of its render node; kind
2, Windows: its LUID; kind 3, macOS: its registry id. Vulkan gives the first with
`VK_EXT_physical_device_drm`, EGL with `EGL_DRM_RENDER_NODE_FILE_EXT`.

- **T18.** The terminal makes the buffers and MUST NOT take any from a program. Some drivers accept
  a foreign buffer without an error and lose the whole graphics device at its first use, and with it
  everything the terminal shows. No check finds every such buffer beforehand.
- **T19.** When the program's card is the terminal's own, the terminal picks a modifier from the
  program's list. When it is another card, or the terminal can't tell, the buffers MUST be plain
  rows (`DRM_FORMAT_MOD_LINEAR`) in main memory, never in a card's own. A program whose list lacks
  plain rows gets `Refused` with 6 then.
- Plain rows are a multiple of 256 bytes apart, the coarsest rule of the cards in use: one that
  wants 64 takes them too, one that wants 256 refuses anything else.
- **T20.** Only modifiers with one plane and without compression, for a program could garble the
  extra data of the others.
- **P13.** The program SHOULD try a ring from a pair of cards it hasn't used before on a graphics
  device made for the purpose, for T18 holds the other way round as well. If that fails, it asks for
  kind 1.
- The two graphics libraries hand a buffer over in one agreed state, for neither can ask the other.
  In Vulkan's words: the image is in the layout `GENERAL`, and whoever is done with it releases it
  to `VK_QUEUE_FAMILY_FOREIGN_EXT`; whoever takes it acquires it from there. The first time the
  program draws into a buffer it holds nothing, and may start from `UNDEFINED`.
- **T21.** Before it reads a buffer, a terminal on Linux SHOULD ask its descriptor with `poll`
  (`POLLIN`, no waiting) whether the card has finished writing, and pass over a frame that isn't
  done until it is. It costs microseconds and catches a `Ready` sent too early where the driver
  keeps track of it. Not every driver does.

### 5.3 A frame the card is still drawing (`FENCE`)

Without this the program waits until its card is done and then says `Ready`. With it, `Ready` may
carry a descriptor that becomes readable (`poll`, `POLLIN`) when the frame is done: on Linux a sync
file, or an `eventfd` for what isn't drawn by a card. A terminal MAY answer any other descriptor
with `End`, why 4: with some files even asking blocks.

- **T22.** The terminal waits with `poll`, off its main threads, and MUST NOT hand the descriptor to
  its graphics driver. One that never becomes readable costs the program its frame, nothing else.
- A frame counts as newer (T11) only once it is done. The terminal shows the newest *done* one;
  those begun before it are passed over even if they are still being drawn, and their buffers go
  back at once: a program that reuses such a buffer orders its own work on its card.
- Frames of an old generation that aren't done when a new one becomes current go with their ring.
  The frame that stands meanwhile (T15) is the last one that was done.
- **P25.** A program that ends and wants its last frame to stay waits until that frame is done
  before it hangs up.

### 5.4 Pace (`PACE`)

- **T23.** After a frame was shown, and when a picture comes back into view, the terminal sends
  `Next`, early enough that a frame begun then can still make the next refresh.
- **T24.** When no cell of a picture can be seen (another screen or tab, scrolled away, minimised,
  nobody attached), it sends `Hidden`.
- **P14.** After `Hidden` the program SHOULD NOT draw until `Next`. `Next` is a hint otherwise: a
  video at its own rate may send `Ready` whenever a frame is due.

Times are read from the clock that doesn't jump: `CLOCK_MONOTONIC` on Linux.

### 5.5 Kind 3: a file (`ENCODED`)

For stills. The ring is one buffer of the file's length; the program writes the file into it and
says `Ready` once.

- **T25.** The terminal MUST copy the file before it decodes it, and decode off its main threads.
  The size in `Picture` is checked against the file's own before room is made for the pixels.
- `Free` comes once the file was copied; `Refused` with 7 if it can't be read.

## 6. Where a picture stands

Not here: in the text stream, with kitty's virtual placements. The program says once how many cells
a picture covers, here 40 by 12 for picture 42,

```
ESC _ G a=p,U=1,i=42,c=40,r=12,q=2 ESC \
```

and then writes placeholder cells, U+10EEEE with the picture's id in the colour and row and column
in combining marks, exactly as kitty's document says. These two are all a terminal needs of kitty's
protocol.

- **T26.** A placement for a picture the terminal doesn't know yet MUST be kept: stream and
  connection are two ways, and either may be first. Until a frame is there, the cells show their
  background.
- Ids are one space with kitty's images of the same screen: a picture of this protocol hides an
  image with the same id until it is dropped.
- Deleting a placement (`a=d`) takes the picture off the screen; only `Drop` or hanging up ends it.

## 7. Safety

- Everything here is between programs of one user. The token keeps programs of *other screens* from
  drawing in this one by mistake, not an attacker who already runs as that user.
- **T27.** The terminal counts the memory it makes, for each screen, and refuses what is over its
  limit.
- **T28.** Nothing a program sends or fails to send may stop the terminal or lose its graphics
  device: T8, T10, T17, T18 and T22 are the ways it could. What no protocol can prevent is a program
  that keeps the whole card busy; that is so with every program that draws.

## 8. A connection, start to end

```
program                                     terminal
  ESC P + q … ESC \  ───── text stream ────▶
                     ◀──── text stream ─────  ESC P 1 + r … = … ESC \
  connects
  Hello(token)       ──────────────────────▶
                     ◀──────────────────────  Hello(PACE)
  a=p,U=1,i=42 …     ───── text stream ────▶
  Picture(42, gen 1) ──────────────────────▶
                     ◀──────────────────────  Buffers(42, gen 1) + 3 descriptors
  writes buffer 0
  Ready(42, 0, #1)   ──────────────────────▶
                     ◀──────────────────────  Free(42, 0, #1)
                     ◀──────────────────────  Next(42, shown #1)
  writes buffer 1
  Ready(42, 1, #2)   ──────────────────────▶
  …
  Drop(42)           ──────────────────────▶
  hangs up
```

## Annex A. Changed cells (`CELLS`), a sketch

Not part of version 1 until it is shown to be worth it. It is written down so that it needs no
second protocol: the same connection, ring and words, for a program that already knows which cells
of its screen changed. It then needn't write them as escape codes for the terminal to parse again.

What that could save at most, measured on hyq and QxTui: the work of writing and parsing the escape
codes, in microseconds a frame.

| What moves | 320x90 | 600x180 | 1920x540 |
|---|---|---|---|
| plasma, every cell in colours of its own | 2944 | 10537 | 104204 |
| a picture in half blocks | 2985 | 10947 | 103572 |
| Chinese text, every row | 689 | 2543 | 24297 |
| code, every row | 244 | 837 | 7015 |
| scrolling | 46 | 81 | 208 |
| particles | 74 | 53 | -270 |
| a side panel | 19 | -2 | -313 |
| one cell | 4 | 4 | 5 |

It pays for whole screens in colours of their own, and never where little changes. Four fifths of
what Chinese text costs there goes with one cursor move for each run instead of each character, for
which nothing new is needed.

Two things differ from pictures. Cells belong to the terminal's *screen*, so they go to whoever
keeps that, and over the first connection, never a moved one. And a frame of cells holds only what
changed, so none may be passed over: T11 doesn't apply, and a program without a free buffer waits
with its next frame.

**`Cells`, 0x0005**, 24 bytes: generation (offset 8), columns (12), rows (16), buffers wanted (20),
4 bytes each. The terminal answers `Buffers` or `Refused` with picture 0; the buffers are kind 4,
memory as in §5.1, each large enough for every cell of that size.

**The mark.** There is no `Ready`. The program writes the frame and then puts a mark into its
ordinary output:

```
ESC _ zemes;<connection>;<generation>;<buffer>;<frame> ESC \
```

in decimal, the connection's number from the terminal's `Hello`. The frame takes effect where the
mark stands, between the output before it and the output after it, also when some of that comes from
another program on the same screen. `Free` comes over the connection.

**A frame in its buffer:**

| Offset | Size | |
|---|---|---|
| 0 | 4 | r: how many runs |
| 4 | 4 | c: how many cells, all runs together |
| 8 | 4 | t: bytes of text |
| 12 | 4 | zero |
| 16 | 8 r | the runs: row, first column, number of cells, zero, 2 bytes each |
| 16 + 8 r | 24 c | the cells of the first run, of the second, and so on |
| behind that | t | text: entries of a length (2 bytes) and that many bytes of UTF-8 |

**A cell:**

| Offset | Size | |
|---|---|---|
| 0 | 4 | a Unicode scalar value; or, with the highest bit set, where in the text the cell's characters are |
| 4 | 4 | text colour: highest byte 0 the default, 1 a palette index, 2 red, green, blue |
| 8 | 4 | background, the same |
| 12 | 4 | underline colour, the same |
| 16 | 2 | bold 1, faint 2, italic 4, blink 8, reverse 16, hidden 32, struck out 64, line above 128; 32768 a picture's cell: offset 0 holds its row (upper 2 bytes) and column, offset 4 the picture's id |
| 18 | 1 | underline: 0 none, 1 single, 2 double, 3 curly, 4 dotted, 5 dashed |
| 19 | 1 | columns: 1, 2, or 0 for the right half of a wide one |
| 20 | 4 | hyperlink: 0 none, otherwise 1 more than where in the text its address is |

- The terminal copies the frame, checks it and applies it whole or not at all. A bad one is answered
  with `Gone`, and the program sends its whole screen again as escape codes.
- The cells land in the active screen as if they had been printed there: selection, search, resizing
  and whatever reads the screen know no difference. The cursor, the colours set for printing and the
  modes stay as they are, and nothing reaches the history: lines for that are printed.
- What lies outside the screen is cut off. Half of a wide character left over becomes a blank.
- A program that dies while it writes a frame leaves no mark, so nothing of it shows. If it dies
  behind the mark, the frame is whole: the terminal keeps the buffers of a closed connection until
  it has read the output that was already on its way.
- The terminal gives cells only to a program whose own terminal is this screen's pty. With `script`,
  a recorder or a multiplexer in between, the text has to go through them.

## Annex B. Other systems

The messages stay as they are. What changes is how a program connects and what is "attached". From
knowledge of these systems, **not tried**:

| | Linux | macOS | Windows |
|---|---|---|---|
| Scheme and connection | `unix:` path, `SOCK_SEQPACKET` | `mach:` service name. Its Unix sockets don't keep messages apart: over a stream the length at offset 0 does | `pipe:` name, a named pipe in message mode |
| Same user | `SO_PEERCRED` | the message's audit token | the pipe's access list |
| Attached | descriptors, `SCM_RIGHTS` | Mach port rights | handles the terminal duplicates into the program; their values stand, 8 bytes each, at the end of the message |
| Kind 1 | sealed `memfd` | IOSurface, mapped | a file mapping without a file |
| Kind 2 | dma-buf and modifier | IOSurface; modifier 0 | shared Direct3D texture; modifier 0 |
| Fence | sync file | `MTLSharedEvent` with its value | shared fence with its value |
| Clock | `CLOCK_MONOTONIC` | `mach_absolute_time` in nanoseconds | `QueryPerformanceCounter` in nanoseconds |

A handle that can't be waited for with one call (the last two fences) needs a value beside it, which
goes at the end of `Ready`. On Windows the question must also get through ConPTY, which stands
between program and terminal; whether it does is to be found out first.
