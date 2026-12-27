# Where the port answers differently, on purpose

An entry: what differs, why, the test that pins it, who agreed.

- **A character past U+FFFF is one `KeyEvent`.** C# holds a UTF-16 unit per key, so an emoji,
  typed or sent by the kitty protocol, is two events (its surrogate halves); the port's `ch` is a
  `char` and holds it whole. The keys oracle joins a high half directly followed by its low half,
  same modifiers and event kind, and nothing else. A half alone never becomes a key on either
  side. Pinned by `emoji_cut_between_reads_and_with_modifiers` (parity) and
  `a_character_past_the_bmp_is_one_key`, `surrogate_code_points_never_become_keys`
  (`terminal/keys/tests.rs`). Agreed by the overseer.
