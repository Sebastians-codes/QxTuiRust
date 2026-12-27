//! The sets of words a language knows. Every word of a line is looked up in them, so they hash
//! with a multiplication a few bytes rather than with the standard library's guard against chosen
//! keys: the keys here are a language's own.

use std::collections::HashSet;
use std::hash::{BuildHasherDefault, Hasher};

/// A set of words, as a [`Language`](super::Language) keeps them.
pub type Words = HashSet<String, BuildHasherDefault<WordHasher>>;

#[derive(Default)]
pub struct WordHasher(u64);

impl WordHasher {
    #[inline]
    fn add(&mut self, block: u64) {
        self.0 = (self.0.rotate_left(5) ^ block).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl Hasher for WordHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let (blocks, rest) = bytes.as_chunks::<8>();
        for &block in blocks {
            self.add(u64::from_le_bytes(block));
        }
        if !rest.is_empty() {
            self.add(rest.iter().rev().fold(0, |block, &b| block << 8 | u64::from(b)));
        }
    }

    // how a str ends what it wrote
    #[inline]
    fn write_u8(&mut self, byte: u8) {
        self.add(u64::from(byte));
    }

    #[inline]
    fn finish(&self) -> u64 {
        // the table takes its place from the low bits and its tag from the high ones
        self.0.rotate_left(26)
    }
}
