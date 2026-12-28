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

/// How many cells from the front plainly differ. Ends early at a character past U+FFFF, which
/// can count as the same as another one.
#[inline]
pub(super) fn changed_run(a: &[Cell], b: &[Cell]) -> usize {
    let n = a.len().min(b.len());
    let (a, b) = (&a[..n], &b[..n]);
    let (blocks_a, rest_a) = a.as_chunks::<BLOCK>();
    let (blocks_b, rest_b) = b.as_chunks::<BLOCK>();
    let mut at = 0;
    for (x, y) in blocks_a.iter().zip(blocks_b) {
        #[cfg(target_arch = "x86_64")]
        let changed = changed_sse2(x, y);
        #[cfg(not(target_arch = "x86_64"))]
        let changed = changed_portable(x, y);
        if changed < BLOCK {
            return at + changed;
        }
        at += BLOCK;
    }
    at + changed_portable(rest_a, rest_b)
}

/// Whether the whole block is `cell`.
#[inline(always)]
pub(super) fn all_are(block: &[Cell; BLOCK], cell: &Cell) -> bool {
    #[cfg(target_arch = "x86_64")]
    return all_are_sse2(block, cell);
    #[cfg(not(target_arch = "x86_64"))]
    return block.iter().all(|c| c.equals(cell));
}

/// Four cells are three registers; the glyphs are the words 2, 5, 8 and 11.
#[cfg(target_arch = "x86_64")]
#[inline(always)]
fn load3(b: &[Cell; BLOCK]) -> [std::arch::x86_64::__m128i; 3] {
    use std::arch::x86_64::{__m128i, _mm_loadu_si128};
    let p = b.as_ptr().cast::<__m128i>();
    // SAFETY: a block is 48 initialised bytes without padding.
    unsafe { [_mm_loadu_si128(p), _mm_loadu_si128(p.add(1)), _mm_loadu_si128(p.add(2))] }
}

/// One bit a word of three registers of all-ones or zero words.
#[cfg(target_arch = "x86_64")]
#[inline(always)]
fn bits3(m: [std::arch::x86_64::__m128i; 3]) -> u32 {
    use std::arch::x86_64::{_mm_movemask_epi8, _mm_packs_epi16, _mm_packs_epi32};
    // SAFETY: SSE2 is part of every x86_64.
    unsafe {
        let low = _mm_packs_epi32(m[0], m[1]);
        let high = _mm_packs_epi32(m[2], m[2]);
        _mm_movemask_epi8(_mm_packs_epi16(low, high)) as u32 & 0xFFF
    }
}

#[cfg(target_arch = "x86_64")]
#[inline(always)]
fn glyph_words(v: u32) -> [std::arch::x86_64::__m128i; 3] {
    use std::arch::x86_64::_mm_set_epi32;
    let v = v as i32;
    // SAFETY: SSE2 is part of every x86_64.
    unsafe { [_mm_set_epi32(0, v, 0, 0), _mm_set_epi32(0, 0, v, 0), _mm_set_epi32(v, 0, 0, v)] }
}

#[cfg(target_arch = "x86_64")]
#[inline(always)]
fn all_are_sse2(block: &[Cell; BLOCK], cell: &Cell) -> bool {
    use std::arch::x86_64::{_mm_and_si128, _mm_cmpeq_epi32, _mm_movemask_epi8};
    let (a, b) = (load3(block), load3(&[*cell; BLOCK]));
    // SAFETY: SSE2 is part of every x86_64.
    unsafe {
        let s = |i: usize| _mm_cmpeq_epi32(a[i], b[i]);
        _mm_movemask_epi8(_mm_and_si128(_mm_and_si128(s(0), s(1)), s(2))) == 0xFFFF
    }
}

fn changed_portable(a: &[Cell], b: &[Cell]) -> usize {
    a.iter().zip(b).take_while(|(x, y)| !x.equals(y) && !x.may_be_past_bmp()).count()
}

#[cfg(target_arch = "x86_64")]
#[inline(always)]
fn changed_sse2(a: &[Cell; BLOCK], b: &[Cell; BLOCK]) -> usize {
    use std::arch::x86_64::{_mm_and_si128, _mm_cmpeq_epi32, _mm_setzero_si128};
    let (x, y, past) = (load3(a), load3(b), glyph_words(Cell::PAST_BMP));
    // SAFETY: SSE2 is part of every x86_64.
    unsafe {
        let same = bits3(std::array::from_fn(|i| _mm_cmpeq_epi32(x[i], y[i])));
        let near = bits3(std::array::from_fn(|i| {
            _mm_cmpeq_epi32(_mm_and_si128(x[i], past[i]), _mm_setzero_si128())
        }));
        let same = same & same >> 1 & same >> 2 & 0o1111 | 1 << 12;
        (same.trailing_zeros() / 3).min(near.trailing_ones() / 3) as usize
    }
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
    use std::arch::x86_64::{_mm_and_si128, _mm_cmpeq_epi32, _mm_cmplt_epi32, _mm_set1_epi32};
    let (x, y) = (load3(a), load3(b));
    let glyph = glyph_words(Cell::SIMPLE_MASK);
    // SAFETY: SSE2 is part of every x86_64.
    unsafe {
        let limit = _mm_set1_epi32(Cell::SIMPLE_LIMIT as i32);
        let held = bits3(std::array::from_fn(|i| {
            let same = _mm_cmpeq_epi32(x[i], y[i]);
            if SIMPLE {
                _mm_and_si128(same, _mm_cmplt_epi32(_mm_and_si128(x[i], glyph[i]), limit))
            } else {
                same
            }
        }));
        (held.trailing_ones() / 3) as usize
    }
}

#[cfg(test)]
mod tests;
