# Zemes: shared pictures for terminals

Version 2, **draft**: anything here may still change.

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
| `CELLS` | takes a program's whole screen as cells (annex A) | |
| `SHAPES` | draws boxes, shadows and lines under those cells (A.8) | |
| `DRAW` | draws lines, discs and rings at any angle and size among those shapes (A.9) | |
| `GLIDE` | moves scrolled rows and shapes to their new place smoothly (A.8) | |
| `OVER` | lays pictures over those cells, at any pixel (A.12) | |
| `AMONG` | paints a picture's cells among those shapes, so that a box's round corner and its shadow lie on it (A.13) | |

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
| 36 | 4 | how long before a refresh a frame has to be there, in nanoseconds; 0: not known (T41) |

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

**`Cell`, 0x800A**, 16 bytes (`CELL`): how large a cell of this screen is, in the pixels of the
display it is shown on, not in any scaled unit.

| Offset | Size | |
|---|---|---|
| 8 | 4 | width, 1 or more |
| 12 | 4 | height, 1 or more |

With it a program makes what is shown one pixel to a pixel: a picture of as many pixels as its
cells have, such as a graph, an image scaled once by the program, a QR code, or a mask (A.11).

The terminal sends it after its `Hello` on the connection the screen is on, once it knows the size,
and again whenever the size changes: another display, another zoom. A terminal whose cells are not a
whole number of pixels sends none. Until one has come the program doesn't know the size, and after a
`Move` it forgets it: the next part says its own.

### 4.3 Versions and features

| Bit | Feature | |
|---|---|---|
| 0 | `CARD` | §5.2 |
| 1 | `FENCE` | §5.3 |
| 2 | `PACE` | §5.4 |
| 3 | `ENCODED` | §5.5 |
| 4 | `CELLS` | annex A |
| 5 | `ELSEWHERE` | §3.1; from a terminal only |
| 6 | `SHAPES` | A.8; only with `CELLS` |
| 7 | `DRAW` | A.9; only with `SHAPES` |
| 8 | `TEXT` | A.10; only with `SHAPES` |
| 9 | `GLIDE` | A.8; only with `SHAPES` |
| 10 | `CELL` | §4.2: the size of a cell |
| 11 | `MASK` | A.11; only with `SHAPES` and `CELL` |
| 12 | `OVER` | A.12; only with `SHAPES` and `CELL` |
| 13 | `FAINT` | §6: a picture's faint cells |
| 14 | `AMONG` | A.13; only with `SHAPES` |

A feature is on when both `Hello`s have it (`ELSEWHERE`: when the terminal's has). Unknown bits are
ignored. New things come as features and as fields at the end of a message. The version changes only
when something here would come to mean something else, and a terminal that speaks version 3 SHOULD
speak 1 and 2 too.

**Version 2** has drawings of any size (A.9): a drawing area as large as the program asks for in
`Cells`, marks of 24 bytes that number their points in 32 bits, and no limit on either list. It is
spoken where both ends can: a program whose terminal answers 1 keeps to what version 1 says, and a
terminal gives a program of version 1 the limits it knows. An address still names 1, the version
every program knows; the program says in its `Hello` which it can.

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
- **P13.** When the terminal's card is another than the program's, or the terminal doesn't say which
  it has, the program SHOULD try the first ring on a graphics device made for the purpose, for T18
  holds the other way round as well. Between two programs on one card there is no need to. If a ring
  can't be used, it asks for kind 1.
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
  background. To put a picture in another's place without a gap, a program therefore writes the new
  one's cells only after the first `Free` or `Next` for it, and where cells go over a connection too
  (appendix A) it sends the placement no later than the picture's first frame.
- Ids are one space with kitty's images of the same screen: a picture of this protocol hides an
  image with the same id until it is dropped.
- Deleting a placement (`a=d`) takes the picture off the screen; only `Drop` or hanging up ends it.
- **Faint cells (`FAINT`).** Where a placeholder cell is faint (SGR 2 in the stream, bit 29 in cells
  over the connection), the terminal shows that cell's part of the picture at half its strength over
  the cell's background: what lies behind an open question. It goes cell by cell, for pictures of
  this protocol and for kitty's images alike, and holds for as long as the connection does. Without
  the feature or a connection the terminal MUST show faint cells as any others, for the program then
  sends a kitty image again at half its alpha; a picture of this protocol stays bright.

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

## Annex A. The screen in shared memory (`CELLS`)

An optional part, like `CARD`: on when both `Hello`s have it. A trial program drew with it; its
numbers stand in PICTURES.md, §7. No terminal has it yet.

A program that knows which cells of its screen changed writes them as escape codes, and the terminal
parses them, stores them and compares them once more. Here the program's screen lies in the ring
itself: it paints into one buffer, says which runs of cells changed, and whoever draws hands just
those to the graphics card.

It is a picture made of cells. Every buffer holds the **whole** screen, so a frame may be passed
over, and whoever in the terminal wants to read the screen finds all of it there. All messages use
picture 0.

- **P16.** Only for a program that has the alternate screen on (`ESC [ ? 1049 h`), and only while it
  has. Lines for the history are printed.
- **T29.** The terminal gives cells only to a program whose own terminal is this screen's pty. With
  `script`, a recorder or a multiplexer in between, the text has to go through them.
- **T30.** What it shows MUST be what it shows for the same cells printed: fonts and their
  fallbacks, ligatures, lines, selection, links, search, placeholder cells (§6). A terminal that
  can't leaves `CELLS` out of its `Hello`.
- **P17.** The other way stays complete: whatever a program shows here it can also print, and the
  screen is then the same.

### A.1 Which connection

What a screen *is* belongs to the part of the terminal that keeps it, what it *looks like* now to
the part that draws (§3.1).

- **The first connection** carries `Cells`, `Buffers`, `Refused`, `Gone` and `Drop`. The part behind
  it makes the buffers and hands them on to whoever draws. So a window that ends, or another that
  comes, costs no buffer.
- **`Frame` and `Free`** go over the connection the last `Move` brought; without one, or after it
  hung up, over the first.
- **T35.** A terminal with `CELLS` MUST take frames on the first connection too, also with
  `ELSEWHERE`. With nobody to draw it notes which buffer is the newest and frees the others.
- **P22.** When the connection for frames changes, every buffer is the program's again. It sends its
  newest screen there as a new frame of which all changed.
- **T39.** So a frame that still comes over the connection before holds no buffer: the terminal may
  show it if its number stands there after the copy too (A.3), and MUST NOT count its buffer as in
  use.
- **T40.** With `PACE` the terminal says of the screen what it says of a picture (§5.4), as picture
  0 and over the connection frames take: `Next` after a frame was shown, with the refresh of the
  screen its window is on by then, and when the screen comes back into view; `Hidden` when nobody
  sees it, also when it starts out that way. It goes on taking frames of a hidden screen and giving
  buffers back. A `Move` counts as coming into view: a new window that doesn't show the screen says
  so itself.
- **T41.** `Next` may also say how long before the time in it the terminal takes the newest frame,
  and so before each refresh after it: a frame that is there by then is shown at that refresh. It
  is less than a refresh, and counted from when the terminal is called to draw, not from when it
  did draw, which may be any time. A terminal that doesn't know says 0, as those did that came
  before this rule. Without a time (0) it says nothing.
- **P30.** After `Hidden` for picture 0 a program SHOULD NOT draw what only moves. What changed it
  writes at most four times a second, for a screen nobody looks at may still be read, by a search or
  another program. The last change MUST get out, also when nothing follows it, and at the next `Next`
  the screen as it is by then MUST come at once.
- **P31.** A program that keeps to the screen's rate works out the refreshes from the last `Next`
  and doesn't wait for another: one slower than the screen would halve its own rate, and a word that
  doesn't come would stop it. A refresh of 0 ends the one before, which may have been another
  screen's: the program keeps its own pace until it is told of one again. `Next` alone is no reason
  to draw (but for P30), nor to wake.
- **P32.** Where the terminal says how long before a refresh it takes a frame (T41), a program MAY
  begin its frames as late as they are still there by then, so that what the user does shows
  sooner. How long its frames take, and the way to the terminal, are its own to allow for. Whether
  it allowed enough shows by the frame that `Next` names. Where frames are missed however much it
  allows, it SHOULD begin them at the refreshes for a while, as it does with 0: that leaves them
  all the time there is.
- **P23.** A program MUST NOT leave its connections open to the programs it starts (close-on-exec):
  the terminal would not see it end.

### A.2 Messages

**`Cells`, 0x0005**, 32 bytes: "give me buffers for my screen". Again, with a new generation, when
the size changes.

| Offset | Size | |
|---|---|---|
| 8 | 4 | generation, as in `Picture` |
| 12 | 4 | columns |
| 16 | 4 | rows |
| 20 | 4 | buffers wanted; 0: as the terminal likes |
| 24 | 4 | version 2: bytes wanted for the drawing area (A.9); 0: the least |
| 28 | 4 | zero |

The answer is `Buffers` or `Refused`. In `Buffers`, kind is 4, width and height are columns and
rows, format is 1 (the cell of A.4), stride is at least 12 bytes a column, offset at least 16 (A.3),
and both are a multiple of 4. There are 2 to 7 buffers (with one there would be no whole frame while
the program writes the next, and none to free), and one more descriptor than buffers is attached:
the last is the store of texts (A.4), and its size follows at offset 64, 8 bytes. With `SHAPES`
two fields follow: at 72, 8 bytes, where the shape area lies in a buffer (A.8), behind the runs and
a multiple of 4; at 80, 4 bytes, how many records it has room for, 1 to 4096, then 4 zero bytes.
With `DRAW` two more follow: at 88, 8 bytes, where the drawing area lies in a buffer (A.9), behind
the shape area and a multiple of 8; at 96, 4 bytes, its size in bytes, then 4 zero bytes. The
message is 104 bytes then.
All of it is memory as in §5.1.

**`Frame`, 0x0006**, 64 bytes and 16 for each move. It takes the place of `Ready`.

| Offset | Size | |
|---|---|---|
| 8 | 4 | generation |
| 12 | 4 | buffer |
| 16 | 8 | frame: 1 or more, larger each time |
| 24 | 8 | when the program began it (§5.4); 0: not said |
| 32 | 4 | how many runs stand in the buffer |
| 36 | 4 | flags: 1 all of the screen changed, and there are no runs |
| 40 | 4 | the cursor's column |
| 44 | 4 | the cursor's row |
| 48 | 4 | 1 the cursor shows, in the shape set by escape code; 0 it doesn't |
| 52 | 4 | n: moves that follow, 0 to 64 |
| 56 | 8 | zero |
| 64 | 16 n | moves: first row, how many rows, by how many up (signed; below 0: down), zero, 4 bytes each |

`Free`, `Next`, `Gone` and `Drop` as for pictures.

- **P27.** A `Free` counts only for the frame it names. Around a `Move` a frame may be given back
  over both connections, and by the second time a later one can lie in that buffer.

### A.3 A frame

| In the buffer, at | Size | |
|---|---|---|
| 0 | 8 | the frame's number; 0 while the program writes here |
| 8 | 8 | the cursor: column, row, 1 if it shows, zero, 2 bytes each |
| *offset* from `Buffers` | rows x stride | the cells |
| behind the cells | rows x columns x 8 | the second plane (A.4) |
| behind that | 8 a run | runs: row, first column, how many columns, zero, 2 bytes each |

There is room for at least four runs a row. A program with more joins neighbours: a run may hold
cells that didn't change.

- **P18.** Before it touches a buffer, the program sets the number there to 0; when cells, runs and
  cursor are written, it sets the frame's number, and then sends `Frame`. One processor MUST see
  these in that order when another wrote them (release and acquire).
- **P28.** The cursor is written as one value of 8 bytes. It is the one in `Frame`, for whoever
  reads the screen without having been told of the frame: with `ELSEWHERE` that is the part of the
  terminal that copies the last one when the program ends (T34). For a frame that is shown, the one
  in `Frame` counts. A cursor that moves on its own is a frame with a number of its own, so the
  newest buffer always has the right one.
- **T38.** A cursor outside the screen is no error; it doesn't show.
- **P19.** Moves are taken first, in their order. A move turns its rows round: what leaves at one
  end comes in at the other. The runs then cover every cell that differs from the frame sent before.
  The first frame of a generation says that all of it changed.
- **T31.** A frame passed over still counts: its moves and runs are taken before its buffer is free,
  or the next one is drawn whole.
- **T32.** Runs and moves are copied, then cut to the screen's size; no value in a cell may lead out
  of a table. The same for a text in the store, whose length and bytes may change while they are
  read: the length is copied once and cut to the store's end, the bytes are copied, and only the
  copy is looked at for being UTF-8. A program that breaks P10 garbles its own screen and nothing
  else.
- **T33.** Frames MUST NOT pass through the part of the terminal that reads other screens' text.
  What they cost there would hold those up.

**Reading the screen** without the program's help, for a copy, a search, a new window: take the
buffer with the largest number, copy the rows wanted and the cursor, look at the number again. If it
changed, once more from the start. After a few times in vain the terminal keeps the next `Free` back
until it has read; for a few milliseconds, not longer.

### A.4 A cell

12 bytes, three numbers of 4.

| Offset | |
|---|---|
| 0 | text colour: `0xFFFFFFFF` the default, 0 to 255 the palette, `0x40000000` + red x 65536 + green x 256 + blue; any other value is read as the default |
| 4 | background, the same |
| 8 | the character and its look, below |

| Bits | |
|---|---|
| 0–20 | a Unicode scalar value |
| 21 | a picture's cell: bits 10–19 its row and 0–9 its column in the picture, the text colour its id (§6) |
| 22 | the right half of the wide character before it; bits 0–20 say nothing |
| 21 and 22 | both: bits 0–20 are the place in the store of what stands here, in units of 8 bytes |
| 23–30 | bold, struck out, italic, underline, double underline, curly underline, faint, blinking |
| 31 | the second plane has more about this cell |

Bits 26 to 28 are one line under the text: curly goes before double, double before straight, and
each of them is a line without the others too. A line has the text's colour unless the second plane
names another.

A character is as wide as the cells say. The two sides needn't agree on a table of widths.

The second plane has 8 bytes a cell, looked at only where bit 31 is set: the underline's colour (4
bytes, as above), then bits 0–20 the place in the store of a hyperlink's address (0: none), 21 a
dotted line under the text and 22 a dashed one, each a line without bits 26 to 28 too and instead of
theirs, 23 a line above, 24 hidden, 25 reversed, and with `SHAPES` 26 and 27 (A.8). An address that is longer than 8192 bytes, isn't
UTF-8 or has a control character in it links to nothing.

**The store** holds characters made of several code points, addresses, and with `MASK` masks (A.11):
a length (4 bytes), then as many bytes, filled up to a multiple of 8. A character and an address are
UTF-8, a mask is bytes of any value. Place 0 stays empty. All buffers share it, the
program only ever adds to it, and when it is full asks for a new generation.

### A.5 Beside the text stream

Both ways are open at once, and neither waits for the other. This is what makes their order plain:

- The terminal shows the cells while the alternate screen is on. A frame that comes before it is on
  is kept until then; when it goes off, the ordinary screen is back at once.
- What is printed meanwhile goes into the terminal's own alternate screen, unseen. Modes, title,
  clipboard and questions work as always. That holds for another program's text too: on an ordinary
  screen it lies on top of the program's until that happens to paint there, so nobody can count on
  it. A program that wants text of others to be seen shows it itself, or leaves the alternate
  screen.
- **P20.** Before a program leaves the alternate screen for a while (stopped, or an editor started),
  it says `Drop`, and asks anew when it is back. A frame from before then never shows.
- **T34.** On `Drop`, or when the program hangs up, the terminal copies the last whole frame into
  its own alternate screen, with the cursor beside it (A.3), and shows that. While a program has
  cells, the terminal takes text in like this, each time: it reads the pty, **then** looks at the
  *first* connection for a `Drop` or a hang-up, and only then parses what it read. The other way
  round, a `Drop` and the text after it could both come between the look and the reading. So what a
  program prints after its `Drop`, or a shell after a crash, lands on the screen the program left:
  on Linux a program's connections are closed before its parent hears that it ended. Text from
  before the `Drop` that was read along with it lands there too.
- **T37.** A program stopped from outside (`SIGSTOP`) can't say `Drop`. So when the terminal has
  read text and the pty's foreground process group is no longer the one the program is in, it copies
  the last whole frame as in T34 and shows its own screen, but the program keeps its buffers: its
  next `Frame` shows the cells again. A terminal that can't tell the group shows no prompt until the
  program ends or goes on.
- **P21.** To go on with escape codes, after `Gone` or by its own choice, the program writes its
  whole screen, then a question every terminal answers (`ESC [ c`), and after that answer says
  `Drop` with 1 at offset 12: the terminal's own screen is up to date, nothing is copied. Nothing
  flickers.
- **P29.** When the terminal hangs up while it shows cells, or at any time after a `Drop` with 1,
  the program prints its whole screen once more. The terminal may have gone before it read that
  `Drop`, and have copied the last frame over what was printed (T34).

### A.6 A new size

The program hears of it as always, and sends `Cells`. Until the first frame of the new generation
the terminal shows the last one unscaled, cut off or with room left.

- **T36.** Each generation gets memory of its own, never used before, so every frame number in it is
  0 until the program writes one. The terminal keeps the old buffers until it has taken in the first
  frame of the new generation: until then the last whole frame, for T34 and for whoever reads the
  screen, is in them, and the program may still be painting there.
- **P26.** While it waits for an answer to `Cells`, a program asks for no further size. When the
  answer is there and the size has changed again, it asks for the newest one. So dragging a window's
  edge makes no more buffers than the program can follow.

### A.7 A frame, start to end

```
program                                     terminal
  ESC [ ? 1049 h     ───── text stream ────▶
  the first frames as escape codes
  Cells(gen 1)       ──────────────────────▶
                     ◀──────────────────────  Buffers(0, gen 1) + 2 buffers, the store
  paints buffer 0
  Frame(0, #1, all)  ──────────────────────▶  from here on it shows the cells
                     ◀──────────────────────  Free(0, #1), as soon as the cells are copied
  brings buffer 1 up to date
  paints buffer 1, compares it with buffer 0
  Frame(1, #2, runs) ──────────────────────▶
  …
  Drop(0)            ──────────────────────▶
  ESC [ ? 1049 l     ───── text stream ────▶
```

### A.8 Shapes (`SHAPES`)

A shape changes how cells look, never which cells there are. The terminal paints, in this order:
the screen's ground; the records, in their order; the grounds of the cells that are not marked and
not of the default colour; the characters of the cells not marked for them, and the masks (A.11),
which are records but lie here; the cursor; and last the pictures over the cells (A.12), records too.

In the second plane, bit 26 says that a shape stands for the cell's ground, which is then not
painted from the cell, and bit 27, only ever with 26, that one stands for its character too; in a
picture's cell (§6) the part of the picture is the character. A terminal without `SHAPES` ignores both. What it keeps of a screen as ordinary cells, when the
program ends or dies, has neither.

The area holds a count (4 bytes), 4 zero bytes, and that many records of 40 bytes. It is written
between the two writes of the frame's number (P18), every buffer holds the whole list, and a list
that differs is a frame even when no cell does. Runs say nothing of shapes: the terminal compares
the list with the one before, by key.

| at | size | |
|---|---|---|
| 0 | 8 | column, row (i16), columns, rows (u16) |
| 8 | 4 | kind (1 box, 2 shadow, 3 line, 4 ground, 5 stroke; 6 drawing, laid out in A.9; 7 text, A.10; 8 scroll area, laid out below; 9 mask, A.11; 10 picture over the cells, A.12; 11 picture among the shapes, A.13), flags, radius, line width, a byte each; radius and width in quarter pixels |
| 12 | 4 | inset left, top, right, bottom, in sixteenths of a cell; stroke: its first end, x and y (i16) |
| 16 | 12 | fill, line colour, second fill, encoded as a cell's colour; stroke: the third word is its other end, x and y (i16) |
| 28 | 4 | box: the first column of the gap in its upper line and the gap's width (u16); shadow: blur in pixels and strength (u8), 2 zero bytes |
| 32 | 4 | fade in milliseconds (u16), alpha of the fill, alpha of the line |
| 36 | 4 | 1: the text fades too (u8), zero, key (u16) |

A shadow blurs 32 pixels at most. The terminal MAY leave shadows out once those before them
cover eight screens, each counted as its box with 2.25 times its blur added on every side.

Flags: 1, 2, 4 and 8 that the left, top, right or bottom side was cut away, where there is no
corner and no line; 16 a strip in the line's colour down the left side; 32 the fill goes from the
first colour at the top to the second at the bottom; 64 a line that runs down, not across; 128 it
glides (below).

A gradient runs over the box the record says, less its insets. A program that cuts such a box at
the top or bottom gives the two colours the whole box has at the cuts, so what is left looks as
it did. The colours are mixed in sRGB values, evenly from top to bottom.

A record with a fade says where to go from what is shown, in that time, if the list before had a
record of the same key, kind, place and size; any other is there at once. A terminal may leave out
the fading of the text.

A stroke goes straight from its first end to its other, in sixteenths of a cell from the area's
first corner, in the line's colour and as wide as the line width, with round ends; two equal ends
make a dot. Only what lies in the area is drawn, and an end may lie outside it.

**Gliding (`GLIDE`).** The program says what scrolled and what changed its place, once, with the
frame that has the new state; the terminal shows the way there at its own pace. Without `GLIDE` a
program sends neither flag 128 nor kind 8.

A record of the kinds 1 to 5 with flag 128 is known by its key and kind alone, wherever it was. If
the list before had one with the flag too, its rectangle goes from where it is shown to where it now
is in the time of its fade, and its colours with it; with a fade of 0 it is there at once. A program
gives a key with this flag to one record of a kind in a list.

A **scroll area** is a record that paints nothing. It says that its rectangle is a window onto rows
of something longer, and which of them is the first one in it:

| at | size | a scroll area |
|---|---|---|
| 0 | 8 | column, row (i16), columns, rows (u16), as in every record |
| 8 | 4 | kind 8, flags: 1 at once; 2 zero bytes |
| 12 | 4 | offset: the row of the content that stands in the rectangle's first row (i32) |
| 16 | 16 | zero |
| 32 | 4 | the time to glide in milliseconds (u16), 2 zero bytes |
| 36 | 4 | zero (u16), key (u16): the same for one scrolling thing from frame to frame |

- The offset is absolute, so a frame passed over loses nothing. The terminal compares it with that
  of the frame it last **drew** for the key; the difference is how many rows the content went up
  (below 0: down). The cells are those of the new place, the same as without the record. The time
  says about how long the way may take; the terminal chooses how it slows down.
- The rectangle holds only what scrolls. A header that stays, a scrollbar or a frame lies outside.
- What is in the rectangle goes along: cells, and records that lie wholly in it. A record that
  reaches out of it stands.
- One with flag 128 goes along too if it is new or if the rows took it to its new place: its old
  one, moved by the difference. So the mark of a row stays on it when the wheel turns. Any other
  goes from its old place on the screen to its new one: the mark that stays at the lower edge
  stands still while the list moves up under it. Where the rows are shown at once, so is what went
  with them.
- The terminal shows the frame at once, without a glide, where the key is new, the rectangle or the
  screen has another size or place, the flag says so, the offset changed by more rows than the
  rectangle has, or fewer than half of the rows that stayed in it have the cells they had, taken
  along by the difference. Rows that are blank on both sides are not counted there, and with none
  left to count it doesn't glide.
- The area stays in the list while nothing moves. One that is gone, and comes back, is new.
- While a glide runs, a place the terminal reports to the program (the pointer) is the cell that
  is **seen** there, not the one that will be. A press on a row that has already left ends the glide
  and is not reported.
- A program leaves the record out where anything else lies over the rectangle: the cells are one
  layer, and what lies over would go along. Only a picture over the cells (A.12) doesn't: it is no
  part of them. Scroll areas don't overlap; a terminal skips one that
  overlaps one before it, and all after the 64th.

**Limits.** The terminal copies the list before it looks at it, clamps every number, cuts every
shape to the screen, skips kinds it doesn't know, and draws no more once the areas of those drawn
add up to eight screens. A scroll area counts for nothing there.

### A.9 Drawings (`DRAW`)

A drawing is lines, discs and rings at any angle and size, in the program's own coordinates, which
the terminal draws at the screen's pixels with smooth edges. What it is made of lies in the
**drawing area** of a buffer; where it shows, and how it is seen, stands in a record of the shape
list (A.8), kind 6. So it lies in the order of the list: over the records before it, under those
after it, and under the grounds and characters of the cells. A cell over a drawing that is to let
it show says that a shape stands for its ground (bit 26, A.8).

**The record**, 40 bytes:

| at | size | |
|---|---|---|
| 0 | 8 | column, row (i16), columns, rows (u16), as in every record |
| 8 | 4 | kind 6, flags 0, the number of its header, 0 to 7, then 0; a byte each |
| 12 | 8 | where the drawing's point (0, 0) lies, in **cells** right of and below the first corner of the record's rectangle: two f32 |
| 20 | 4 | zoom: f32, units of the screen for one unit of the drawing |
| 24 | 4 | tint: a colour, encoded as a cell's; the default is the screen's default background |
| 28 | 4 | zero |
| 32 | 4 | zero (u16), how far every mark's colour goes to the tint, 0 to 255, zero; a byte each but the first |
| 36 | 4 | zero (u16), key (u16) |

A **unit** of the screen is half a cell's width, across and down. So the point (x, y) of a drawing
is shown x · zoom · w/2 + ox · w pixels right of the rectangle's first corner and
y · zoom · w/2 + oy · h below it, with w and h the cell's size and (ox, oy) the record's numbers.
A disc is round whatever the font. Only what lies in the rectangle is drawn. A program that cuts the
rectangle at its left or top takes the cells cut away off ox and oy, and so does a terminal that
cuts it at the screen's edge: nothing moves when a panel is cut.

**The area** begins with 8 headers of 32 bytes, then holds point lists and mark lists wherever the
program puts them. A terminal gives the area at least 1,573,120 bytes: the headers, one point list
and marks at the limits of version 1 (below). A program whose lists still don't fit, as two long point
lists may not, sends the marks that do, in their order, with the points those name.

| at | size | a header |
|---|---|---|
| 0 | 4 | where its points are, in bytes from the area's start, a multiple of 8 |
| 4 | 4 | how many points |
| 8 | 4 | the version of that point list |
| 12 | 4 | where its marks are, a multiple of 4 |
| 16 | 4 | how many marks |
| 20 | 4 | the version of that mark list |
| 24 | 8 | zero |

A **point** is x and y, f32: 8 bytes. A **mark** is 20 bytes; `a` and `b` are places in the point
list of its header, from 0:

| at | size | |
|---|---|---|
| 0 | 2 | `a` |
| 2 | 2 | `b` |
| 4 | 4 | colour, encoded as a cell's; the default is the screen's text colour |
| 8 | 2 | size, in 1/16 unit |
| 10 | 2 | extra, in 1/16 unit |
| 12 | 2 | low, in 1/256 |
| 14 | 2 | high, in 1/256; 65535: no upper bound |
| 16 | 1 | kind: 1 line, 2 disc, 3 ring |
| 17 | 1 | alpha: 0 nothing, 255 solid |
| 18 | 1 | soft: how far beyond its edge the colour fades to nothing, in 1/8 unit; 0: sharp |
| 19 | 1 | 1: a line that goes on from the mark before it; else zero |

The **measure** of a mark, in units, is size · f + extra, where f is the zoom, but no more than high
and then no less than low. With low and high 1 (256) it stays as it is however near one looks; with
low 0 and no upper bound it grows with the drawing.

- **Line:** from point `a` to point `b`, the measure wide, with round ends.
- **Disc:** around point `a`, the measure its radius. `b` is zero.
- **Ring:** a circle around point `a`, the measure its radius; `b` is the width of its line in
  1/16 unit, which the zoom leaves alone.

Marks are drawn in their order, each over those before, source over. A line or edge thinner than a
pixel is drawn a pixel wide and fainter, so that it doesn't shimmer.

**Lines that go on.** A curve, or a line that changes its colour on the way, is many lines one behind
the other in the list. Each but the first says with a 1 at 19 that it goes on from the mark before it;
it does where that is a line whose `b` is this one's `a`, and else the 1 means nothing. Then

- where the two meet, a pixel is painted by the nearer one alone, so that a line that lets something
  through is as bright at its joints and in its bends as between them;
- the colour and the alpha go from those of the mark before, at `a`, to its own, at `b`. One with
  alpha 0 is not seen itself, but the next one comes out of it;
- a terminal that moves a straight line to whole pixels leaves these where they are, or a piece would be
  moved away from the next.

A terminal need not look further along the line for a nearer piece than some times its width. One that
doesn't know the 1 draws each piece in its own colour and with its round ends.

**Sharing.** Headers may name the same lists: a second drawing with the same camera, for a ring that
pulses, names the first one's points and has a few marks of its own, and pulsing it sends nothing of
the big one. Records may name the same header.

**Versions.** A list is known by where it lies and its version, and a mark list and a point list by
themselves, not by the drawing that uses them. Within one generation a program MUST NOT use a version
a second time for lists at one place that differ, in count or in any byte; headers that name the same
place give the same count and version. A terminal copies a list only when it has none of that place
and version, and forgets every copy at a new generation and at another program.

**Room** (version 2). A program whose lists don't fit the area asks for a larger one: `Cells` with
a new generation and the bytes it wants, at any time, the size of its screen as before. The terminal
gives as near to that as it can, at least 1,573,120 bytes and at most 128 MiB, and the frame before
stays up until one has come in the new buffers, as at a new size. It may answer `Refused`: the
program keeps the buffers it has and draws what doesn't fit them another way, in braille as a rule.
It SHOULD NOT ask for as much again.

**Writing.** Headers and lists are written between the two writes of the frame's number (P18), and
every buffer holds all that its records need: a program may leave a list alone only where that
buffer holds that version of it already. A change of a list alone is a frame, like a change of the
shapes.

**Wide marks** (version 2). A header whose number at 24 is 1 has marks of 24 bytes: `a` and `b` of
4 bytes each at 0 and 4, and the rest of the mark as above, 4 bytes further on. A program writes
them where the terminal answered 2 in `Hello`, and 20-byte marks and a 0 at 24 elsewhere. A ring's
`b` is the width of its line, as before.

**Limits.** The terminal copies what it reads before it looks at it, and:

- skips a header whose lists don't lie wholly in the area, or, with 20-byte marks, that has over
  32,768 points;
- draws at most 8 records of kind 6, and at most 65,536 marks of 20 bytes for them all together; of
  wide marks, as many as there are;
- copies no more than twice the area's size for all the lists of a frame, so lists laid over one
  another don't make it take many times the area;
- skips a record whose origin or zoom is not finite or whose zoom is not above 0;
- skips a mark that names a point past its list, or one that is not finite;
- cuts a measure, with soft added, to 512 logical pixels, and the width of a line or ring to 64;
- may stop drawing marks, the last ones first, where all of them together would paint some hundreds
  of screens: a program can't keep the card painting without end. A drawing of very many small marks
  is never near that;
- leaves a record out where the card has no room for its lists. The program is **not told**: it has
  had its buffers, and the rest of the frame is shown.

A record of kind 6 is not counted in the eight screens of A.8.

### A.10 Free text (`TEXT`)

A line of text that stands at a place finer than the cells: a label beside a point of a drawing, a
number at a chart's axis, a name in a diagram's box.

**The cells have it too.** The program writes the text into the cells nearest to its place, as it
would on any terminal, and marks those cells with bits 26 and 27: the terminal does not paint their
ground or character, and paints the record's text instead. Copying, selecting, searching and
whoever reads the screen go by the cells. Without the feature the program sends no such record and
leaves the cells unmarked. Since bit 26 takes the cell's ground too, a program marks only cells
whose ground is the screen's default or a shape's.

**The record**, 40 bytes, kind 7:

| at | size | |
|---|---|---|
| 0 | 8 | column, row (i16), columns, rows (u16): what the text is cut to |
| 8 | 4 | kind 7, flags, 0, 0; a byte each. Flags: 0 the text begins at x, 1 its middle is at x, 2 it ends there; 4: bold |
| 12 | 8 | x, y: f32, in **cells** right of and below the first corner of the rectangle; y is the top of the line |
| 20 | 4 | the text's place in the store (A.4), in units of 8 bytes |
| 24 | 4 | colour, encoded as a cell's; the default is the screen's text colour |
| 28 | 6 | zero |
| 34 | 1 | alpha: 0 nothing, 255 solid |
| 35 | 3 | zero |
| 38 | 2 | key |

It is painted in the terminal's font, at the cells' size, one cell high, at the screen's pixels or
finer, and in its turn in the list: over the records before it and under those after it. It is of
the same frame as everything else in the list, so it keeps its place beside a drawing's point. A
program that cuts the rectangle at its left or top takes the cells cut away off x and y, as for a
drawing.
Every character is as wide as the cells it takes on the grid, a wide one two, so a text is exactly
its columns wide: the program centres it and looks for overlaps without asking.

**Limits.** The terminal copies the record and then the string before it looks at them. It skips a
record whose x or y is not finite, or whose text is empty, longer than 256 bytes, not UTF-8 or has a
control character. It draws at most 1,024 records of kind 7, and no more once their texts add up to
32,768 bytes. They are not counted in the eight screens of A.8.

### A.11 Masks (`MASK`)

A small picture of one colour, given as how much of each pixel it covers, that stands for some
cells' characters: a mark in a gutter, a node's sign in a diagram, a file manager's sign of a kind,
a logo. The terminal paints it one pixel to a pixel, so its thin lines are as sharp as whoever made
it drew them.

**The cells say the same without it.** The program writes into the mask's cells what stands for it
on a terminal without `MASK`, a character or blanks, and leaves them unmarked. Copying, selecting,
searching and whoever reads the screen go by the cells.

**The record**, 40 bytes, kind 9:

| at | size | |
|---|---|---|
| 0 | 8 | column, row (i16), columns, rows (u16): the cells it stands for |
| 8 | 4 | kind 9, flags 0, 0, 0; a byte each |
| 12 | 4 | x, y (i16): where the mask's first pixel lies, in pixels right of and below the first corner of the rectangle |
| 16 | 4 | width, height (u16) of the mask in pixels |
| 20 | 4 | the mask's place in the store (A.4), in units of 8 bytes |
| 24 | 4 | colour, encoded as a cell's; the default is the screen's text colour |
| 28 | 4 | the width and height (u16) of the cell it was made for |
| 32 | 2 | zero |
| 34 | 1 | alpha: 0 nothing, 255 solid |
| 35 | 3 | zero |
| 38 | 2 | key |

The mask's entry in the store has width x height bytes, row after row from the top, each how much of
its pixel is covered: 0 nothing, 255 all of it. What is painted is the record's colour at that
coverage times the alpha, the coverage as given: no gamma, contrast or hinting as for text.

**When it is painted.** Only if the record's cell size is the size of this screen's cells now, the
one of `Cell` (§4.2). Then the mask is painted where the characters are, over the grounds, cut to
the rectangle, and the characters of the rectangle's cells are not painted; their grounds and the
lines under and through them are. Otherwise the record is skipped and the characters show, as after
the display or the zoom changed and before the program made its masks anew. A block cursor shows its
cell as it is: the character, and no mask there.

A mask goes along with a scroll area (A.8) like any record that lies wholly in it, and flag 128 says
nothing for it. A program leaves the record out as soon as something else is written into its cells
or lies over them, as the mask would hide it. A program that cuts the rectangle at its left or top
takes the pixels of the cells cut away off x and y, and so does a terminal that cuts it at the
screen's edge.

**Limits.** The terminal copies the record and then the mask before it looks at them. It skips a
record whose width or height is 0 or above 256, whose entry doesn't lie in the store or has another
length than width x height. It draws at most 1,024 records of kind 9. They are not counted in the
eight screens of A.8. A place in the store holds the same bytes for a whole generation, so a mask
needs copying only once.

### A.12 Pictures over the cells (`OVER`)

A picture that lies over everything the screen shows, at any pixel, with see-through edges: what a
pointer drags along, a hint with a picture, a small video over a page, one picture that fades into
another. A picture in cells (§6) takes the place of what those cells say; this one takes nothing away.
Beside a slanted edge the page goes on in the same cell.

It is a picture of this protocol, sent over the screen's connection like any other (§4, §5). It needs
no placement: the record says where it stands. The same picture may stand in cells too, and in
several records.

**The record**, 40 bytes, kind 10:

| at | size | |
|---|---|---|
| 0 | 8 | column, row (i16), columns, rows (u16): the cells it may be seen in |
| 8 | 4 | kind 10, flags 0, 0, 0; a byte each |
| 12 | 4 | x, y (i16): where the picture's first corner lies, in pixels right of and below the first corner of the rectangle |
| 16 | 4 | width, height (u16): how large it is shown, in pixels |
| 20 | 4 | the picture's id |
| 24 | 4 | zero |
| 28 | 4 | the width and height (u16) of the cell that these pixels were counted with |
| 32 | 2 | zero |
| 34 | 1 | alpha: 0 nothing, 255 as the picture itself is |
| 35 | 3 | zero |
| 38 | 2 | key |

**When it is painted.** Last, over the characters, the masks and the cursor, in the order of the list,
cut to the rectangle. Pixels are the display's, those of `Cell` (§4.2); a picture shown as large as it
is stands one pixel to a pixel. Where the screen's cells have another size by now, the terminal shows
place and size in proportion. If it has no frame of that picture, or no picture of that id, it paints
nothing there, and paints it as soon as the first frame has come.

The cells under it keep what they say and are painted as if it were not there: copying, selecting,
searching and the mouse go by them. A record that moves is a frame in which no cell differs.

It stays where the record says while a scroll area (A.8) under it glides, and doesn't go along.

A program without `OVER` in the terminal's answer puts the picture into cells (§6), or does without.
With it the cells hold nothing that stands for the picture: a terminal whose user can turn shapes off
still paints these, or doesn't offer `OVER`.

**Limits.** The terminal copies the record before it looks at it. It skips one whose width, height, cell
width or cell height is 0, and draws at most 16 records of kind 10. They are not counted in the eight
screens of A.8. A program that cuts the rectangle at its left or top takes the pixels of the cells cut
away off x and y, and so does a terminal that cuts it at the screen's edge.

### A.13 Pictures among the shapes (`AMONG`)

The characters of the cells are painted after every shape, and a picture in cells (§6) with them. So
nothing of the list can lie on one: a box's round corner over a picture would show the ground, not the
picture, and its shadow would end where the picture begins. This record paints the same part of the
picture as those cells would, but in the list's order. What comes after it lies on it.

**The record**, 40 bytes, kind 11:

| at | size | |
|---|---|---|
| 0 | 8 | column, row (i16), columns, rows (u16): the cells it fills |
| 8 | 4 | kind 11, flags: 1 faint; 0, 0; a byte each |
| 12 | 4 | column, row (u16): the cell of the picture's placement that stands in the first of them |
| 16 | 4 | zero |
| 20 | 4 | the picture's id |
| 24 | 16 | zero |

It is painted as cells with that id and those columns and rows of the placement are (§6): the same
place, the same size, and with the flag as faint as faint cells are. If the terminal has no frame of
that picture, or no picture of that id, it paints nothing there, and paints it as soon as the first
frame has come. In a scroll area (A.8) it goes along as every record does.

The cells themselves stay what they are, a picture's cells or those of the box that lies there, marked
with 26 and 27 (A.8). So copying, selecting and the mouse go by them as before, and a terminal whose
user can turn shapes off paints them itself. A program without `AMONG` in the terminal's answer sends
no such record and marks no picture's cell: the box then takes whole cells away from the picture.

**Limits.** The terminal copies the record before it looks at it and draws at most 256 records of
kind 11. Their areas count in the eight screens of A.8. A program that cuts the rectangle at its left
or top adds the cells cut away to column and row, and so does a terminal that cuts it at the screen's
edge.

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
