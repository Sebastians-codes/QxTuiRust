# Where the port answers differently, on purpose

An entry: what differs, why, the test that pins it, who agreed.

- **A character past U+FFFF is one `KeyEvent`.** C# holds a UTF-16 unit per key, so an emoji,
  typed or sent by the kitty protocol, is two events (its surrogate halves); the port's `ch` is a
  `char` and holds it whole. The keys oracle joins a high half directly followed by its low half,
  same modifiers and event kind, and nothing else. A half alone never becomes a key on either
  side. Pinned by `emoji_cut_between_reads_and_with_modifiers` (parity) and
  `a_character_past_the_bmp_is_one_key`, `surrogate_code_points_never_become_keys`
  (`terminal/keys/tests.rs`). Agreed by the overseer.
- **Overlong numbers don't wrap round (a C# bug).** `Terminal/KeyParser.cs:200` (first CSI
  parameter), `:575` and `:640` (cell and window size), `:614` (mode report), `:664` (mouse) and
  `Terminal/CprSniffer.cs:55` add digits with unchecked `int`, so `CSI 4294967299 ~` is Delete
  and row 4294967297 is row 1. The port stops a key parameter or mouse coordinate at `i32::MAX`,
  and takes a size or cursor report with such a number as none. The parity scripts leave out exactly the streams where C# wraps
  (`wraps_in_csharp`, `cursor_report_wraps_in_csharp`). Pinned by `overlong_numbers_do_not_wrap_round_to_small_ones`
  (`terminal/keys/tests.rs`) and `a_report_with_an_overflowing_number_is_none`
  (`terminal/cpr.rs`).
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
