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

/// The most words of the search's trail kept for the next diff: enough for [`MAX_COST`], a
/// longer one is let go.
const KEPT_WORDS: usize = 1 << 17;

/// What a search works in.
#[derive(Default)]
struct Search {
    /// How far the latest round got on each of its diagonals.
    reach: Vec<i32>,
    /// One bit for each diagonal of each round: whether it went on from the one above it.
    trail: Vec<u64>,
    /// The edits of the way found, the last first.
    edits: Vec<Move>,
}

thread_local! {
    static SEARCH: RefCell<Search> = RefCell::default();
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
    let moves = SEARCH.with_borrow_mut(|search| {
        let moves = moves(a, b, max_cost, search);
        if search.trail.capacity() > KEPT_WORDS {
            *search = Search::default();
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

/// The words of the trail before round `d`'s: a round has d+1 bits, in whole words.
fn words_before(d: usize) -> usize {
    let (full, rest) = (d / 64, d % 64);
    32 * full * full.wrapping_sub(1) + 64 * full + rest * (full + 1)
}

/// Myers' greedy forward search: the moves from `a` to `b`, `None` past `max_cost` edits. Only
/// which way each round turned is kept: following those from the start finds the same places.
/// That is a bit for every diagonal of every round, so memory is O(cost²) bits.
fn moves<T: PartialEq>(
    a: &[T],
    b: &[T],
    max_cost: usize,
    search: &mut Search,
) -> Option<Vec<Move>> {
    // i32 keeps the reach small: no text comes near 2^31 lines
    let (n, m) = (a.len() as i32, b.len() as i32);
    let most = (a.len() + b.len()).min(max_cost);
    let Search { reach, trail, edits } = search;
    reach.clear();
    trail.clear();
    let mut found = None;
    // round d reaches on the diagonals -d, -d+2, …, d, each from the two beside it in the
    // round before, which lies just ahead of it
    'search: for d in 0..=most {
        // the last diagonal is new, with nothing above it: a reach that loses to any other
        reach.push(if d == 0 { 0 } else { -1 });
        // and the first has nothing below it
        let mut below = i32::MIN;
        let mut k = -(d as i32);
        // a round's bits fill words of their own
        for diagonals in reach.chunks_mut(64) {
            let mut word = 0;
            for (bit, slot) in diagonals.iter_mut().enumerate() {
                let above = *slot;
                word |= u64::from(below < above) << bit;
                let mut x = above.max(below.wrapping_add(1));
                below = above;
                let mut y = x - k;
                // the slice ends are the loop's ends: one test each, not a bounds check as well
                while let (Some(p), Some(q)) = (a.get(x as usize), b.get(y as usize))
                    && p == q
                {
                    (x, y) = (x + 1, y + 1);
                }
                *slot = x;
                if x >= n && y >= m {
                    trail.push(word);
                    found = Some(d);
                    break 'search;
                }
                k += 2;
            }
            trail.push(word);
        }
    }
    let found = found?;

    // back from the end through the turns
    edits.clear();
    let mut k = n - m;
    for d in (1..=found).rev() {
        let i = (k + d as i32) as usize / 2;
        let from_above = trail[words_before(d) + i / 64] >> (i % 64) & 1 == 1;
        edits.push(if from_above { Move::Insert } else { Move::Delete });
        k += if from_above { 1 } else { -1 };
    }

    // and forth again: after each turn, as far as the lines are alike
    let mut moves = Vec::with_capacity(a.len() + b.len());
    let (mut x, mut y) = (0, 0);
    let mut edits = edits.iter().rev();
    loop {
        let same = common_start(&a[x..], &b[y..]);
        moves.resize(moves.len() + same, Move::Same);
        (x, y) = (x + same, y + same);
        let Some(&edit) = edits.next() else { break };
        moves.push(edit);
        match edit {
            Move::Insert => y += 1,
            _ => x += 1,
        }
    }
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
