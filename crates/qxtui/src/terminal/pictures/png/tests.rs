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

/// `file` with another header; its checksum isn't looked at.
fn with_header(file: &[u8], change: impl FnOnce(&mut [u8])) -> Vec<u8> {
    let mut file = file.to_vec();
    change(&mut file[16..29]);
    file
}

#[test]
fn a_still_is_had_as_pixels() {
    for (name, file, want) in all() {
        let Some(Still::Pixels { size, bytes, .. }) = Still::png(file).decoded() else {
            panic!("{name}")
        };
        assert_eq!((size, &bytes[..]), (Size::new(11, 7), &want[..]), "{name}");
        let pixels = Still::pixels(size, Format::Bgrx, bytes.clone());
        let Some(Still::Pixels { size: same, format, bytes: shared }) = pixels.decoded() else {
            panic!("{name}")
        };
        assert_eq!((same, format), (size, Format::Bgrx));
        assert!(std::sync::Arc::ptr_eq(&shared, &bytes), "pixels are not copied");
    }
}

#[test]
fn a_still_that_cant_be_read_is_nothing() {
    let read = |file: Vec<u8>| Still::png(file).decoded().is_some();
    let (_, file, _) = all().swap_remove(0);
    assert!(read(with_header(&file, |_| {})));
    assert!(!read(with_header(&file, |header| header[12] = 1)), "interlaced");
    assert!(!read(file[..file.len() / 2].to_vec()), "cut short");
    assert!(!read(Vec::new()));
    let sized = |w: u32, h: u32| {
        with_header(&file, |header| {
            header[..4].copy_from_slice(&w.to_be_bytes());
            header[4..8].copy_from_slice(&h.to_be_bytes());
        })
    };
    // too few pixels for so large a picture, and the header alone is enough to say no
    assert!(size(&sized(8192, 8192)).is_some());
    assert!(!read(sized(8192, 8192)));
    for (w, h) in [(8193, 8192), (1 << 26, 2), (1 << 31, 1), (u32::MAX, u32::MAX), (0, 9)] {
        assert_eq!(size(&sized(w, h)), None, "{w} x {h}");
        assert!(!read(sized(w, h)), "{w} x {h}");
    }
}

#[test]
fn no_bytes_make_it_panic() {
    let mut noise = 11u32;
    let mut next = |below: usize| {
        noise = noise.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (noise >> 16) as usize % below
    };
    let files = all();
    for round in 0..20_000 {
        let mut file = files[next(files.len())].1.clone();
        // a few bytes changed, a piece moved, or nothing but noise after the start
        match round % 3 {
            0 => (0..1 + next(6)).for_each(|_| {
                let at = next(file.len());
                file[at] = next(256) as u8;
            }),
            1 => {
                let (from, to) = (next(file.len()), next(file.len()));
                let piece = file[from.min(to)..from.max(to)].to_vec();
                file.splice(next(file.len()).., piece);
            }
            _ => file[8 + next(40)..].fill_with(|| next(256) as u8),
        }
        _ = Still::png(file).decoded();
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
