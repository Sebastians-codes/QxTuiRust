//! Runs of cells compared four at a time: the diff and the writer spend much of a quiet
//! screen's frame finding where it next differs.

use super::Cell;

const BLOCK: usize = 4;

/// How many cells from the front are the same in both.
#[inline]
pub(super) fn equal_run(a: &[Cell], b: &[Cell]) -> usize {
    run::<false>(a, b)
}

/// How many cells from the front are the same in both and [`Cell::is_simple`].
#[inline]
pub(super) fn unchanged_simple_run(a: &[Cell], b: &[Cell]) -> usize {
    run::<true>(a, b)
}

/// The first row from `from` on that is marked, or how many rows there are: on a quiet screen
/// nearly none is, and looking for them is most of the frame.
#[inline]
pub(super) fn next_marked(rows: &[bool], from: usize) -> usize {
    const BLOCK: usize = 16;
    let (blocks, _) = rows[from..].as_chunks::<BLOCK>();
    let clean = BLOCK * blocks.iter().take_while(|&&block| block == [false; BLOCK]).count();
    let left = &rows[from + clean..];
    from + clean + left.iter().position(|&marked| marked).unwrap_or(left.len())
}

#[inline(always)]
fn holds<const SIMPLE: bool>(a: &Cell, b: &Cell) -> bool {
    a.equals(b) && (!SIMPLE || a.is_simple())
}

#[inline(always)]
fn run<const SIMPLE: bool>(a: &[Cell], b: &[Cell]) -> usize {
    let n = a.len().min(b.len());
    let (a, b) = (&a[..n], &b[..n]);
    // most runs in text end at once: no block for those
    if n == 0 || !holds::<SIMPLE>(&a[0], &b[0]) {
        return 0;
    }
    let (blocks_a, rest_a) = a.as_chunks::<BLOCK>();
    let (blocks_b, rest_b) = b.as_chunks::<BLOCK>();
    let mut at = 0;
    for (x, y) in blocks_a.iter().zip(blocks_b) {
        let held = block::<SIMPLE>(x, y);
        if held < BLOCK {
            return at + held;
        }
        at += BLOCK;
    }
    at + rest_a.iter().zip(rest_b).take_while(|(x, y)| holds::<SIMPLE>(x, y)).count()
}

/// How many cells from the front of a block hold.
#[cfg(not(target_arch = "x86_64"))]
use portable as block;
#[cfg(target_arch = "x86_64")]
use sse2 as block;

#[cfg(any(test, not(target_arch = "x86_64")))]
fn portable<const SIMPLE: bool>(a: &[Cell; BLOCK], b: &[Cell; BLOCK]) -> usize {
    a.iter().zip(b).take_while(|(x, y)| holds::<SIMPLE>(x, y)).count()
}

/// One mask for the block and no branch per cell: where a run ends is rarely predictable.
#[cfg(target_arch = "x86_64")]
#[inline(always)]
fn sse2<const SIMPLE: bool>(a: &[Cell; BLOCK], b: &[Cell; BLOCK]) -> usize {
    use std::arch::x86_64::{
        __m128i, _mm_and_si128, _mm_cmpeq_epi32, _mm_cmplt_epi32, _mm_load_si128,
        _mm_movemask_epi8, _mm_packs_epi16, _mm_packs_epi32, _mm_set_epi32, _mm_set1_epi32,
    };
    // SAFETY: SSE2 is part of every x86_64, and each load reads one `Cell`: 16 initialised
    // bytes with no padding, aligned to 16.
    unsafe {
        let load = |c: &Cell| _mm_load_si128(std::ptr::from_ref(c).cast::<__m128i>());
        // a cell's glyph is its last word
        let glyph = _mm_set_epi32(Cell::SIMPLE_MASK as i32, 0, 0, 0);
        let limit = _mm_set1_epi32(Cell::SIMPLE_LIMIT as i32);
        let one = |k: usize| {
            let x = load(&a[k]);
            let same = _mm_cmpeq_epi32(x, load(&b[k]));
            if SIMPLE {
                // the three colour words are masked to 0, which is below the limit
                _mm_and_si128(same, _mm_cmplt_epi32(_mm_and_si128(x, glyph), limit))
            } else {
                same
            }
        };
        let low = _mm_packs_epi32(one(0), one(1));
        let high = _mm_packs_epi32(one(2), one(3));
        // four bits a cell
        let held = _mm_movemask_epi8(_mm_packs_epi16(low, high)) as u32;
        (held.trailing_ones() / 4) as usize
    }
}

#[cfg(test)]
mod tests;
