# Where the port answers differently, on purpose

An entry: what differs, why, the test that pins it, who agreed.

## A tab or control character left of column 0 is not painted

`Render/CellBuffer.cs:296` (tabs) and `:319` (other controls): with a caller clip that starts at
a negative x and no buffer clip set, `WriteTextClipped` writes these cells at x < 0, which is the
end of the row above (on row 0 it throws). A bug in the C#: the port drops the cells.

Pinned by `a_tab_or_control_left_of_column_0_paints_nothing_there` (render/buffer.rs); the buffer
parity test changes exactly those calls (`csharp_writes_left_of_zero`). Agreed by the overseer.

## A tab left of column 0 stops at a column divisible by 8

`Render/CellBuffer.cs:293`: `(cx / 8 + 1) * 8` rounds toward zero, so from a negative column that
is not itself a stop the tab ends 8 columns too far right, and the text after it (scrolled left)
jumps. A bug in the C#.

Pinned by `a_tab_left_of_column_0_stops_at_a_column_divisible_by_8` (render/buffer.rs); the buffer
parity test writes exactly those tabs as the control characters that reach the right stop
(`csharp_tabs`).

## Lone surrogates

The C# takes any UTF-16 text and writes `?` for half a surrogate pair
(`Render/CellBuffer.cs:279`). Rust's `str` cannot hold one, so there is nothing to answer.

No test can feed one to the port. Agreed by the overseer.

## A rect whose far edge is past `int.MaxValue` reaches to the end

`Layout/Primitives.cs:40` and `:41` (`Rect.Right`, `Bottom`, and so `Contains`),
`Render/CellBuffer.cs:39`, `:134`, `:175`, `:199` and `Render/RenderClip.cs:10`: `x + w` and
`y + h` wrap negative, so `SetClip`, `BlitFrom`, `FillRect` and a text clip paint nothing, and
`MoveRows` overflows again counting its rows and throws; such a rect contains nothing. The
port's sums stop at `int.MaxValue` (and at `int.MinValue`).

Pinned by `a_rect_reaching_past_the_largest_number_reaches_to_the_end` (render/buffer.rs) and
the tests of `geom`; the buffer parity test shortens exactly such rects to end at `int.MaxValue` (`fit`).

## Text at column `int.MaxValue` paints nothing

`Render/CellBuffer.cs:344` (and `:319`): `cx + w` wraps negative, passes the edge check and the
C# indexes past the array, throwing. The port paints nothing.

Pinned by `text_at_the_largest_column_paints_nothing` (render/buffer.rs); the buffer parity test
writes such text at column 1000000 instead.

## No leftover `Low` in a cell that has no use for it

`Render/CellBuffer.cs:300`, `:323`, `:359`: tabs, control characters and a wide character's pad
are written over a cell without clearing `Low`, so the low half of an earlier narrow character
past U+FFFF can stay behind. Its drawing never reads it (`Testing/Bench.cs:238` and `:276`, which hash and
compare a screen, do), but the C# compares it: such a cell differs from one that looks the same,
and the diff may send it again. The port has no such leftover.

Pinned by `nothing_is_left_behind_under_a_tab_or_a_pad` (render/buffer.rs); the buffer parity test
reads `Low` only after a high surrogate (parity/oracle/Buffer.cs).
