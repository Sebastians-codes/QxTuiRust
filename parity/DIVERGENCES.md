# Where the port answers differently, on purpose

An entry: what differs, why, the test that pins it, who agreed. C# paths are under
`parity/.ref/src/QxTui`. The user's rule: a bug in the C# is fixed here, not copied.

## Layout

- **Growers that all reach their maximum** (`Layout/LayoutNode.cs:397`). The loop handing out the
  remainder cells never ends when no child may take one: a row of 33 with three growing children
  capped at 14, 14 and 4 hangs the C#. The port leaves the cells and says so
  (`Layout::stalled`). Parity leaves out the scripts that stall.
  Test: `growers_that_all_reach_their_maximum_leave_the_rest`.
- **Sums past an `i32`** (`Layout/LayoutNode.cs:320` and the other sums there and in
  `Layout/Placement.cs`). They wrap: two children `int.MaxValue` wide add up to -2 cells and are
  packed out of the row. The port saturates. Parity uses no sizes that add up that far.
  Test: `sizes_past_an_i32_do_not_come_round`.
- **A negative viewport or screen** (`Layout/LayoutNode.cs:202`, `Layout/Placement.cs:13`).
  `Math.Clamp` throws. The port gives an empty rect. Parity uses none.
  Test: `a_negative_viewport_gives_an_empty_root`.
- **SpaceAround with collapsed children** (`Layout/LayoutNode.cs:450`). The free cells are
  divided by all children, collapsed ones included, though those take no share: two 4-wide in
  20 sit at 3 and 13, with a collapsed third at 4 and 12. The port divides among those that show.
  Parity leaves out the scripts where a node packs this way with cells to spare.
  Test: `space_around_shares_among_the_children_that_show`.
- **Moving a child** (`Layout/LayoutNode.cs:182`). `Add` leaves a child in its old parent's list
  too, and `Remove` leaves its `Parent` set. `Layout::append` moves it and `detach` forgets the
  parent. The oracle removes before it adds, and checks membership where it asks for siblings.
  Test: `append_moves_a_child_and_detach_forgets_its_parent`.

## Animation

- **A looping or reversing transition of no length** (`Animation/AnimationScheduler.cs:156`)
  writes NaN from the first tick on and never ends. The port writes the target and ends it.
  Parity gives repeating transitions at least one step of time.
  Test: `a_repeat_of_no_length_ends_at_its_target`.
- **A timer's count** (`Animation/AnimationScheduler.cs:124`) goes through a `float`, so past
  2^24 it is rounded (19 days at 100 ms). The port's is exact; parity rounds it the same way
  before comparing. Test: `a_timer_counts_exactly`.
- **A timer without an interval** (`Animation/AnimationScheduler.cs:156`) fires once with
  `long.MaxValue`. The port's never fires, as `NextDiscreteDeadline` already assumes. Parity
  makes none. Test: `a_timer_without_an_interval_never_fires`.
- **A size snapped off screen** (`Animation/Eased.cs:21`). `Follow` without a scheduler snaps
  but leaves the glide running, which then writes over it for good. The port's `follow` cancels
  it; the oracle calls `Reset` first. Test: `a_size_snapped_off_screen_stays`.
- **A sampler with interval 0** (`Core/SmoothedSampler.cs:43`). Value and phase are 0/0, NaN.
  The port shows the last sample. Parity uses no interval of 0.
  Test: `a_sampler_without_an_interval_shows_the_last_sample`.

## Signals

- **A NaN inside a larger value** (`Reactive/Signal.cs:29`). The C# compares field by field, NaN
  equal to NaN; the port knows a NaN only when it is the whole value, and tells subscribers
  again when such a value is set to itself. Parity's signals hold plain floats.

## Keys and terminal

- **A character past U+FFFF is one `KeyEvent`.** C# holds a UTF-16 unit per key, so an emoji,
  typed or sent by the kitty protocol, is two events (its surrogate halves); the port's `ch` is a
  `char` and holds it whole. The keys oracle joins a high half directly followed by its low half,
  same modifiers and event kind, and nothing else. A half alone never becomes a key on either
  side. Pinned by `emoji_cut_between_reads_and_with_modifiers` (parity) and
  `a_character_past_the_bmp_is_one_key`, `surrogate_code_points_never_become_keys`
  (`terminal/keys/tests.rs`). Agreed by the overseer.
- **Overlong numbers don't wrap round (a C# bug).** `Terminal/KeyParser.cs:200` (first CSI
  parameter), `:575` and `:640` (cell and window size), `:614` (mode report), `:664` (mouse) and
  `Terminal/CprSniffer.cs:55` add digits with unchecked `int`, so `CSI 4294967299 ~` is Delete.
  The port stops a first parameter at `i32::MAX`, and drops a size, cursor or mouse report with
  such a number. The parity scripts leave out what the C# wraps and reads, by final byte
  (`crates/parity/src/differs.rs`): `~` and `t` on the first parameter; `t`, `$y`, mouse and
  cursor reports on the fields they read. Overlong modifiers and kitty numbers are compared.
  Pinned by `overlong_numbers_do_not_wrap_round_to_small_ones` (`terminal/keys/tests.rs`) and
  `a_report_with_an_overflowing_number_is_none` (`terminal/cpr.rs`).
- **The kitty number pad types (a C# bug).** `Terminal/KeyParser.cs:402-420`: the protocol's
  codes 57399 to 57426 are past the surrogates and fall to "not ours", so the pad is dead. The
  port gives the digits and `. / * - + = ,` as characters (the text the terminal sent, else the
  key's own, which is also the base), and Enter, the arrows, PageUp, PageDown, Home, End,
  Insert and Delete as those keys. The parity scripts leave out exactly those codes. Pinned by
  the `number_pad_keys_…` tests (`terminal/keys/tests.rs`). Decided by the overseer.
- **An ESC gets out of an unfinished string (a C# bug).** `Terminal/KeyParser.cs:264-283`: in a
  DCS or APC string, an ESC not followed by `\` is dropped and the string goes on, so ESC P
  (Alt+Shift+P without the kitty protocol) swallows every key until CAN or SUB. The port drops
  the string and reads the ESC and that byte as a new sequence, as OSC does; CAN and SUB still
  abort. `:334-346`: a lone Esc after a string's ESC is never released, in DCS, APC or OSC; the
  port gives Escape after the settle time and counts it as pending. No string ends without an
  ESC. The keys oracle adjusts exactly these two cases (`Keys.cs`, by the parser's state). Pinned
  by `an_escape_sequence_ends_an_unfinished_string`, `a_lone_esc_gets_out_of_a_string` and
  `a_string_without_an_esc_waits_however_long` (`terminal/keys/tests.rs`). Decided by the
  overseer.
