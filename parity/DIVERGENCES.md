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
