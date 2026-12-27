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
