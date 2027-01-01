# Where it answers differently from the C# QxTui, on purpose

An entry: what differs, why, the test that pins it, who agreed. Kept for the reasons: the
comparison by machine that the entries call parity ended on 2027-01-01, and its tests and scripts
(`crates/parity`, `parity/oracle`) are in git before that. C# paths are under `src/QxTui` of its repository. The user's rule: a bug in the C# is fixed here, not copied.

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

## Languages

- **Odin** (`Syntax/Languages.cs` has none). The port colours `.odin` files and `odin` fences; the
  C# leaves them plain. Parity names no Odin. Test: `odin_has_colours`.

## Animation

- **An entrance nobody sees** (`Core/App.cs`, `PushOverlay`, a C# bug). The entrance's
  transition of an overlay closed while opening runs on to its end, so the app draws frames at
  full rate with nothing to draw. In the port only the fold animates.
  Test: `an_overlay_closed_while_opening_animates_no_longer_than_its_fold`. Asked for by the
  user.
- **A fold a resize dropped** (`Core/App.cs`, `PopOverlay`, a C# bug). A resize drops the
  frames of closed overlays, but their transitions run on. The port ends them with the frames.
  Test: `a_resize_ends_the_fold_along_with_its_frame`. Asked for by the user.
- **A flash nobody sees** (`Core/Widget.cs`, `FlashPressed`, a C# bug). A click that destroys
  its widget still starts the 120 ms flash. The port starts none, and ends one when its widget
  is removed. A detached widget, which may come back, flashes on as in C#.
  Tests: `a_click_that_takes_its_widget_away_starts_no_flash`,
  `a_widget_removed_while_it_flashes_takes_its_flash_along`. Asked for by the user.

  For these three, the screen scripts' `animating` leaves out just those transitions
  (`parity/oracle/Screens.cs`, `Animating`).

- **A drag's timer** (`Core/App.cs`, `BeginDrag`). The auto-scroll timer runs from the start of
  a drag to its end, so the loop wakes every 70 ms however the pointer lies. The port counts
  the same beats but wakes for them only while the pointer is on a widget's top or bottom row.
  It scrolls when the C# does. The screen scripts write `next drag` in place of the next
  deadline while a drag runs (`parity/oracle/Screens.cs`, `crates/parity/tests/screen.rs`).
  Test: `a_drag_off_every_edge_wakes_nothing_and_the_beats_it_slept_through_are_over`. Asked
  for by the overseer.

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
- **A tick from inside a write that takes entries out**
  (`Animation/AnimationScheduler.cs:140-142`). The outer tick walks on with its old index into
  a list the inner one has shortened (`RemoveAt`, `:207`), and throws. The port ends the outer
  tick there. Parity makes none.
  Test: `a_tick_from_a_write_that_takes_entries_out_ends_the_outer_one`.
- **The wait between two frames** (`Render/FramePacer.cs:95`). The C# spins the last 2 ms before
  a frame, and all of a budget of 8 ms or less, because a sleep ends late and each frame's
  budget begins where the last wait ended. That takes most of a core at 144 frames a second and
  more. The port sleeps all of it, the last millisecond in short pieces, and a budget begins
  where the last one was due, so a late sleep makes one frame late and doesn't lower the rate.
  After a frame that overran, a wake, or a sleep late by a whole budget it begins at once.
  `high_target_holds_rate_within_tolerance` asked for the spinning and no longer does. Tests:
  that one, `low_target_sleeps_and_still_holds_rate`,
  `a_core_that_wakes_late_from_a_long_sleep_makes_no_frame_late`,
  `after_a_stall_a_frame_has_its_whole_budget_again`. Agreed by the overseer.

## Signals

- **A NaN inside a larger value** (`Reactive/Signal.cs:29`). The C# compares field by field, NaN
  equal to NaN; the port knows a NaN only when it is the whole value, and tells subscribers
  again when such a value is set to itself. Pinned by
  `a_larger_value_holding_a_nan_is_told_again_when_set_to_itself`. Parity's signals hold plain
  floats.

## Widget tree

- **No move makes a loop** (a C# bug, from reading it: `Core/Widget.cs`, `AddChild`, takes any
  widget without a parent, one above the new parent too, and then recurses for ever). Above a
  widget is its parent, or for an overlay whoever opened it (the C# has no openers): `attach`
  and `reparent` that would make `id` lie above itself do nothing. An overlay given a parent is
  an overlay no longer, where the C# would hold it as both. Tests: `core/ui/tests/moves.rs`.
  Asked for by the overseer.

- **No press past the screen** (`Widgets/TextField.cs`, `SuggestionPopup.HitTest`). The original
  takes a press on the part of a list that hangs past the screen's edge; the port only answers
  for what is on screen. The scripts keep the pointer on screen where a field suggests, and
  where toasts lie over a picker (`crates/parity/tests/screen.rs`).
  Test: `a_press_on_the_part_of_the_list_past_the_screen_is_not_the_list_s`. Agreed by the overseer.

- **The edit menu closes with its field** (`Widgets/TextField.cs`, a C# bug). A field removed
  with its right-click menu up leaves the menu in the original, and Paste then writes into the
  field that is gone, which tells of the change. The port closes the menu with the field.
  Test: `a_removed_field_takes_its_edit_menu_along_where_the_csharp_one_pastes_into_it`.
  Agreed by the overseer.

- **A spinner out of sight rests** (`Widgets/Spinner.cs`). The original's turns, and wakes the
  app, for as long as it is in the tree. The port's stops while it is off the screen, collapsed,
  detached, or on the page under an overlay that blocks it, and goes on where it stood: once
  back, it shows another step than the original's. Inside a pop-up that another one covers it
  keeps its timer. Tests:
  `one_pushed_off_the_screen_has_no_timer_until_it_is_back`,
  `spinners_that_leave_the_screen_and_come_back_stand_where_the_csharp_ones_stand`
  (`crates/parity/tests/spinner.rs`). Agreed by the overseer.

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
- **A tty that hangs up** (a C# bug, from reading it: `Terminal/PosixTerminal.cs:160-203`).
  If `SIGHUP` does not end the process, the poll returns at once for ever and the read gives
  nothing, so the frame loop spins on a full core. The port marks the terminal closed and polls
  it no more. Test: `a_terminal_that_hangs_up_is_closed_and_waited_on_no_more`
  (`tests/posix_terminal.rs`). Asked for in review.
- **A signal from outside gives the terminal back** (a C# bug). The C# registers only
  `SIGWINCH` (`Terminal/PosixTerminal.cs`), so `SIGHUP`, `SIGINT`, `SIGQUIT` or `SIGTERM`
  ends an app with the alternate screen, hidden cursor, mouse reports and raw mode on. The
  port puts the terminal back as leaving does and then ends by that signal. It leaves alone
  one that was ignored at start or has a handler of the app's, a second signal ends at once,
  and a terminal handed to another program is not touched, except that a screen kept up for
  it is left (its mode stays the program's). Tests: `tests/fatal_signals.rs`.
  Decided by the overseer.
- **Writing nothing to a gone output** (`Terminal/StreamTerminal.cs:220`). The C# hands an
  empty span to the stream, and one that throws marks the output closed. `write_all` of no
  bytes never calls the output, so the port finds it gone at the next real write. An empty
  write says nothing about the output. Parity writes no empty text.
  Test: `writing_nothing_says_nothing_about_the_output` (`terminal/stream.rs`). Agreed by the
  overseer.
- **Entering a far end that reads nothing** (`Terminal/StreamTerminal.cs:234`). The C# writes
  `Enter` on the calling thread, so a reattach to such an end hangs the frame loop. The port
  gives it as long as leaving has, then closes the terminal. Test:
  `entering_a_far_end_that_reads_nothing_ends_and_closes` (`terminal/stream.rs`). Agreed by the
  overseer.
- **Focus lost right behind a press** (`Core/App.cs:2516`). The C# lets go of the held keys
  before it applies the batch's keys, so one pressed just before the focus left, and read with
  it, stays held for good. The port keeps the loss's place among the keys: those before it are
  let go, those after it stay. The screen parity sends a focus loss only ahead of a batch's
  keys. Test: `focus_lost_lets_go_of_the_keys_before_it_and_keeps_those_after`
  (`core/ui/tests/held.rs`).
- **Releases confirmed by a terminal that is gone** (`Core/App.cs`, `Reattach`;
  `Terminal/KeyParser.cs`, `ForgetProbes`). The C# goes on holding
  `KeyReleasesAvailable`, so on a terminal that reports none a typed key stays held for good.
  The port forgets the answer on reattach, and on connecting another terminal, where it also
  lets go of the keys; the query sent brings it back. The screen parity has the new terminal
  answer at once. Test: `another_terminal_has_to_confirm_releases_again`
  (`core/ui/tests/held.rs`).
- **Releases told after the call** (`Core/App.cs`, `ReleaseAllKeys`). `Reattach`,
  `RunExternal` and `KeyReleases = false` call the release handlers inside the call. The port
  cannot, with the app borrowed: they are called once the handler that made the call has
  returned, still before the next key. `key_releases_available` is already false in them after
  releases are turned off or a reattach. The screen parity delivers them around those calls.
- **Pixel reports start where the terminal says they do** (`Core/App.cs:2663`, a C# bug). The
  C# divides every report by the cell from the moment it asks for pixels, so one in cells still
  on its way lands in the top left corner, and after a resize it divides by the old cell until
  the new size is answered. The port asks again behind the switch and drops mouse reports until
  the answer, on a resize too. A terminal that doesn't answer within 2 s is told to stop
  and is read in cells; an answer that comes later switches again, waited for twice as long each
  time. Tests:
  `a_terminal_that_never_answers_the_switch_is_put_back_into_cells`,
  `a_terminal_that_never_answers_after_a_resize_is_put_back_into_cells`,
  `a_terminal_that_never_answers_on_being_entered_again_is_put_back_into_cells`,
  `another_terminal_that_answers_nothing_reports_cells_after_a_while`,
  `an_answer_that_comes_late_switches_again_and_is_waited_for_longer`,
  `the_switch_begins_where_the_reply_stands_in_the_input`,
  `a_resize_asks_for_the_cell_size_again_and_holds_reports_until_it_is_told`
  (`core/ui/tests/told.rs`). Agreed by the overseer, 29 Dec.
- **Another terminal starts over** (`Core/App.cs:2355`, `Reattach`, a C# bug). The C# keeps
  pixel mouse on, so a terminal without it has its cells divided, keeps the old cell's size,
  and keeps the shortcuts of the old one's name until the new one says its own, which some never do. The port turns them
  off, forgets the sizes and asks afresh. Tests: `another_terminal_s_cells_are_not_the_old_one_s`,
  `another_terminal_is_told_to_stop_and_asked_afresh`,
  `another_terminal_is_judged_by_its_own_name` (`core/ui/tests/told.rs`). Agreed by the
  overseer, 29 Dec.


## Clipboard

- **Copies go to the tool one after the other** (`Core/Clipboard.cs:23`, a C# bug). Each copy
  runs its tool on a task of its own, so of two copies in a row the older text may end up on the
  clipboard. The port hands them to one thread, which keeps the newest.
  Test: `text_goes_to_the_tool_and_comes_back_from_it`
  (`crates/qxtui/tests/clipboard_tools.rs`).
- **A text copied just before the app ends still arrives** (same line, a C# bug). The task dies
  with the process. The port's `Ui` waits for the tool as it is dropped, at most three seconds.
  Test: `text_goes_to_the_tool_and_comes_back_from_it`
  (`crates/qxtui/tests/clipboard_tools.rs`).
- **Only a terminal on this computer reaches the system's tools.** C# runs them whatever terminal
  the app is on; the port's `Ui` finds them as it connects to a local terminal, so a headless one
  touches no real clipboard. OSC 52 goes to both alike.
  Test: `the_systems_clipboard_is_for_a_local_terminal_and_the_hosts_word_stands`
  (`crates/qxtui/src/core/ui/tests/host.rs`).
- **"copied N characters" counts what a person would** (`Core/App.cs`, `Copy`). The C# counts
  UTF-16 units: a family emoji is eight. The port counts it as one, and counts as the C# does
  under `original_look`, which the scripts set.
  Test: `a_copy_says_how_many_characters_a_person_would_count`. Agreed by the overseer.

## Cells and painting

### A tab or control character left of column 0 is not painted

`Render/CellBuffer.cs:296` (tabs) and `:319` (other controls): with a caller clip that starts at
a negative x and no buffer clip set, `WriteTextClipped` writes these cells at x < 0, which is the
end of the row above (on row 0 it throws). A bug in the C#: the port drops the cells.

Pinned by `a_tab_or_control_left_of_column_0_paints_nothing_there` (render/buffer.rs); the buffer
parity test changes exactly those calls (`csharp_writes_left_of_zero`). Agreed by the overseer.

### A tab left of column 0 stops at a column divisible by 8

`Render/CellBuffer.cs:293`: `(cx / 8 + 1) * 8` rounds toward zero, so from a negative column that
is not itself a stop the tab ends 8 columns too far right, and the text after it (scrolled left)
jumps. A bug in the C#.

Pinned by `a_tab_left_of_column_0_stops_at_a_column_divisible_by_8` (render/buffer.rs); the buffer
parity test writes exactly those tabs as the control characters that reach the right stop
(`csharp_tabs`).

### Lone surrogates

The C# takes any UTF-16 text and writes `?` for half a surrogate pair
(`Render/CellBuffer.cs:279`). Rust's `str` cannot hold one, so there is nothing to answer.

No test can feed one to the port. Agreed by the overseer.

### A rect whose far edge is past `int.MaxValue` reaches to the end

`Layout/Primitives.cs:40` and `:41` (`Rect.Right`, `Bottom`, and so `Contains`),
`Render/CellBuffer.cs:39`, `:134`, `:175`, `:199` and `Render/RenderClip.cs:10`: `x + w` and
`y + h` wrap negative, so `SetClip`, `BlitFrom`, `FillRect` and a text clip paint nothing, and
`MoveRows` overflows again counting its rows and throws; such a rect contains nothing. The
port's sums stop at `int.MaxValue` (and at `int.MinValue`).

Pinned by `a_rect_reaching_past_the_largest_number_reaches_to_the_end` (render/buffer.rs) and
the tests of `geom`; the buffer parity test shortens exactly such rects to end at `int.MaxValue` (`fit`).

### Text at column `int.MaxValue` paints nothing

`Render/CellBuffer.cs:344` (and `:319`): `cx + w` wraps negative, passes the edge check and the
C# indexes past the array, throwing. The port paints nothing.

Pinned by `text_at_the_largest_column_paints_nothing` (render/buffer.rs); the buffer parity test
writes such text at column 1000000 instead.

### No leftover `Low` in a cell that has no use for it

`Render/CellBuffer.cs:300`, `:323`, `:359`: tabs, control characters and a wide character's pad
are written over a cell without clearing `Low`, so the low half of an earlier narrow character
past U+FFFF can stay behind. Its drawing never reads it (`Testing/Bench.cs:238` and `:276`, which hash and
compare a screen, do), but the C# compares it: such a cell differs from one that looks the same,
and the diff may send it again. The port has no such leftover.

Pinned by `nothing_is_left_behind_under_a_tab_or_a_pad` (render/buffer.rs); the buffer parity test
reads `Low` only after a high surrogate (parity/oracle/Buffer.cs).

### A scroll hint at the ends of `int` is ignored

`Render/Renderer.cs:170`: `Math.Abs(delta)` throws for a delta of `int.MinValue`. `:221`: the
bottom of a rect with a huge height wraps negative, passes the edge check and the shift of the
front buffer indexes outside it, throwing. The port ignores both hints.

Pinned by `a_hint_past_the_ends_of_i32_is_ignored` (render/renderer/tests.rs).

### The cursor is parked after a frame written in bands

`Render/Renderer.cs:519` leaves the pen unknown after bands, row -1, so the check at `:330`
fails and a big frame with no caret leaves the hidden cursor low: a terminal then getting
shorter pushes rows off the top. The port parks it top left when the bands wrote anything.
Parity takes those 6 bytes out of exactly those frames, and the benchmarks hash neither side's
parking.

Pinned by `a_frame_written_in_bands_parks_the_cursor` (render/renderer/tests.rs).

### A scroll begins with the default background

`Render/Renderer.cs:225` sends the scroll (DECSTBM, then SU or SD) with whatever background
the last frame left in the terminal's pen. Terminals fill the rows that come into view with it,
while the front buffer has them blank: where the new frame is blank there, too, nothing is sent
and the colour stays, a band across the screen until the next scroll. The port sets the default
background (`ESC[49m`) right before a scroll when the pen has another, or when frames were dropped
and nobody knows what it has. A frame without a scroll, or with the default in the pen, is the
same bytes.

Parity reads from the port's own bytes what the pen has, and takes the five bytes out of exactly
those scrolls (`parity::Ground`).

Pinned by `rows_a_scroll_uncovers_are_blank_whatever_the_pen_was`,
`a_scroll_sets_the_background_only_where_the_pen_has_another` and
`a_scroll_after_a_frame_in_bands_knows_the_pen` (render/renderer/tests.rs), on a test screen that
fills those rows as terminals do. Agreed by the overseer.

### A blank whose text colour shows has its own

`Render/Renderer.cs:691` (frames) and `:824` (plain lines) send a blank in the text colour the
terminal has already, as nobody sees it. But a line through a blank, and one under it whose
colour is not set apart, are drawn in that colour: a struck or underlined blank gets its line in
the colour of the text before it. The port sends such a blank as it sends a character, with its
own text colour and whole style. Many terminals also draw a block cursor in the text colour of
its cell, so the port sends the blank under one again, in its own colours, right before it places
the cursor: when the cursor changes, and when the frame draws over that cell or scrolls. Every
other blank keeps the pen, as in the C#.

A character is what the C# sends in its own colour, so for the first kind parity puts one in the
C#'s buffer in place of exactly those blanks, and makes it a blank again in the bytes
(`parity/oracle/LinedBlanks.cs`); the port's frames are compared as they are. It is DEL, which
no app has in a cell: text that holds it is painted with a blank there. The blank under a block
cursor is taken out of the port's frame, byte for byte what its cell asks for and only in its
place (`Block` in `tests/render.rs`).

Pinned by `a_line_through_or_under_a_blank_has_the_blanks_own_colour`,
`a_block_caret_on_a_blank_sends_it_in_its_own_colours`,
`a_blank_whose_text_colour_nobody_sees_keeps_the_pens` and
`lines_and_a_block_caret_on_blanks_have_the_blanks_colours_in_every_frame`
(render/renderer/tests.rs). Agreed by the overseer.

### Half an emoji beside half of another wide character draws the emoji

A move through part of the rows can leave an emoji's left half beside another wide character's
right half. `Render/Renderer.cs:754` (frames) and `:847` (plain lines) take whatever stands there
for the emoji's low half: another emoji's makes a third character nobody wrote, a CJK
character's (or any other pad) a `?`. The port draws the emoji whose left half it is, whatever
right half stands beside it; with none there it is a `?` on both sides. Parity accepts exactly
the C#'s character for the port's emoji, only in a frame whose buffer holds such a pair, and
counts the three bytes a `?` is shorter.

Pinned by `an_emoji_beside_anothers_right_half_is_drawn_as_itself` (render/renderer/tests.rs).

### Half a wide character takes its own column

A partial move can leave a wide character without its right half, or a right half without its
left. `Render/Renderer.cs:640` skips every right half and `:757` writes a left half with none as
it is, up to U+FFFF (the plain lines do both too, `:821` and `:850`). A CJK
character then covers the cell to its right, and a lone right half leaves the old picture on
screen, so incremental frames drift from a full redraw. The port writes `?` for the lone left
half, as both do past U+FFFF, and a blank in the pad's colours for the lone right half. The diff
also sends a neighbour again when a pad appears, goes or changes owner beside it. Parity
rewrites such halves to `?` and blank in the buffer on both sides before a frame, the plain lines
and a snapshot (`Halve` in `parity/oracle/Render.cs`, `halve` in `tests/render.rs`).

Pinned by `half_a_wide_character_takes_its_own_column`,
`incremental_frames_leave_the_screen_a_full_redraw_does` and
`an_emoji_changed_beside_anothers_right_half_is_sent_again` (render/renderer/tests.rs).

### A cell holds a whole character

`Render/CellBuffer.cs` keeps one code point in a cell (and its pad), so what is written with
several shows in part or wrong: ❤️ and 1️⃣ plain and narrow, 👍🏽 without its tone, 🏳️‍🌈 as a white
flag, 👨‍👩‍👧 as 👨, a separate accent or a vowel mark not at all, and a letter right after a joiner
is lost. A flag of two letters is two cells that wrapping and cutting can part. The port keeps
the whole of it in the one cell and sends it whole. It takes 2 columns where terminals were
measured to give 2: a flag, a joined emoji, and an emoji widened by its selector or skin tone
(☝🏽, where they differ, too). A terminal that joins nothing shows the first part and may draw
the rest beside it, which the port then writes over, so no row shifts. With the table of such
characters full (8192, or one past 64 bytes) the first code point stands for it, a blank beside
it where that is narrower. Agreed by the overseer.

The parity scripts leave out what the two show differently and keep the rest
(`parity::agreeing`): a selector or tone behind a narrow character, the second letter of a
flag, and a character behind a joiner unless both sides of it are wide emoji. Settings pages
are compared by their bytes and filter by no accented letter or toned emoji.

Pinned by `a_character_of_several_code_points_is_one_cell_and_reads_back_whole`
(render/buffer.rs), `a_terminal_that_joins_shows_each_whole_character_and_a_changed_one_is_sent`,
`a_terminal_that_joins_nothing_shows_the_first_part_and_the_row_does_not_shift`
(render/renderer/tests.rs), `a_character_of_several_code_points_is_one_step_and_one_backspace`
(widgets/line_edit/tests.rs) and `tests/clusters_full.rs`.

## Theme files

- **VeryVague is the default** (`Core/Theme.cs`, `Theme.Default` is `Night`; `Core/ThemeFile.cs`
  starts a file without a base from `NightRgb`). The user's decision: the port's default, and
  what such a file starts from, is VeryVague, as in Edi. `"base": "night-rgb"` asks for the old
  start. Where a file on VeryVague sets its panel, the overlay's and the named grounds follow it.
  The parity scripts and benchmarks name the C#'s themes themselves. Edi's `git.*` and
  `debug.*` colours are not part of the theme here: they are the app's own, and an app adds
  them. Tests:
  `very_vague_is_the_colours_written_here`,
  `a_light_file_without_a_base_gets_no_dark_ground`.
- **A theme file may set `overlay`, and the general names without a dot** (`Line`, `Visual`,
  `Inactive`, `Search`, `FloatBorder`, `Backdrop`, `PopupBg`), so VeryVague written out reads
  back. Test: `very_vague_written_out_reads_back`.
- **Bars have a colour of their own** (`Widgets/TabStrip.cs` and `Widgets/MenuBar.cs` fill their
  row with `Faint`). In VeryVague that is a loud grey block, so the port asks the theme for
  `ThemeRole::Bar`: `#1e1e22` there, the faint colour in every theme that names none, so the C#'s
  own themes paint as before. The key is `bar`. Where the strip is not the faint colour, an idle
  tab's close sign, unseen on it in the C#, is drawn in a quiet ink. Tests:
  `bars_have_the_faint_colour_until_a_theme_gives_them_their_own`,
  `the_strip_is_the_theme_s_bar_and_idle_close_signs_are_unseen_on_it_or_can_be_read`,
  `it_stands_on_the_theme_s_bar`. Asked for by the overseer (TABS1).

- **Ink that can be read on a fill** (`Core/Theme.cs`, `Control` and `RowColors`). The C# writes
  near black on every fill, hardly to be read on a dark one, as a strong blue accent on paper.
  The port takes the palette's white where its contrast with the fill is the better of the two.
  On the terminal's own colours, the default and the first sixteen, nothing can be told, and it
  stays near black, as it does on every accent of the themes built in. The scripts put this rule,
  and no other, on the C#'s answers for a pressed control and a filled row
  (`parity/oracle/Themes.cs`, `InkOn`). The tree's row of the cursor without the keyboard has
  the border's colour as its fill, dark in Night too; there the screen scripts keep the C#'s ink
  through `OverlaySettings::original_look`. Tests:
  `text_on_a_fill_is_white_only_where_near_black_is_harder_to_read`,
  `the_row_of_the_cursor_can_be_read_without_the_keyboard`. Agreed by the overseer.
- **A comment before a colon** (`Core/ThemeFile.cs:64`). The files allow comments, but .NET's
  reader refuses one between a name and its colon and the whole theme is lost. The port reads it.
  Pinned by `a_comment_may_stand_before_a_colon`.
- **Half a surrogate pair** (`Core/ThemeFile.cs:64`). A `\ud800` alone in a string throws out of
  `Parse`. The port reads it as U+FFFD. Pinned by
  `a_string_with_half_a_character_is_read_not_refused`.
- **A theme written out** (`Core/ThemeFile.cs:220`). An unset field and brackets without a list
  are left out, so the file read back takes the default theme's. The port writes what the theme
  paints with. Pinned by `a_theme_written_out_keeps_the_field_and_brackets_it_paints_with`.
- **Italics or brackets on a theme without code colours** (`Core/ThemeFile.cs`, `Derived`). Only
  eight kinds are set down, so escapes, markers, links and others change colour, and brackets
  too, even for `"italicComments": false`. The port keeps what was painted. Pinned by
  `italics_or_no_brackets_leave_the_code_colours_as_they_were`.
- **Why a file is not JSON** is said in the port's words; only the leading `not JSON: ` is the same.

## Fuzzy matching

- **A fuzzy match with wide gaps is a match (a C# bug).** `Core/Fuzzy.cs:71`: a term whose
  score is negative returns as `s < 0`, "no match", so "ab" misses an a and a b 40 characters
  apart, though `IsMatch` promises every letter in order. The port matches it and counts that
  term as 0. The fuzzy oracle marks exactly these ("lost"), and the test asks the port for a
  match. Pinned by `letters_far_apart_still_match` (`text/fuzzy.rs`).
- **An emoji in a fuzzy query is found only as itself (a C# bug).** `Core/Fuzzy.cs:89`: UTF-16
  halves match on their own, so 😀 is found in 😁 followed by 🈀. The port takes half an
  emoji only beside its other half. The parity scripts leave out texts holding a character that
  shares a half with one of the query's. Pinned by
  `an_emoji_is_not_found_in_the_halves_of_two_others`.

## Highlighting

- **Nothing in an interpolation hole or a script passes its end (C# bugs).**
  `Render/Syntax.cs:1516` (`FinishBlock`) and `VariableEnd` take no end: a `/*` in a hole or
  in a `<script>` closed on the same line, or a `${` or `$(` whose closer comes later, runs
  past it, giving tokens that lie over each other. The port stops them at the end. Pinned by
  `nothing_in_a_hole_or_a_script_passes_its_end` (`text/syntax/reading_tests.rs`) and
  `no_word_passes_the_end_of_a_hole_closed_by_a_letter`.
- **A character past U+FFFF is never cut in half (C# bugs).** `Render/Syntax.cs:1161`
  (`EscapeLength`) and `SyntaxLines.cs` (the cut at `MaxColumns`) count UTF-16 units and can
  end a token between a pair's halves; a Rust `'😀'` is read as a lifetime
  (`Render/Syntax.cs:902`), its halves being two characters. The port takes whole characters.
  The parity test passes over only lines whose C# tokens overlap or split a pair, or that hold
  such a literal, and still asks for the same state after them. Pinned by
  `a_character_past_the_first_plane_is_never_cut_in_half` and
  `the_cut_at_max_columns_takes_no_half_character` (`text/syntax/lines.rs`).
- **Lines can be added to an empty text (a C# bug).** `Render/SyntaxLines.cs:237`: `Edit` with
  `added > 0` on a text of no lines inserts past the end of its list and throws. Pinned by
  `lines_typed_into_an_empty_text_are_taken`.
- **A long line is coloured up to `MaxColumns` (a C# bug).** `Render/SyntaxLines.cs:18`
  promises it, but the cut line goes to `Tokenize`, which gives nothing above 2000 units
  (`Render/Syntax.cs:697`) and leaves the block state, so a `/*` in such a line is missed
  below it too. The port colours every cut line; a direct `tokenize` or `highlight` keeps the
  2000. The parity test passes over only such lines the C# left plain, and gives them nothing
  that opens a block. Pinned by `a_line_is_coloured_up_to_the_cut_however_long` and
  `a_comment_opened_in_a_long_line_carries_to_the_next`.
- **A hole ends only at its whole closer (a C# bug).** `Render/Syntax.cs` (`HoleEnd`,
  `ScanString`): the hole ends at the first `}` or `)` whatever the closer is, and as many units
  as the closer has are marked there unread, so an app's `}}` takes the closing quote, or in
  the port's bytes ends inside a character. The port looks for the whole closer, and counts
  nested `[]` for a closer that starts with `]`. No language it brings has such a closer.
  Pinned by `a_hole_ends_only_at_its_whole_closer`.
- **A fence after two others keeps its language (a C# bug).** `Render/Syntax.cs` (`Embed`,
  `Unembed`) keeps the number of the host's block in one bit, so in an app's Markdown the third
  block or a later one that embeds a language is read back as another. The port keeps the
  whole number; the states of the first two are the C#'s. Pinned by
  `a_fence_after_two_others_reads_the_language_it_names`.
- **An empty text of a language matches nowhere (a C# bug).** `Render/Syntax.cs`: `Matches`
  finds an empty block opener everywhere and `FinishBlock` an empty closer at once, so a
  block with both never gets past its place, and the highlighter loops for ever. Here an empty
  opener, line comment or interpolation opener matches nowhere, and a block with an empty
  closer stays open. In the C# an interpolation with an empty opener and closer loops the
  same way at a `}` in its string (`HoleEnd`, `ScanString`), and an empty doc comment throws
  (`d[^1]`) once a line comment matches. An empty line comment, or only one side of a block or
  interpolation empty, it gets through. No language it brings has an empty one. Pinned by `an_empty_text_of_a_language_matches_nowhere` and
  `a_block_with_an_empty_closer_stays_open` (`text/syntax/reading_tests.rs`).
- **A rule is a function, not a regular expression.** The application brings what matches; the
  library has no regex engine, and so no 50 ms budget against a runaway pattern.

## Text and painters

- **A region's flag spelled with tags** (`Render/UnicodeWidth.cs`, a C# bug). 🏴 followed by
  the tags U+E0020 to U+E007F is one flag. The C# gives each tag a column of its own and
  paints it into a cell; every terminal measured (foot, ghostty, hyq) takes 2 columns for the
  whole flag, so the rest of the row moved left on screen. The port's tags take no column and
  stay with the black flag in its cell ("A cell holds a whole character"). The width test
  allows just the tags. Pinned by `a_flag_spelled_with_tags_is_as_wide_as_its_black_flag` and
  `the_cursor_steps_over_a_flag_spelled_with_tags`. Agreed by the overseer.

- **A cell of a widget that is off the buffer** (`Core/Canvas.cs`, `Style` and the indexer), with
  no clip set, throws. The port has no such cell and leaves it. Pinned by
  `a_widget_half_off_screen_paints_what_shows`; the canvas test styles no such cell.

- **Wrapped text** (`Render/TextWrap.cs`, `WrapParagraph`). It breaks between any two characters
  with a width, so a flag or a joined emoji is split over two lines, and it counts a blank one
  column (U+3000 takes two, a tab up to eight) and each emoji of a joined one. The port moves
  whole grapheme clusters and counts what the buffer paints. Pinned by
  `a_character_as_seen_is_never_split`, `a_tab_counts_as_far_as_it_reaches` and
  `a_wide_space_counts_both_its_columns`; the text parity test skips the texts where the two
  count differently or the C# breaks inside a cluster.
- **A tab in a box title, a status piece or a key hint** (`Render/Box.cs`, `StatusLine.cs`,
  `KeyHints.cs`). It is counted one column and painted to the next tab stop, over the corner
  or the other side. The port paints one blank. Pinned by `a_tab_is_one_blank_of_a_title`,
  `…_of_a_piece` and `…_of_a_hint`; the painters test puts no tab in these.
- **A wide title on a box** (`Render/Box.cs:53`). Whether the title fits is asked of its UTF-16
  length, so one of wide characters overwrites the corner. The port asks its columns. Pinned by
  `a_wide_title_that_would_cover_the_corner_is_left_out`; the painters test gives no title the
  two measures disagree on.
- **A border over half a wide character** (`Render/Box.cs`, `Set`). The other half is left
  standing, a broken character beside the edge. The port clears it, as text writing does.
  Pinned by `a_wide_character_the_edge_cuts_is_cleared_whole`; the painters test draws no box
  that cuts one.
- **A shortcut ending in a joining `+`** (`Render/KeyHints.cs:31`), as in `ctrl+`, throws. The
  port drops the `+`. Pinned by `a_plus_at_the_end_joins_nothing`.
- **A status line starting left of its clip, or on a row outside it** (`Render/StatusLine.cs:32`).
  The background is filled past the line's end, and outside the clip's rows. The port fills where
  line and clip meet. Pinned by `the_background_stays_within_the_line_and_the_clip`; the
  painters test puts no line wholly left of its clip.
- **A half block surface partly off screen** (`Render/HalfBlockSurface.cs:111`) throws at the
  first lit cell outside, and one of negative size throws when made (line 42). The port paints
  what is on screen, and nothing. Pinned by `a_surface_partly_off_screen_paints_what_is_on_it`.
- **A bar of negative width** (`Render/Bar.cs:9`) throws. The port paints nothing. Pinned by
  `a_width_below_nothing_paints_nothing`.
- **A history of capacity 0** (`Render/RingHistory.cs:21`) throws on the first push. The port's
  keeps nothing. Pinned by `every_push_is_counted`.

## Markdown

- A heading's closing hashes count only after a space (a C# bug). `Render/Markdown.cs:67`, the
  heading pattern, takes any hashes off the end, so `## Notes on C#` reads "Notes on C".
  Pinned by `text::markdown::tests`; parity scripts glue no hashes to a heading.
- A cluster wider than a code block's room goes on a line of its own (a C# bug).
  `Render/Markdown.cs:737-747` starts new lines for it for ever: a flag in a code block laid
  out at width 4 hangs the app. Pinned by `text::markdown::tests`; parity scripts put flags
  only where they fit.
- Links and emphasis nest at most 32 deep, further marks are text (a C# bug).
  `Render/Markdown.cs` recurses once per level, so a long run of `[` kills the process with a
  stack overflow. Pinned by `text::markdown::tests`; parity scripts stay far below it.
- Painting stays inside the layout's width and the clip (a C# bug). `Render/Markdown.cs:860`
  fills a code block's background from `clip.X` for the whole width even when the text starts
  left of it, so it runs past the text's right edge, and neither it nor the style loop at 887
  looks at the clip's rows. Pinned by `core::markdown`; parity passes over only cells outside
  the clip or past the width, and only where the port left them alone.

## Text field

- **A character past U+FFFF typed over a selection** (`Widgets/TextField.cs:653`, a C# bug).
  The field is handed its two halves one after the other: the first replaces the selection and
  is an undo step, the second is another, so one undo leaves half a character. The port takes
  the character whole, one step. The oracle joins the two steps (`parity/oracle/LineEdits.cs`).
  Test: `a_wide_character_over_a_selection_is_one_undo_step`. Agreed by the overseer.
- **How far a field of one row scrolls** (`Widgets/TextField.cs:673`, a C# bug). The field
  scrolls only to keep the cursor's cell in view, and never back: once the field has been too
  narrow, or text at the end has been deleted, what is before the cursor stays out of view with
  empty room beside it, a short text whole. The port scrolls no further than the text's end and
  one cell for the cursor, as the field of several rows does with its rows. The oracle holds
  the C# field to the same just before it paints (`HoldScroll` in `parity/oracle/LineEdits.cs`,
  `HoldFields` in `parity/oracle/Screens.cs`), so where a field stands is still compared
  everywhere.
  Tests: `a_field_that_was_too_narrow_shows_all_its_text_once_there_is_room`,
  `deleting_at_the_end_of_a_long_text_brings_back_what_is_before_it`. Agreed by the overseer.

## Whole screens

- **The mouse pointer takes a shape.** Over a split's line, a text field, a link and what can be
  pressed, the port tells the terminal the pointer's shape (OSC 22), so that the pointer tells
  what can be dragged or clicked; the C# never does. It is written only when the shape changes
  and given back on every leaving. The scripts turn off this alone (`Ui::set_pointer_shapes`).
  Tests: `the_pointer_takes_the_shape_of_what_it_is_on_and_is_given_back_on_leaving` and
  `with_pointer_shapes_the_bytes_are_otherwise_the_same`. Agreed by the overseer.

- **A detached widget keeps its app** (`Core/Widget.cs:214`, `Core/App.cs:551`, a C# bug). A
  widget once on screen never forgets the app, so adding or removing under it, detached as it
  is, still registers the child and lays the whole screen out: a label whose text has changed
  since gets its new width then. A removal there also blanks, on the visible screen, the cells
  the removed widget last painted (`DetachSubtree`, `erase`). In the port adding, removing,
  detaching and attaching under a detached widget do nothing on screen; the scripts skip
  those four there and do the rest (`crates/parity/tests/screen.rs`). Setting a style or
  collapsing one there asks for a layout in both. The C# also mounts (`OnMount`) a widget
  added under a detached one.
  Test: `what_is_added_off_screen_asks_for_no_layout`. Agreed.
- **Taken out under the pointer** (`Core/App.cs`, the unmounting's `CheckFocus`, a C# bug). A
  widget detached, moved or in a hidden overlay while hovered or pressed is forgotten by the
  app but keeps its own `Hovered` and `Pressed`, so when it is back it looks hovered or
  pressed for good. The port clears both. The input scripts leave out only the `attach` of
  such a widget, or of one with such a widget under it, and clear the two when they hide an
  overlay (`parity/oracle/Screens.cs`). Test:
  `a_widget_taken_out_under_the_pointer_comes_back_neither_hovered_nor_pressed`,
  `what_was_under_the_pointer_in_a_hidden_overlay_comes_back_unmarked`. Agreed by the overseer.
- **The keyboard is told of after the terminal** (`Core/App.cs`, `Reattach`). Taking away a
  shown hint gives the keyboard back to what had it when the hint came up, if nothing has it
  now. The original tells the app at once, before it has entered the terminal again; the port
  hands on what widgets say after the call has returned, so the app hears of it after the
  terminal was entered. The screen is the same. Two seeds of the tough modal scripts show it,
  and nothing else of theirs differs. Test:
  `a_reattach_that_takes_a_hint_away_gives_the_keyboard_back`. Agreed by the overseer.
- **Closed before it was drawn** (`Core/ContextMenuPopup.cs`, `MenuRect`, a C# bug). With
  animated overlays, one closed before its first frame folds shut from a box worked out against
  an empty screen: a menu's is one cell in the top left corner, blanked for a frame. The port
  leaves nothing. The overlay scripts draw a frame after every step when overlays are animated
  (`crates/parity/tests/screen.rs`).
  Test: `a_popup_closed_before_it_was_drawn_leaves_no_trace`. Agreed by the overseer.
- **Not there until it is drawn** (`Core/App.cs`, `TopMostAt`, a C# bug). An overlay gets its
  rect in the first frame after it is pushed. A mouse event read before that frame passes it by,
  so a press reaches whatever lies under a modal that has just opened. The port's overlays block
  from the moment they open (a press then is used up, see below), and one shown again after it was hidden is as
  new. The overlay scripts draw a frame after every input, and before an input or a timer
  reaches an overlay just put up (`crates/parity/tests/screen.rs`). A held drag passes it by
  too: when a beat of its scrolling is due in that first frame, or it is let go before it, the
  widget under the modal is asked and may take the drop, and an older window there is raised
  over the new modal and stays there (`ResolveDragTarget`, `RaiseUnderDrag`). The scripts draw
  a frame before they put an overlay up while a button is held. Nor has a menu rows to show
  before then: a key read before its first frame scrolls it to the cursor as though one row
  fitted.
  Tests: `a_modal_blocks_the_mouse_before_it_is_first_drawn`,
  `a_key_before_the_menu_is_drawn_does_not_scroll_it`,
  `a_held_drag_reaches_nothing_under_a_modal_before_its_first_frame`,
  `a_held_drag_raises_no_older_window_over_one_that_just_opened`. Agreed by the overseer.
- **Hidden while opening** (`Core/App.cs`, `PushOverlay`, a C# bug). An overlay taken away
  with its entrance under way and pushed again is still driven by the first entrance, which
  writes after the new one: it comes back part open and is whole early. The port opens it
  afresh. The overlay scripts let the first entrance end before they show an overlay again
  (`crates/parity/tests/screen.rs`).
  Test: `an_overlay_hidden_while_opening_starts_over_when_shown`. Agreed by the overseer.
- **Cancelled, and run all the same** (`Core/CoreScheduler.cs`, `RunDueTimers`, a C# bug). The
  callbacks due in a pass are collected before the first runs, so one that disposes of another
  timer of the pass does not stop it. The port looks again before each. The scheduler's script
  cancels only from outside a pass, or a timer itself (`crates/parity/tests/scheduler.rs`).
  Test: `a_timer_cancelled_by_an_earlier_one_of_the_same_pass_does_not_run`. Agreed by the
  overseer.
- **A widget collapsed under a resting drag is not scrolled** (`Core/App.cs`,
  `DragAutoScrollTick`, a C# bug). The beat picks its widget by the rects of the last layout,
  so one that comes between the collapse (of the widget or one around it) and the next frame
  scrolls what is no longer shown. The port passes such a widget over. The input scripts draw
  a frame after each collapse. Test:
  `one_collapsed_under_a_resting_drag_is_not_scrolled_before_the_next_frame`.
- **A focused widget inside an overlay comes first** (`Core/App.cs`, the key loop;
  `Widgets/Modal.cs`, `HandleKey`, a C# bug). The overlays hear a key before the focused widget,
  and a dimming or clearing modal swallows all of them, so its own text field cannot be typed
  into. In the port the focused widget is offered the key just before the overlay it is inside,
  which gets only what it leaves: digits go into a field instead of pressing a chip, and Ctrl+C
  and Ctrl+A copy from and select in the widget. Nothing
  behind a modal hears a key, as before. The scripts give the original the same order
  (`parity/oracle/Screens.cs`, `FocusedFirst`).
  Tests: `a_field_in_a_modal_is_typed_into`, `a_field_in_a_modal_is_copied_from`. Asked for by
  the overseer.

## Overlays, as they look

Asked for by the user, after menus and modals looked patchy on a see-through terminal. The screen
scripts and the overlay benchmarks set `OverlaySettings::original_look`, so they compare the C#'s
look byte for byte; each difference is pinned by a test in `core/ui/overlay/tests.rs`.

- **One solid ground** (`Core/Canvas.cs`, `Widgets/Modal.cs`). The C# leaves a frame, a title and
  a chip's digit on the terminal's own background, which shows through in patches. In the port a
  default background inside an overlay's box is the overlay's ground: the theme's `overlay`, else
  its panel, else (a panel of "none") a solid grey. A theme whose `overlay` is "none" keeps them
  see-through. Tests: `a_box_stands_on_one_solid_ground_whatever_the_panel`,
  `a_theme_may_leave_its_overlays_see_through`.
- **Dimming dims** (`Widgets/Modal.cs`, `Backdrop.Dim`). The C# covers the screen in flat grey.
  The port leaves the page there, faint: text and coloured grounds fade, a default ground stays
  the terminal's own, pictures are shown at half their strength, and the page goes on painting. Tests:
  `the_screen_behind_a_dimming_modal_goes_on_painting_and_stays_faint`,
  `coloured_grounds_fade_behind_a_dimming_modal`, and in `core/pictures/tests.rs`
  `a_picture_below_a_dimming_layer_stays_and_is_seen_at_half_its_strength`.
- **Shadows spoil no text** (`Core/App.cs`, the shadow). On a default ground the C# can only
  darken the characters there; the port casts none on such a cell unless the theme names a
  shadow (a soft one still only shades blank cells there), and halves a palette colour without
  turning it black. A soft shadow's strip that crosses text on a light ground is tinted whole
  cells all along, not half blocks beside tinted text. Tests:
  `no_shadow_spoils_a_character_on_the_terminals_own_background`,
  `a_shadow_leaves_what_is_on_a_coloured_ground_legible`,
  `a_soft_shadow_crossing_text_on_a_light_ground_is_tinted_whole`.
- **Buttons by the arrows** (`Widgets/Modal.cs`, `HandleKey`). The C# presses a button by its
  digit or a click only. In the port Left and Right also move which one is filled, and Enter
  presses it. A field in the body keeps its own arrows. Tests:
  `left_and_right_move_the_main_button_and_enter_presses_it`,
  `a_field_in_a_modal_keeps_its_arrows`.
- **A submenu stands beside its menu** (`Core/ContextMenu.cs`). The C# lays its border over
  the menu's, cutting the ends of the separators. Test:
  `resting_the_pointer_on_a_row_opens_its_submenu_beside_the_menu`.
- **A soft shadow leaves the gaps between words** (`Core/App.cs`, `SoftDim`). On a default
  ground the C# puts a half block in every blank under the box and none in the letters, so the
  gaps in a line of text there look like dashes. The port leaves a gap of up to three blanks
  between two words alone. Test: `a_soft_shadow_leaves_the_gaps_between_words_alone`. Agreed by
  the overseer.
- **Faint words can be read** (`Core/ContextMenu.cs`, a disabled entry; `Widgets/Finder.cs`, a
  row's second word). The C# writes them in the theme's faint colour, which is chosen as a
  ground and hardly shows as ink (a contrast of 1.2 to 1.5 in the themes built in). The port
  takes it toward the dim colour until its contrast is 2.2, and no further than that colour; one
  that already has it stays. Tests:
  `faint_words_are_lifted_until_they_can_be_read_and_stay_fainter_than_dim_ones`,
  `a_disabled_row_is_faint_and_can_be_read`, `the_second_word_of_a_row_can_be_read`. Agreed by
  the overseer.
- **No toast without its text** (`Widgets/Toast.cs`, `Layout`). On a screen under seven columns
  or three rows the C# draws the box without a letter in it, over what is there. The port draws
  nothing until there is room. Tests: `a_toast_with_no_room_for_its_text_leaves_the_screen_alone`,
  `a_toast_follows_the_screens_size`. Agreed by the overseer.
- **A tooltip casts no shadow** (`Core/App.cs`, `ShowTooltip`): the C#'s darkens half of the
  buttons under it. Test: `a_tooltip_casts_no_shadow`.
- **A resize counts from where it started** (`Core/Widget.cs`, `ApplyResizeSize`): a C# bug,
  asked for by the user. The C# takes each step's difference from the last layout's rect off
  the neighbour again, so motions that come before a layout can crush it to one column, and
  dragging back does not give it its size again. Test:
  `a_resize_depends_on_where_the_pointer_is_not_on_how_it_got_there`. Parity scripts keep the
  C# counting through `OverlaySettings::original_look`.
- **A modal's inside** (`Widgets/Modal.cs`). Blank rows between title, body and buttons; the main
  button filled and the others quiet; the x quiet until the pointer is on it. Tests:
  `one_button_is_filled_and_the_x_waits_for_the_pointer`,
  `a_body_has_a_blank_row_above_and_below`.

- **A moved line is painted where it went** (`Widgets/Split.cs`, a C# bug). The C# paints the
  line in the frame before the panes are laid out anew, so a ratio or a minimum the app sets
  leaves the line unpainted until something else paints the split; where the line was, a ground
  with a colour of its own gets a column of the terminal's default background, which stays after
  a drag. The port gives the old place back to what lies around it, paints the line in the
  layout's frame, and paints the panes again when what is around the split is painted over them.
  The scripts paint every split in every frame. Tests:
  `the_place_the_line_left_gets_the_ground_back`,
  `a_moved_line_leaves_nothing_behind_on_a_ground_that_paints_nothing`,
  `a_line_the_app_moves_is_painted_where_it_went`,
  `the_panes_stay_when_the_ground_around_is_painted_again`.
- **A lost release is no click** (`App.cs`, a C# bug). When a terminal loses a release, both make
  one up to end the drag. The C#'s widgets take it for the real one; the port's know it
  (`MouseEvent::is_lost_release`): it pairs no clicks on a split's line and narrows no tree's
  selection to the node pressed. The scripts lose releases only where one node is selected at
  most. Tests: `a_lost_release_is_no_click`, `a_lost_release_narrows_no_selection`.

- **A press before a pop-up is on screen is used up** (`Core/App.cs`, `OnMouse`). Nobody can
  have aimed at what no frame has shown, so a press that reaches such a pop-up, on it or beside
  one that closes then, chooses and closes nothing, and its release goes with it. The C# goes by
  what it has: a menu opened by a key takes the pick of a click already on its way. A
  suggestion list lying over its own field leaves the press to the field, so a double click
  still selects a word. The stand-in (`parity/oracle/Screens.cs`, `TooEarly`) swallows the same
  press. Tests: `a_press_before_a_menu_was_on_screen_chooses_and_closes_nothing`,
  `a_press_before_a_modal_was_on_screen_does_not_close_it`,
  `a_list_over_its_field_takes_a_second_click_only_once_drawn`,
  `a_double_click_selects_a_word_under_a_list_not_yet_drawn`. Agreed by the overseer.

- **A right click's menu goes with its widget and with its screen** (`Core/App.cs`,
  `OpenContextMenu`, a C# bug). It stays open after the widget it is for has left, and keeps the
  pointer's cell on a screen of another size. The port closes it then; a menu the app or a menu
  bar opened has an anchor and is placed again, a bar's going along when layout moves the bar
  (`an_open_menu_follows_a_bar_that_layout_moves`). The stand-in (`parity/oracle/Screens.cs`,
  `HeedSize` and `MenusGoAlong`) closes the same menus. Tests:
  `a_right_clicks_menu_goes_with_the_widget_it_is_for`,
  `a_new_size_closes_a_right_clicks_menu_and_keeps_one_the_app_opened`. Agreed by the overseer.

- **The keyboard comes back whatever order pop-ups close in** (`Core/App.cs`, `PopOverlay`, a C#
  bug). Each overlay gives the keyboard back to who had it when it opened, so one that closes
  under another takes that note with it, and the keyboard ends up nowhere. The port hands the
  note on. The stand-in (`parity/oracle/Screens.cs`, `HandOn`) does the same. Test:
  `the_keyboard_comes_back_whatever_order_pop_ups_close_in`. Agreed by the overseer.

- **A prompt is a modal** (`Widgets/Prompt.cs`, a C# bug). It takes every key, and a press
  beside it still reaches the screen under it. The port lets none past. Under it, as under any
  modal, a press closes nothing. The stand-in (`parity/oracle/Screens.cs`, `Shielded`) swallows
  the same events. Test: `a_press_beside_a_prompt_reaches_nothing`. Agreed by the overseer.
- **A suggestion list is open only while there is one to see** (`Widgets/TextField.cs`,
  `SuggestionPopup`, a C# bug). The original pushes one list and never takes it down: hidden, it
  stays on top of what is opened later, and a field moved or removed still has it. The port
  closes it when there is nothing to show, the keyboard leaves or the field does, and opens
  another that lies just over its field, never over a menu or window above that. A window
  raised by a press or by call takes the lists and menus opened from it along (the oracle moves the
  original's the same way, so that the parity scripts can raise windows). It opens
  scrolled where it was. It goes at once, also where overlays fold shut: what folds is what was
  on screen, and a list with nothing left to offer would fold an empty box. Opening and closing
  it are layout passes of the port's own, and a field of more lines shows a text put in by call
  at the next pass, so the text field scripts put no such field beside a suggesting one
  (`crates/parity/tests/screen.rs`, `one_row_fields`).
  Tests: `a_list_is_open_only_while_it_has_something_to_show`,
  `a_list_goes_at_once_with_its_field_where_overlays_fold_shut`,
  `a_list_closes_when_the_keyboard_leaves_and_opens_when_it_is_back`,
  `a_press_in_a_window_leaves_its_own_list_over_it`,
  `a_window_brought_to_the_front_takes_its_list_and_menu_along`,
  `a_list_that_comes_with_the_keyboard_lies_under_what_was_opened_over_its_field`,
  `a_field_that_returns_has_its_list_with_it`, `a_list_opens_again_scrolled_as_it_was_left`.
  Agreed by the overseer.
- **Only windows are raised** (`Core/App.cs`, `RaiseOnInteract`, a C# bug). A press on a menu,
  picker or finder brings it over what was opened after it, such as its own submenu. The port
  raises windows and modals only; the scripts tell the original's lists the same
  (`RaisesOnInteract`). Test: `a_press_on_a_menu_does_not_raise_it_over_what_was_opened_after_it`.
  Agreed by the overseer.
- **A hint stays in front and changes nothing** (`Core/App.cs`, `PushOverlay`, a C# bug). What
  opens after a tooltip lies over it. The port's hint is always in front, takes no key and no
  press, and leaves the hover alone. Test:
  `a_hint_stays_in_front_of_what_is_opened_and_raised_after_it`. Agreed by the overseer.
- **So does a toast** (`Core/App.cs`, `PushOverlay` and `PopOverlay`, a C# bug). It is a hint to
  the port. In the C# what opens after a toast covers it; its coming and its going drop the hover,
  and with it a tooltip about to show; and as it goes it gives the keyboard back to whoever had it
  seconds ago, if nobody has it now. The scripts put the C#'s toasts in front, put the hover aside
  while one comes or goes, and forget who had the keyboard (`parity/oracle/Screens.cs`,
  `HintsInFront`, `BeforeToast`, `AfterToast`). What is dragged lies over the hints that were
  there before it, in both; a hint in front of a window makes it no less the front one for a
  drag that enters it (`InFront`). Tests (`core/ui/overlay/tests/toast.rs`):
  `a_toast_stays_in_front_of_what_is_opened_or_raised_after_it`,
  `a_toast_leaves_the_hover_and_a_resting_pointer_alone`,
  `a_toast_leaves_the_keyboard_where_it_is_when_it_comes_and_when_it_goes`. Agreed by the
  overseer.

- **A panel folded before it was laid out opens again** (`Widgets/Panel.cs`, `ApplyCollapse`, a
  C# bug). With no size in its style there is none to remember, and opening leaves the rail's
  size of one cell. The port gives back what the style said, none included. The panel scripts
  give every panel a size the way it folds. Test:
  `one_folded_before_it_had_a_size_opens_again`. Agreed by the overseer.
- **A lead chip stays clickable** (`Widgets/Panel.cs`, `Collapsible`, a C# bug). Taking the fold
  away clears `Clickable`, which the lead chip needs too. The port asks for either. The panel
  scripts take the fold from no panel with a lead chip. Test:
  `a_lead_chip_outlives_the_fold_being_taken_away`. Agreed by the overseer.
- **A drag of a divider is no half of a double click** (`Widgets/Divider.cs`, a C# bug). The
  release is left to make a click, drag or not, so two quick drags put the pane back to its
  size. The port clicks as the C# does and pairs no click with one that ended a drag. The panel
  scripts drag no line twice within a double click. Test:
  `two_drags_in_quick_succession_are_no_double_click`. Agreed by the overseer.

## Lists and prompts

`Picker` and `Prompt`. The scripts set `original_look`.

- **Closed before it is heard.** By the time the app hears a prompt's submit or cancel, or a
  list's pick, the overlay is closed and the focus back, so a handler that moves the focus or
  opens the next overlay wins. The C# calls a cancelled prompt's `Cancelled` before the focus
  returns: the scripts have the oracle say it after (`parity/oracle/Screens.cs`, `SayOwed`).
  Tests: `a_handler_of_a_submit_finds_the_prompt_closed_and_its_focus_wins`,
  `a_handler_of_a_cancel_finds_the_prompt_closed_and_may_open_the_next`,
  `a_handler_of_a_pick_finds_the_list_closed_and_its_focus_wins`. Decided by the overseer.
- **A pick closes the list** (`Widgets/Picker.cs`). The C# leaves that to the app; the port's
  `stays_open` does the same, and most scripts set it. The others pop the C#'s list in its
  callback. Tests: `enter_picks_the_row_under_the_cursor_and_esc_picks_nothing`,
  `a_list_that_stays_open_takes_pick_after_pick_until_the_app_closes_it`. Decided by the
  overseer.
- **A click on a scrolled list** (`Widgets/Picker.cs`, `OnMouse`, a C# bug). The C# counts the
  row from the first item, not the first one in sight. Kept under `original_look`. Test:
  `a_click_on_a_scrolled_list_picks_the_line_under_the_pointer`. Agreed by the
  overseer.
- **A list that gets shorter** (`Widgets/Picker.cs`, a C# bug). The C# leaves the cursor past
  the last line: none is lit, and Enter picks the last. Kept under `original_look`. Test:
  `a_list_that_gets_shorter_takes_the_cursor_with_it`. Agreed by the overseer.
- **Backspace takes a whole character.** The C# takes a UTF-16 unit off the query and can
  leave half of a pair, which UTF-8 cannot hold. Agreed by the
  overseer.
- **The oracle's stand-ins.** The C#'s app moves the focus on a prompt's Enter and Esc ahead
  of the prompt; the oracle keeps them from it. What is left of a closed list's size glide, or
  of a closed prompt's click flash, is not counted as animating. Agreed by the
  overseer.

`Finder` closes before it is heard, as the lists above do, and has no `stays_open`: the C#'s
closes on every pick too. Its scripts set `original_look`. Agreed by the overseer.

- **A finder off screen runs no spinner.** The C# spins a closed or hidden finder that is
  still loading. Here nothing wakes the app for a finder nobody sees; the scripts tell the
  oracle's finder nothing once it is closed. Test: `a_finder_off_screen_runs_no_spinner`. Agreed by the
  overseer.
- **A preview overtaken is dropped.** The C# keeps what a preview function that ignores its
  token answers late; the port caches no answer of a cancelled job. The oracle's preview
  honours the token. Agreed by the
  overseer.
- **What the finder scripts keep apart.** Ranking and a preview, or a search and a preview,
  finish in either order in the C#: scripts with previews rank on the frame thread, and those
  with a search and a preview take one key at a time. Rows added to a list long enough to
  be ranked behind the frame may be ranked within the C#'s same frame or not, so the scripts
  add none there. Test: `rows_added_from_another_thread_join_the_list_while_it_is_open`. Agreed by the
  overseer.

## Tree view

The C# holds the cursor, the anchor and a multiple selection as row numbers (`Widgets/TreeView.cs`,
a C# bug); the port holds them as nodes. The scripts keep clear of rows changing above the
selection and of closing a folder with selected nodes in it. Tests are in
`crates/qxtui/src/widgets/tree_view/tests.rs`. The nested input scripts keep one node
selected throughout, wider than the fault needs; flat trees cover several.

- **Rows that change above the selection.** In the C# the same row numbers then name other
  nodes. Here cursor and selection stay on their nodes. Tests:
  `cursor_and_selection_stay_on_their_nodes_while_rows_above_open_and_close`,
  `a_reload_of_the_same_keys_keeps_cursor_and_selection`. Agreed by the overseer.
- **A closed folder takes what it hides out of the selection**, so that a delete or a move never
  acts on what cannot be seen; if that was all of it, the folder is selected. Opening it again
  brings nothing back. Tests: `closing_a_folder_takes_what_it_hides_out_of_the_selection`,
  `a_folder_that_hides_all_of_the_selection_is_selected_instead`. Agreed by the overseer.
- **A node that goes away** hands the cursor, and the anchor, to its next sibling, else the one
  before, else its parent, and is no longer selected. In the C# its row stays selected, so
  whatever node comes into that row is drawn selected, on the selection's background. A script
  whose reload takes the selected node away selects the first row again. Test:
  `a_node_that_goes_hands_the_cursor_to_the_next_then_the_one_before_then_its_parent`. Agreed by the overseer.
- **The mark on what a selected folder holds** is there when the folder is scrolled above the
  view, under a selected folder inside a selected folder, and behind a selected row inside one.
  The C# drops it in all three (`Widgets/TreeView.cs:740`). Tests:
  `a_selected_folder_above_the_view_marks_the_rows_under_it`,
  `a_selected_row_inside_a_selected_folder_does_not_end_its_mark`. Agreed by the overseer.
- **The row under the pointer lights up however the pointer got there.** The C# paints again
  only when the pointer's row number changes (`Core/Widget.cs:615`, a C# bug), so a pointer that
  comes onto a row from the scrollbar beside it, or moves along it after a resize, lights
  nothing. Tests: `a_row_lights_when_the_pointer_comes_onto_it_from_the_scrollbar`,
  `a_row_lights_when_the_pointer_moves_along_it_after_a_resize`. The scripts that light rows
  have the oracle forget the C#'s row number before each input (`parity/oracle/Screens.cs`).
  Agreed by the overseer.
- **A used key or press paints the tree again**, as a used key or mouse event does every widget
  here. The C# paints only what changed, and for its light only a motion asks
  (`Core/Widget.cs:615`, a C# bug). So when the wheel, the right button or an extra button has
  taken the pointer elsewhere, the row it left stays lit longer and the one it is on stays dark,
  after a press on the scrollbar of a tree that fits too (`Widgets/TreeView.cs`, `DragTo`). The
  input scripts that send keys light no row; the mouse scripts that send none do. The overlay
  scripts do both, and with other seeds can differ by this, rarely (5 of 600 runs). Tests:
  `a_key_the_tree_uses_takes_the_light_off_a_row_the_pointer_has_left`,
  `a_press_the_tree_uses_takes_the_light_off_a_row_the_pointer_has_left`,
  `a_key_the_tree_uses_lights_the_row_a_press_took_the_pointer_to`. Agreed by the overseer.
- **A new root ends what a press or a drag had begun** (`Widgets/TreeView.cs:25`, a C# bug).
  Setting the root leaves `_collapseTo`, `_dragArmed` and `_dragThumb` as they were, so the
  release leaves alone selected a node of the tree that is gone, the next motion drags from it,
  or the thumb goes on scrolling the new tree. The port forgets all of them, and the drop mark.
  Test: `what_a_press_began_ends_with_the_tree_it_was_in`. Agreed by the overseer.
- **A pointer that never moved** (`Core/App.cs:1152`, a C# bug). It starts at (0, 0), so a tree
  in the top left corner lights its first row before any mouse is there. In the port the pointer
  is nowhere until it moves; the scripts put the C# one off screen. Test:
  `a_tree_shows_its_hierarchy_with_glyphs`. Agreed by the overseer.
- **A double click resets a split** (`Widgets/Split.cs`, a C# bug, asked for by the user). The
  C#'s drag uses the release on the line, so no click is ever made of it, and its double click
  resets only when called by hand. The port pairs two clicks on the line that did not move; a
  drag between them, or one of them ending a drag, parts them. The scripts press the line no
  faster than a double click. Tests: `keeps_both_panes_their_minimum_and_a_double_click_resets`,
  `only_two_clicks_close_together_reset`, `a_drag_and_a_click_after_it_do_not_reset`,
  `a_drag_that_comes_back_is_not_a_click`, `a_release_off_the_cell_taken_is_not_a_click`.
- **The wheel over a strip with no tabs** (`Widgets/TabStrip.cs`, a C# bug). A turn down sets
  `Selected` to -1, and tells whoever listens. The port leaves the selection; the oracle script
  puts the C#'s back. Test: `the_wheel_over_a_strip_with_no_tabs_leaves_the_selection`.
  Agreed by the overseer.

## Settings

The port's page looks and is laid out differently; the C#'s painting and layout are kept under
`original_look`, which the scripts and benchmarks set. A list (`Setting::list`), a draft with
Save and Cancel, and lighting under the pointer are the port's own.

- **A short value of a choice is centred by its columns** (`Widgets/SettingsView.cs`, a C# bug).
  The C# pads a value shorter than four by its UTF-16 units, so a wide one (`你`) makes the
  control wider than it need be and an emoji sits off centre. The scripts offer no value under
  four columns whose units are not its columns. Test:
  `a_short_value_is_centred_by_the_columns_it_fills`. Agreed by the overseer.
- **Backspace in the search takes one character as drawn** (`Widgets/SettingsView.cs`, a C#
  bug), as it does in a text field. The C# takes one UTF-16 unit, which leaves half a surrogate
  pair, or a letter without its accent. The scripts press no Backspace while the search holds a
  character of more than one unit. Test:
  `backspace_takes_one_character_as_drawn_out_of_the_search`. Agreed by the overseer.

The rest are C# bugs kept under `original_look`, which the scripts set.

- **Space is text while a search is typed** (`Widgets/SettingsView.cs`). The C# flips the chosen
  switch, or runs the chosen action, on the space after any word, so typing `word wrap` turns
  wrapping on. In the port only Enter does then, and the hint says so; with an empty search
  Space flips as before. Test: `space_is_search_text_while_the_search_holds_some`. Agreed by
  the overseer.
- **What the list cuts off takes no press.** A control wider than the list is cut when drawn,
  but the C# presses it where it would be, so a click on the section list changes a setting.
  Test: `a_press_beside_the_list_changes_nothing_of_it`. Agreed by the
  overseer.
- **A number's arrows stay in range**, as the arrow keys do. From a value outside, the C#'s
  `›` can send one that is still outside. Test:
  `an_arrow_brings_a_number_from_outside_its_range_inside`. Agreed by the
  overseer.
- **Nothing is drawn over the box.** A long title, or a long search that finds nothing, is cut
  with `…`, and the caret of a cut search stands after what is shown. The C# writes over the
  cross, the corner and the border. Test: `what_is_too_long_is_cut_inside_the_box`. Agreed by
  the overseer.

