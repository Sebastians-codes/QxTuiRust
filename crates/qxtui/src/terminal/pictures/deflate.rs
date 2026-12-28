//! Just enough of zlib to make pictures smaller on their way as text: matches found by one look
//! into a table and the format's fixed codes. Pictures from programs are mostly flat areas and
//! repeated rows, which this finds; what it leaves on the table is paid with far less time.

/// How far back a match may lie.
const WINDOW: usize = 32 * 1024;
const LONGEST: usize = 258;
const HASH_BITS: u32 = 14;

/// First length (or distance) of each code, and how many further bits say which one it is.
pub const LENGTHS: [(u16, u8); 29] = codes(3, 4);
pub const DISTANCES: [(u16, u8); 30] = codes(1, 2);

/// Both tables follow one rule: `group` codes for each number of further bits, the first two
/// groups with none.
const fn codes<const N: usize>(first: u16, group: usize) -> [(u16, u8); N] {
    let mut table = [(0, 0); N];
    let (mut at, mut i) = (first, 0);
    while i < N {
        let bits = if i < 2 * group { 0 } else { i / group - 1 };
        table[i] = (at, bits as u8);
        at = at.saturating_add(1 << bits);
        i += 1;
    }
    // the longest length has a code of its own
    if group == 4 {
        table[N - 1] = (LONGEST as u16, 0);
    }
    table
}

struct Bits<'a> {
    out: &'a mut Vec<u8>,
    held: u64,
    count: u32,
}

impl Bits<'_> {
    /// Lowest bit first.
    fn put(&mut self, value: u32, bits: u32) {
        self.held |= u64::from(value) << self.count;
        self.count += bits;
        while self.count >= 8 {
            self.out.push(self.held as u8);
            self.held >>= 8;
            self.count -= 8;
        }
    }

    /// A code: highest bit first.
    fn code(&mut self, code: u32, bits: u32) {
        self.put(code.reverse_bits() >> (32 - bits), bits);
    }

    /// A byte, the end (256) or a length's code, as the fixed table has them.
    fn symbol(&mut self, symbol: u32) {
        match symbol {
            0..144 => self.code(0x30 + symbol, 8),
            144..256 => self.code(0x190 + symbol - 144, 9),
            256..280 => self.code(symbol - 256, 7),
            _ => self.code(0xC0 + symbol - 280, 8),
        }
    }

    fn repeat(&mut self, length: usize, distance: usize) {
        let i = LENGTHS.partition_point(|&(first, _)| usize::from(first) <= length) - 1;
        let (first, bits) = LENGTHS[i];
        self.symbol(257 + i as u32);
        self.put((length - usize::from(first)) as u32, bits.into());
        let i = DISTANCES.partition_point(|&(first, _)| usize::from(first) <= distance) - 1;
        let (first, bits) = DISTANCES[i];
        self.code(i as u32, 5);
        self.put((distance - usize::from(first)) as u32, bits.into());
    }
}

/// `bytes` as a zlib stream.
pub fn zlib(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() / 4 + 64);
    out.extend_from_slice(&[0x78, 0x01]);
    let mut bits = Bits { out: &mut out, held: 0, count: 0 };
    // one block, the last, with the fixed codes
    bits.put(1, 1);
    bits.put(1, 2);
    // where four bytes with this hash were last seen, plus one
    let mut seen = vec![0u32; 1 << HASH_BITS];
    let mut at = 0;
    while at < bytes.len() {
        let mut length = 0;
        let mut distance = 0;
        if let Some(four) = bytes[at..].first_chunk::<4>() {
            let hash = u32::from_le_bytes(*four).wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS);
            let before = seen[hash as usize] as usize;
            seen[hash as usize] = at as u32 + 1;
            if before > 0 && at + 1 - before <= WINDOW {
                distance = at + 1 - before;
                length = same(&bytes[before - 1..], &bytes[at..]);
            }
        }
        if length >= 4 {
            bits.repeat(length, distance);
            at += length;
        } else {
            bits.symbol(bytes[at].into());
            at += 1;
        }
    }
    bits.symbol(256);
    bits.put(0, 7); // to the end of a byte
    out.extend_from_slice(&adler(bytes).to_be_bytes());
    out
}

/// How many bytes at the start of both are the same, at most [`LONGEST`].
fn same(a: &[u8], b: &[u8]) -> usize {
    let most = b.len().min(LONGEST);
    let mut n = 0;
    for (a, b) in a[..most].chunks(8).zip(b[..most].chunks(8)) {
        if a != b {
            return n + a.iter().zip(b).take_while(|(a, b)| a == b).count();
        }
        n += a.len();
    }
    n
}

fn adler(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    // as many as cannot run over
    for chunk in bytes.chunks(5552) {
        for &byte in chunk {
            a += u32::from(byte);
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    b << 16 | a
}
