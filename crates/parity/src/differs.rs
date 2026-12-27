//! Which input the port reads differently from the C# on purpose (parity/DIVERGENCES.md).
//! As narrow as the differences themselves, so everything else stays compared.

/// The C# parser's parameter buffer: what comes past it is dropped.
const PARAMS: usize = 48;

/// Whether `bytes` hold a CSI sequence the port answers differently: a number pad key of the
/// kitty protocol, or a number past `i32::MAX` where the C# adds digits up and wraps round.
pub fn keys_differ_from_csharp(bytes: &[u8]) -> bool {
    bytes.windows(2).enumerate().any(|(at, w)| w == b"\x1b[" && sequence_differs(&bytes[at + 2..]))
}

fn sequence_differs(rest: &[u8]) -> bool {
    let len = rest.iter().take_while(|&&b| (0x20..=0x3f).contains(&b)).count();
    let Some(&last @ 0x40..=0x7e) = rest.get(len) else { return false };
    let (mut params, mut intermediate, mut mouse) = (Vec::new(), None, false);
    for &b in &rest[..len] {
        match b {
            b'<' if params.is_empty() => mouse = true,
            0x30..=0x3f => params.push(b),
            _ => intermediate = Some(b),
        }
    }
    // the first parameter runs to the first ';', over anything else in between
    let first = params.split(|&b| b == b';').next().unwrap_or_default();
    let first: Vec<u8> = first.iter().copied().filter(u8::is_ascii_digit).collect();
    let param0 =
        first.iter().fold(0i32, |n, &d| n.wrapping_mul(10).wrapping_add(i32::from(d - b'0')));
    let param0_wraps = too_long(&first);
    let params = &params[..params.len().min(PARAMS)];
    // the digit runs as the C# fields are counted: split at anything else
    let wraps = |params: &[u8], used: std::ops::Range<usize>| {
        params
            .split(|b| !b.is_ascii_digit())
            .enumerate()
            .any(|(i, f)| used.contains(&i) && too_long(f))
    };
    if mouse {
        return wraps(params, 0..3);
    }
    match (intermediate, last) {
        (Some(b'$'), b'y') => params.first() == Some(&b'?') && wraps(&params[1..], 0..2),
        (Some(_), _) => false,
        (None, b'u') => params.first().is_some_and(u8::is_ascii_digit) && number_pad(params, 0),
        (None, b'~') => {
            param0_wraps
                || (param0 == 27
                    && params.split(|&b| b == b';').count() == 3
                    && number_pad(params, 2))
        }
        (None, b't') => param0_wraps || (matches!(param0, 4 | 6 | 16) && wraps(params, 1..3)),
        _ => false,
    }
}

/// Whether field `at` of a key report is a code of the number pad.
fn number_pad(params: &[u8], at: usize) -> bool {
    params
        .split(|&b| b == b';')
        .nth(at)
        .and_then(|f| f.split(|&b| b == b':').next())
        .and_then(|f| std::str::from_utf8(f).ok()?.parse().ok())
        .is_some_and(|code: i32| (57399..=57426).contains(&code))
}

/// The same for the cursor report's watcher, which only ever answers with a plain
/// "row;col R": whether such a report holds a number past `i32::MAX`.
pub fn cursor_report_wraps_in_csharp(bytes: &[u8]) -> bool {
    bytes.windows(2).enumerate().filter(|(_, w)| *w == b"\x1b[").any(|(at, _)| {
        let rest = &bytes[at + 2..];
        let len = rest.iter().take_while(|&&b| b.is_ascii_digit() || b == b';').count();
        let params = &rest[..len];
        rest.get(len) == Some(&b'R')
            && params.iter().filter(|&&b| b == b';').count() == 1
            && params.split(|&b| b == b';').any(too_long)
    })
}

fn too_long(digits: &[u8]) -> bool {
    digits
        .iter()
        .try_fold(0i32, |n, &d| n.checked_mul(10)?.checked_add(i32::from(d - b'0')))
        .is_none()
}
