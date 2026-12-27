//! The line differences between two texts, by Myers' algorithm (what git and gitsigns use).

use std::cell::RefCell;

/// The cost past which [`diff`] is usually asked to give up.
pub const MAX_COST: usize = 4000;

/// A stretch that differs between two texts: `old_count` lines from `old_start` of the old one
/// became `new_count` lines from `new_start` of the new one (lines from 0). A count of 0 is a
/// pure insertion or deletion, at that line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub old_start: usize,
    pub old_count: usize,
    pub new_start: usize,
    pub new_count: usize,
}

/// The longest trace kept for the next diff: one of a few thousand edits is let go.
const KEPT_TRACE: usize = 1 << 20;

thread_local! {
    static TRACE: RefCell<Vec<i32>> = const { RefCell::new(Vec::new()) };
}

/// The hunks that turn `old` into `new`, in order. Give lines as numbers (hashes, say), so
/// each is hashed once and the old side's are kept between diffs. The common start and end are
/// skipped first, so an edit in a big file costs the size of what changed, not of the file. A
/// pair too different to diff within `max_cost` edits comes back as one hunk over the
/// differing middle: still right, only coarser.
pub fn diff<T: PartialEq>(old: &[T], new: &[T], max_cost: usize) -> Vec<Hunk> {
    let prefix = common_start(old, new);
    let (a, b) = (&old[prefix..], &new[prefix..]);
    let suffix = common_end(a, b);
    let (a, b) = (&a[..a.len() - suffix], &b[..b.len() - suffix]);
    let whole =
        Hunk { old_start: prefix, old_count: a.len(), new_start: prefix, new_count: b.len() };
    if a.is_empty() && b.is_empty() {
        return Vec::new();
    }
    if a.is_empty() || b.is_empty() {
        return vec![whole];
    }
    let moves = TRACE.with_borrow_mut(|trace| {
        let moves = moves(a, b, max_cost, trace);
        if trace.capacity() > KEPT_TRACE {
            *trace = Vec::new();
        }
        moves
    });
    let Some(moves) = moves else { return vec![whole] };

    let mut hunks = Vec::new();
    let (mut oi, mut ni) = (prefix, prefix);
    let mut moves = moves.into_iter().peekable();
    while let Some(first) = moves.next() {
        if first == Move::Same {
            (oi, ni) = (oi + 1, ni + 1);
            continue;
        }
        let (old_start, new_start) = (oi, ni);
        let mut next = Some(first);
        while let Some(m) = next {
            if m == Move::Delete {
                oi += 1;
            } else {
                ni += 1;
            }
            next = moves.next_if(|&m| m != Move::Same);
        }
        hunks.push(Hunk {
            old_start,
            old_count: oi - old_start,
            new_start,
            new_count: ni - new_start,
        });
    }
    hunks
}

/// How many lines the two begin with alike. Whole blocks go first: the standard library
/// compares slices of plain numbers as memory.
fn common_start<T: PartialEq>(a: &[T], b: &[T]) -> usize {
    let blocks = a.as_chunks::<32>().0.iter().zip(b.as_chunks::<32>().0);
    let same = 32 * blocks.take_while(|(a, b)| a == b).count();
    same + a[same..].iter().zip(&b[same..]).take_while(|(a, b)| a == b).count()
}

/// [`common_start`] from the other end.
fn common_end<T: PartialEq>(a: &[T], b: &[T]) -> usize {
    let blocks = a.as_rchunks::<32>().1.iter().rev().zip(b.as_rchunks::<32>().1.iter().rev());
    let same = 32 * blocks.take_while(|(a, b)| a == b).count();
    let (a, b) = (&a[..a.len() - same], &b[..b.len() - same]);
    same + a.iter().rev().zip(b.iter().rev()).take_while(|(a, b)| a == b).count()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Move {
    Same,
    Delete,
    Insert,
}

/// Where round `d` of the search begins in its trace: the rounds before it hold one reach for
/// each of their diagonals, 1 + 2 + … + d.
fn round(d: usize) -> usize {
    d * (d + 1) / 2
}

/// Myers' greedy forward search: the moves from `a` to `b`, `None` past `max_cost` edits. The
/// trace keeps each round's reach, so memory is O(cost²), bounded by `max_cost`.
fn moves<T: PartialEq>(
    a: &[T],
    b: &[T],
    max_cost: usize,
    trace: &mut Vec<i32>,
) -> Option<Vec<Move>> {
    // i32 keeps the trace at half the memory: no text comes near 2^31 lines
    let (n, m) = (a.len() as i32, b.len() as i32);
    let most = (a.len() + b.len()).min(max_cost);
    // round d reaches on the diagonals -d, -d+2, …, d, each from the two beside it in the
    // round before, which lies just ahead of it
    trace.clear();
    let mut found = None;
    'search: for d in 0..=most {
        trace.resize(round(d + 1), 0);
        let (done, new) = trace.split_at_mut(round(d));
        let before = &done[done.len() - d..];
        let mut below = -1;
        for (i, slot) in new.iter_mut().enumerate() {
            let k = 2 * i as i32 - d as i32;
            let above = before.get(i).copied();
            let mut x = match above {
                Some(above) if i == 0 || below < above => above,
                _ => below + 1,
            };
            below = above.unwrap_or(below);
            let mut y = x - k;
            // the slice ends are the loop's ends: one test each, not a bounds check as well
            while let (Some(p), Some(q)) = (a.get(x as usize), b.get(y as usize))
                && p == q
            {
                (x, y) = (x + 1, y + 1);
            }
            *slot = x;
            if x >= n && y >= m {
                found = Some(d);
                break 'search;
            }
        }
    }
    let found = found?;

    // walk back from the end through the rounds
    let mut moves = Vec::with_capacity((n + m) as usize);
    let (mut x, mut y) = (n, m);
    for d in (0..=found).rev() {
        let k = x - y;
        let (prev_x, prev_k) = if d == 0 {
            (0, 0)
        } else {
            let (d, before) = (d as i32, &trace[round(d - 1)..round(d)]);
            let reach = |k: i32| before[((k + d - 1) / 2) as usize];
            let prev_k =
                if k == -d || (k != d && reach(k - 1) < reach(k + 1)) { k + 1 } else { k - 1 };
            (reach(prev_k), prev_k)
        };
        let prev_y = prev_x - prev_k;
        while x > prev_x && y > prev_y {
            moves.push(Move::Same);
            (x, y) = (x - 1, y - 1);
        }
        if d > 0 {
            moves.push(if x == prev_x { Move::Insert } else { Move::Delete });
            (x, y) = (prev_x, prev_y);
        }
    }
    moves.reverse();
    Some(moves)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hunk(old_start: usize, old_count: usize, new_start: usize, new_count: usize) -> Hunk {
        Hunk { old_start, old_count, new_start, new_count }
    }

    fn apply(a: &[u32], b: &[u32], hunks: &[Hunk]) -> Vec<u32> {
        let (mut result, mut oi) = (Vec::new(), 0);
        for h in hunks {
            assert!(h.old_start >= oi);
            result.extend_from_slice(&a[oi..h.old_start]);
            result.extend_from_slice(&b[h.new_start..h.new_start + h.new_count]);
            oi = h.old_start + h.old_count;
        }
        result.extend_from_slice(&a[oi..]);
        result
    }

    /// The fewest deletions plus insertions, by the textbook table.
    fn least(a: &[u32], b: &[u32]) -> usize {
        let mut row: Vec<usize> = (0..=b.len()).rev().collect();
        for i in (0..a.len()).rev() {
            let mut next = vec![a.len() - i; b.len() + 1];
            for j in (0..b.len()).rev() {
                next[j] = if a[i] == b[j] { row[j + 1] } else { 1 + row[j].min(next[j + 1]) };
            }
            row = next;
        }
        row[0]
    }

    #[test]
    fn random_texts_diff_to_the_new_one_with_the_fewest_edits() {
        let mut seed = 1u64;
        let mut below = move |n: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as usize % n
        };
        for _ in 0..1800 {
            let a: Vec<u32> = (0..below(30)).map(|_| below(4) as u32).collect();
            let mut b = a.clone();
            for _ in 0..below(6) {
                if below(2) == 0 && !b.is_empty() {
                    b.remove(below(b.len()));
                } else {
                    b.insert(below(b.len() + 1), below(4) as u32);
                }
            }
            let hunks = diff(&a, &b, MAX_COST);
            assert_eq!(apply(&a, &b, &hunks), b, "{a:?}");
            let edits: usize = hunks.iter().map(|h| h.old_count + h.new_count).sum();
            assert_eq!(edits, least(&a, &b), "{a:?} {b:?}");
        }
    }

    #[test]
    fn the_common_ends_are_found_across_their_blocks() {
        let old: Vec<u32> = (0..200).collect();
        for at in 0..old.len() {
            let mut new = old.clone();
            new[at] = 1000;
            assert_eq!(diff(&old, &new, MAX_COST), [hunk(at, 1, at, 1)]);
            new.remove(at);
            assert_eq!(diff(&old, &new, MAX_COST), [hunk(at, 1, at, 0)]);
        }
    }

    #[test]
    fn shapes() {
        let d = |a: &[u32], b: &[u32]| diff(a, b, MAX_COST);
        assert_eq!(d(&[1, 2, 3], &[1, 2, 3]), []);
        assert_eq!(d(&[1, 3], &[1, 2, 3]), [hunk(1, 0, 1, 1)]); // added
        assert_eq!(d(&[1, 2, 3], &[1, 3]), [hunk(1, 1, 1, 0)]); // deleted
        assert_eq!(d(&[1, 2, 3], &[1, 9, 3]), [hunk(1, 1, 1, 1)]); // changed
        assert_eq!(d(&[], &[5, 6]), [hunk(0, 0, 0, 2)]);
    }

    #[test]
    fn a_big_file_with_one_edit() {
        let a: Vec<usize> = (0..1_000_000).collect();
        let mut b = a.clone();
        b[500_000] = 0;
        assert_eq!(diff(&a, &b, MAX_COST), [hunk(500_000, 1, 500_000, 1)]);
    }

    #[test]
    fn too_different_is_one_hunk_still_right() {
        let a: Vec<u32> = (0..5000).collect();
        let b: Vec<u32> = (10_000..15_000).collect();
        assert_eq!(diff(&a, &b, 100), [hunk(0, 5000, 0, 5000)]);
    }
}
