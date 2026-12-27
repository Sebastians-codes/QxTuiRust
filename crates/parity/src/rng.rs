//! The generator behind random scripts and benchmark scenes: the same in C# (Bench.Rng).

/// xorshift64*: small, fast, and the same numbers everywhere.
#[derive(Clone)]
pub struct Rng(u64);

impl Rng {
    pub const fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    pub const fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// 0..n
    pub const fn below(&mut self, n: i32) -> i32 {
        ((self.next() >> 32).wrapping_mul(n as u64) >> 32) as i32
    }

    /// from..to
    pub const fn range(&mut self, from: i32, to: i32) -> i32 {
        from + self.below(to - from)
    }

    /// True once in `n` times.
    pub const fn one_in(&mut self, n: i32) -> bool {
        self.below(n) == 0
    }

    pub fn pick<'a, T>(&mut self, from: &'a [T]) -> &'a T {
        &from[self.below(from.len() as i32) as usize]
    }
}
