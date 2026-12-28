use super::*;
use crate::terminal::pictures::deflate;

/// Files made by Python's zlib, each beside what PIL reads in it as RGBA.
const PICTURES: &[u8] = include_bytes!("pictures.bin");

pub fn all() -> Vec<(String, Vec<u8>, Vec<u8>)> {
    let mut rest = PICTURES;
    let mut take = |n: usize| {
        let (now, later) = rest.split_at_checked(n)?;
        rest = later;
        Some(now.to_vec())
    };
    let mut found = Vec::new();
    while let Some(n) = take(1) {
        let name = String::from_utf8(take(n[0].into()).unwrap()).unwrap();
        let len = u32::from_le_bytes(take(4).unwrap().try_into().unwrap());
        found.push((name, take(len as usize).unwrap(), take(11 * 7 * 4).unwrap()));
    }
    found
}

#[test]
fn every_kind_of_file_is_read() {
    let files = all();
    assert_eq!(files.len(), 15);
    for (name, file, want) in files {
        let Some(Still::Pixels { size, format, bytes }) = decode(&file) else { panic!("{name}") };
        assert_eq!(size, Size::new(11, 7), "{name}");
        assert_eq!(&bytes[..], want, "{name}");
        let clear = want.chunks(4).any(|p| p[3] != 255);
        assert!(format == Format::Rgba || !clear, "{name}");
    }
}

#[test]
fn damaged_files_give_nothing_or_something_but_no_panic() {
    for (_, file, _) in all() {
        for cut in 0..file.len() - 12 {
            assert!(decode(&file[..cut]).is_none());
        }
        for at in 0..file.len() {
            for flip in [1, 0x80, 0xFF] {
                let mut bad = file.clone();
                bad[at] ^= flip;
                let _ = decode(&bad);
            }
        }
    }
}

#[test]
fn what_is_packed_here_unpacks_to_the_same() {
    let mut noise = 7u32;
    let mut next = || {
        noise = noise.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (noise >> 16) as u8
    };
    let mut texts: Vec<Vec<u8>> = vec![vec![], vec![0], vec![9; 3], vec![7; 100_000]];
    texts.push((0..70_000).map(|_| next()).collect());
    // rows that repeat with small changes, as pictures have them
    let mut row: Vec<u8> = (0..3000).map(|_| next() & 3).collect();
    let mut rows = Vec::new();
    for i in 0..50 {
        row[i * 7] = next();
        rows.extend_from_slice(&row);
    }
    texts.push(rows);
    for text in texts {
        let packed = deflate::zlib(&text);
        assert_eq!(unpack(&packed[2..], text.len()).as_deref(), Some(&text[..]));
        assert_eq!(unpack(&packed[2..], text.len() + 1), None);
        let sum = u32::from_be_bytes(*packed.last_chunk::<4>().unwrap());
        assert_eq!(sum, adler(&text));
    }
}

/// By its definition, without the shortcuts.
fn adler(text: &[u8]) -> u32 {
    let (mut a, mut b) = (1u64, 0u64);
    for &byte in text {
        a = (a + u64::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b as u32) << 16 | a as u32
}

#[test]
fn what_zlib_packs_is_unpacked() {
    let words = include_bytes!("words.bin");
    let len = u32::from_le_bytes(words[..4].try_into().unwrap()) as usize;
    let text = unpack(&words[10..], len).unwrap();
    assert!(text.starts_with(b"alpha") || text.is_ascii());
    // its checksum is the last thing in the stream
    let sum = u32::from_be_bytes(*words.last_chunk::<4>().unwrap());
    assert_eq!(adler(&text), sum);
}
