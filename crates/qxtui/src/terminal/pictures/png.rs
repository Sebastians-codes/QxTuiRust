//! Reads PNG files, for terminals that show pixels but not files. An interlaced one is not
//! read; one too damaged to unpack gives nothing.

use super::{Format, Still};
use crate::Size;

/// Nothing larger is unpacked.
const MOST_PIXELS: u64 = 1 << 26;

struct Header {
    size: Size,
    depth: u8,
    kind: u8,
    interlaced: bool,
}

impl Header {
    fn read(chunk: &[u8]) -> Option<Self> {
        let &[a, b, c, d, e, f, g, h, depth, kind, 0, 0, interlaced] = chunk else { return None };
        let (w, h) = (u32::from_be_bytes([a, b, c, d]), u32::from_be_bytes([e, f, g, h]));
        let known = match kind {
            0 => matches!(depth, 1 | 2 | 4 | 8 | 16),
            2 | 4 | 6 => matches!(depth, 8 | 16),
            3 => matches!(depth, 1 | 2 | 4 | 8),
            _ => false,
        };
        if !known || w == 0 || h == 0 || u64::from(w) * u64::from(h) > MOST_PIXELS {
            return None;
        }
        let size = Size::new(w as i32, h as i32);
        Some(Self { size, depth, kind, interlaced: interlaced != 0 })
    }

    fn samples(&self) -> usize {
        [1, 0, 3, 1, 2, 0, 4][self.kind as usize]
    }

    /// Bytes of one row.
    fn row(&self) -> usize {
        (self.size.w as usize * self.samples() * self.depth as usize).div_ceil(8)
    }
}

const START: &[u8] = b"\x89PNG\r\n\x1a\n";

/// The size of a PNG file [`decode`] may read.
pub fn size(file: &[u8]) -> Option<Size> {
    // a file starts with its header, 13 bytes long
    let header = file.strip_prefix(START)?.strip_prefix(b"\0\0\0\x0dIHDR")?.get(..13)?;
    Header::read(header).filter(|header| !header.interlaced).map(|header| header.size)
}

/// The pixels of the PNG file `file`.
pub fn decode(file: &[u8]) -> Option<Still> {
    let mut rest = file.strip_prefix(START)?;
    let mut header = None;
    let mut packed = Vec::new();
    let (mut palette, mut clear): (&[u8], &[u8]) = (&[], &[]);
    while let Some((head, tail)) = rest.split_first_chunk::<8>() {
        let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let chunk = tail.get(..len)?;
        match &head[4..] {
            b"IHDR" => header = Some(Header::read(chunk)?),
            b"PLTE" => palette = chunk,
            b"tRNS" => clear = chunk,
            b"IDAT" => packed.extend_from_slice(chunk),
            b"IEND" => break,
            _ => {}
        }
        rest = tail.get(len + 4..)?;
    }
    let header = header.filter(|h| !h.interlaced)?;
    let (row, high) = (header.row(), header.size.h as usize);
    let mut plain = unpack(packed.get(2..)?, (row + 1) * high)?;
    unfilter(&mut plain, row, (header.samples() * header.depth as usize).div_ceil(8))?;

    let palette = palette.as_chunks::<3>().0;
    let mut out = Vec::with_capacity(header.size.w as usize * high * 4);
    for row in plain.chunks_exact(row + 1) {
        pixels(&header, &row[1..], palette, clear, &mut out);
    }
    let alpha = matches!(header.kind, 4 | 6) || !clear.is_empty();
    let format = if alpha { Format::Rgba } else { Format::Rgbx };
    Some(Still::pixels(header.size, format, out))
}

/// Undoes each row's filter: its first byte says which.
fn unfilter(plain: &mut [u8], row: usize, wide: usize) -> Option<()> {
    let first = vec![0; row + 1];
    let mut above: &[u8] = &first;
    for line in plain.chunks_exact_mut(row + 1) {
        let kind = line[0];
        for i in 1..=row {
            let left = if i > wide { line[i - wide] } else { 0 };
            let up = above[i];
            let corner = if i > wide { above[i - wide] } else { 0 };
            let guess = match kind {
                0 => break,
                1 => left,
                2 => up,
                3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
                4 => paeth(left, up, corner),
                _ => return None,
            };
            line[i] = line[i].wrapping_add(guess);
        }
        above = line;
    }
    Some(())
}

fn paeth(left: u8, up: u8, corner: u8) -> u8 {
    let [a, b, c] = [left, up, corner].map(i16::from);
    let (pa, pb, pc) = ((b - c).abs(), (a - c).abs(), (a + b - 2 * c).abs());
    if pa <= pb && pa <= pc {
        left
    } else if pb <= pc {
        up
    } else {
        corner
    }
}

/// One row's pixels, as red, green, blue, alpha.
fn pixels(header: &Header, row: &[u8], palette: &[[u8; 3]], clear: &[u8], out: &mut Vec<u8>) {
    // the one colour that is clear, where a picture without alpha has one
    let key = |i: usize| clear.get(i * 2..i * 2 + 2).map(|k| u16::from_be_bytes([k[0], k[1]]));
    match (header.kind, header.depth) {
        (0 | 3, depth @ ..=8) => {
            let depth = usize::from(depth);
            let most = (1u16 << depth) - 1;
            for x in 0..header.size.w as usize {
                let bit = x * depth;
                let value = u16::from(row[bit / 8]) >> (8 - depth - bit % 8) & most;
                if header.kind == 3 {
                    let [r, g, b] = palette.get(usize::from(value)).copied().unwrap_or_default();
                    let alpha = clear.get(usize::from(value)).copied().unwrap_or(255);
                    out.extend_from_slice(&[r, g, b, alpha]);
                } else {
                    let grey = (value * (255 / most)) as u8;
                    let alpha = if key(0) == Some(value) { 0 } else { 255 };
                    out.extend_from_slice(&[grey, grey, grey, alpha]);
                }
            }
        }
        (_, depth) => {
            let samples = header.samples();
            let step = usize::from(depth / 8);
            for pixel in row.chunks_exact(samples * step) {
                let sample = |i: usize| pixel[i * step]; // of two bytes the higher
                let whole = |i: usize| match step {
                    1 => u16::from(pixel[i]),
                    _ => u16::from_be_bytes([pixel[i * 2], pixel[i * 2 + 1]]),
                };
                let (rgb, alpha) = match samples {
                    1 | 2 => ([sample(0); 3], (samples == 2).then(|| sample(1))),
                    _ => ([sample(0), sample(1), sample(2)], (samples == 4).then(|| sample(3))),
                };
                let alpha = alpha.unwrap_or_else(|| {
                    if (0..samples).all(|i| key(i) == Some(whole(i))) { 0 } else { 255 }
                });
                out.extend_from_slice(&[rgb[0], rgb[1], rgb[2], alpha]);
            }
        }
    }
}

struct Bits<'a> {
    from: std::slice::Iter<'a, u8>,
    held: u64,
    count: u32,
    /// Bits read past the end, as zeros.
    missing: u32,
}

impl Bits<'_> {
    fn look(&mut self, n: u32) -> u32 {
        while self.count < n {
            let byte = self.from.next();
            self.missing += if byte.is_none() { 8 } else { 0 };
            self.held |= u64::from(*byte.unwrap_or(&0)) << self.count;
            self.count += 8;
        }
        (self.held & ((1 << n) - 1)) as u32
    }

    fn skip(&mut self, n: u32) {
        self.held >>= n;
        self.count -= n;
    }

    fn take(&mut self, n: u32) -> u32 {
        let value = self.look(n);
        self.skip(n);
        value
    }

    /// Whether more was read than there is.
    fn over(&self) -> bool {
        self.missing > self.count
    }
}

const LONGEST_CODE: usize = 15;
/// Codes up to this long are found by one look into a table.
const QUICK: u32 = 10;

struct Codes {
    /// By the next bits: a symbol, and its code's length below it; 0: a longer code.
    quick: Vec<u16>,
    counts: [u16; LONGEST_CODE + 1],
    symbols: Vec<u16>,
}

impl Codes {
    /// From each symbol's code length.
    fn new(lengths: &[u8]) -> Option<Self> {
        let mut counts = [0u16; LONGEST_CODE + 1];
        for &l in lengths {
            counts[l as usize] += 1;
        }
        counts[0] = 0;
        let mut starts = [(0u32, 0usize); LONGEST_CODE + 2]; // first code and its place
        for l in 1..=LONGEST_CODE {
            let (code, place) = starts[l];
            let n = counts[l];
            if code + u32::from(n) > 1 << l {
                return None;
            }
            starts[l + 1] = ((code + u32::from(n)) << 1, place + usize::from(n));
        }
        let mut symbols = vec![0; lengths.len()];
        let mut quick = vec![0; 1 << QUICK];
        for (symbol, &l) in lengths.iter().enumerate().filter(|&(_, &l)| l > 0) {
            let (code, place) = &mut starts[l as usize];
            symbols[*place] = symbol as u16;
            if u32::from(l) <= QUICK {
                let first = code.reverse_bits() >> (32 - u32::from(l));
                for slot in quick[first as usize..].iter_mut().step_by(1 << l) {
                    *slot = (symbol as u16) << 4 | u16::from(l);
                }
            }
            *code += 1;
            *place += 1;
        }
        Some(Self { quick, counts, symbols })
    }

    fn read(&self, bits: &mut Bits<'_>) -> Option<u16> {
        let ahead = bits.look(LONGEST_CODE as u32);
        let quick = self.quick[ahead as usize & ((1 << QUICK) - 1)];
        if quick != 0 {
            bits.skip(u32::from(quick & 15));
            return Some(quick >> 4);
        }
        let (mut code, mut first, mut place) = (0, 0, 0);
        for l in 1..=LONGEST_CODE {
            code |= ahead >> (l - 1) & 1;
            let n = u32::from(self.counts[l]);
            if code < first + n {
                bits.skip(l as u32);
                return self.symbols.get((place + code - first) as usize).copied();
            }
            place += n;
            first = (first + n) << 1;
            code <<= 1;
        }
        None
    }
}

/// Unpacks deflated bytes into exactly `len`.
pub fn unpack(from: &[u8], len: usize) -> Option<Vec<u8>> {
    let mut bits = Bits { from: from.iter(), held: 0, count: 0, missing: 0 };
    let mut out = Vec::with_capacity(len);
    loop {
        let last = bits.take(1) == 1;
        match bits.take(2) {
            0 => {
                bits.skip(bits.count % 8);
                let n = bits.take(16);
                if bits.take(16) != n ^ 0xFFFF {
                    return None;
                }
                for _ in 0..n {
                    out.push(bits.take(8) as u8);
                    if bits.over() || out.len() > len {
                        return None;
                    }
                }
            }
            1 => {
                let mut lengths = [8; 288];
                lengths[144..256].fill(9);
                lengths[256..280].fill(7);
                block(&mut bits, &Codes::new(&lengths)?, &Codes::new(&[5; 30])?, len, &mut out)?;
            }
            2 => {
                let (literals, distances) = tables(&mut bits)?;
                block(&mut bits, &literals, &distances, len, &mut out)?;
            }
            _ => return None,
        }
        if last {
            return (out.len() == len).then_some(out);
        }
    }
}

/// Reads the two code tables a block brings.
fn tables(bits: &mut Bits<'_>) -> Option<(Codes, Codes)> {
    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    let literals = bits.take(5) as usize + 257;
    let distances = bits.take(5) as usize + 1;
    let mut short = [0; 19];
    for &at in &ORDER[..bits.take(4) as usize + 4] {
        short[at] = bits.take(3) as u8;
    }
    let short = Codes::new(&short)?;
    let mut lengths = Vec::with_capacity(literals + distances);
    while lengths.len() < literals + distances {
        let (value, times) = match short.read(bits)? {
            16 => (*lengths.last()?, 3 + bits.take(2)),
            17 => (0, 3 + bits.take(3)),
            18 => (0, 11 + bits.take(7)),
            l => (l as u8, 1),
        };
        lengths.resize(lengths.len() + times as usize, value);
    }
    if lengths.len() > literals + distances || bits.over() {
        return None;
    }
    Some((Codes::new(&lengths[..literals])?, Codes::new(&lengths[literals..])?))
}

fn block(
    bits: &mut Bits<'_>,
    literals: &Codes,
    distances: &Codes,
    len: usize,
    out: &mut Vec<u8>,
) -> Option<()> {
    use super::deflate::{DISTANCES, LENGTHS};
    loop {
        let symbol = literals.read(bits)?;
        if bits.over() {
            return None;
        }
        match symbol {
            0..256 => out.push(symbol as u8),
            256 => return Some(()),
            _ => {
                let &(first, more) = LENGTHS.get(usize::from(symbol) - 257)?;
                let length = usize::from(first) + bits.take(more.into()) as usize;
                let &(first, more) = DISTANCES.get(usize::from(distances.read(bits)?))?;
                let distance = usize::from(first) + bits.take(more.into()) as usize;
                let from = out.len().checked_sub(distance)?;
                if out.len() + length > len {
                    return None;
                }
                if distance >= length {
                    out.extend_from_within(from..from + length);
                } else {
                    for at in from..from + length {
                        out.push(out[at]);
                    }
                }
            }
        }
        if out.len() > len {
            return None;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
