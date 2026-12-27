//! Looking for a byte, sixteen at a time where the machine can.

/// The first place of `a` or `b` in `bytes`.
#[inline]
pub fn either(bytes: &[u8], a: u8, b: u8) -> Option<usize> {
    #[cfg(target_arch = "x86_64")]
    if bytes.len() >= 16 {
        // SAFETY: SSE2 is part of every x86_64.
        return unsafe { either_sse2(bytes, a, b) };
    }
    either_one_by_one(bytes, a, b)
}

#[inline]
fn either_one_by_one(bytes: &[u8], a: u8, b: u8) -> Option<usize> {
    bytes.iter().position(|&byte| byte == a || byte == b)
}

/// [`either`] for sixteen bytes or more.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
fn either_sse2(bytes: &[u8], a: u8, b: u8) -> Option<usize> {
    use std::arch::x86_64::{
        _mm_cmpeq_epi8, _mm_loadu_si128, _mm_movemask_epi8, _mm_or_si128, _mm_set1_epi8,
    };
    let (a, b) = (_mm_set1_epi8(a as i8), _mm_set1_epi8(b as i8));
    let found = |block: &[u8; 16]| {
        // SAFETY: the load reads the block's sixteen bytes, at any alignment.
        let block = unsafe { _mm_loadu_si128(block.as_ptr().cast()) };
        let hits = _mm_or_si128(_mm_cmpeq_epi8(block, a), _mm_cmpeq_epi8(block, b));
        _mm_movemask_epi8(hits) as u32
    };
    let (blocks, rest) = bytes.as_chunks::<16>();
    for (i, block) in blocks.iter().enumerate() {
        let hits = found(block);
        if hits != 0 {
            return Some(i * 16 + hits.trailing_zeros() as usize);
        }
    }
    if rest.is_empty() {
        return None;
    }
    // the last sixteen bytes again: what was seen above had no hit
    let hits = found(bytes.last_chunk()?);
    (hits != 0).then(|| bytes.len() - 16 + hits.trailing_zeros() as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_find_what_one_by_one_finds() {
        let mut seed = 7u64;
        let mut below = move |n: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as usize % n
        };
        for _ in 0..20_000 {
            // few hits, so that they land late and at the ends as often as early
            let spread = [2, 40, 256][below(3)];
            let bytes: Vec<u8> = (0..below(70)).map(|_| below(spread) as u8).collect();
            let (a, b) = (below(spread) as u8, below(spread) as u8);
            assert_eq!(either(&bytes, a, b), either_one_by_one(&bytes, a, b), "{bytes:?} {a} {b}");
        }
    }
}
