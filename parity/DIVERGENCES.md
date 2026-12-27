# Where the port answers differently, on purpose

An entry: what differs, why, the test that pins it, who agreed.

## A tab or control character left of column 0 is not painted

`Render/CellBuffer.cs:296` (tabs) and `:319` (other controls): with a caller clip that starts at
a negative x and no buffer clip set, `WriteTextClipped` writes these cells at x < 0, which is the
end of the row above (on row 0 it throws). A bug in the C#: the port drops the cells.

Pinned by `a_tab_or_control_left_of_column_0_paints_nothing_there` (render/buffer.rs); the buffer
parity test changes exactly those calls (`csharp_writes_left_of_zero`). Agreed by the overseer.

## Lone surrogates

The C# takes any UTF-16 text and writes `?` for half a surrogate pair
(`Render/CellBuffer.cs:279`). Rust's `str` cannot hold one, so there is nothing to answer.

No test can feed one to the port. Agreed by the overseer.

## `MoveRows` with a bottom edge past `i32::MAX` does nothing

`Render/CellBuffer.cs:177`: with `rect.Y >= 1` and a height near `int.MaxValue`, the bottom edge
wraps negative, the count of rows to move wraps back to a huge positive one, and `AsSpan`
throws. The port moves nothing, as the C# `FillRect` does with such a rect.

Pinned by `move_rows_with_a_bottom_edge_past_the_largest_number_does_nothing` (render/buffer.rs);
the buffer parity test moves by 0 in exactly those calls (`csharp_move_overflows`).

## Text at column `int.MaxValue` paints nothing

`Render/CellBuffer.cs:344` (and `:319`): `cx + w` wraps negative, passes the edge check and the
C# indexes past the array, throwing. The port paints nothing.

Pinned by `text_at_the_largest_column_paints_nothing` (render/buffer.rs); the buffer parity test
writes such text at column 1000000 instead.

## No leftover `Low` in a cell that has no use for it

`Render/CellBuffer.cs:300`, `:323`, `:359`: tabs, control characters and a wide character's pad
are written over a cell without clearing `Low`, so the low half of an earlier narrow character
past U+FFFF can stay behind. Nothing reads it, but the C# compares it: such a cell differs from
one that looks the same, and the diff may send it again. The port has no such leftover.

The buffer parity test reads `Low` only after a high surrogate (parity/oracle/Buffer.cs).
