/// Whether `bytes` hold a CSI sequence with a number past `i32::MAX` in a place where the C#
/// adds it up digit by digit and wraps round, which the port does not copy (see
/// parity/DIVERGENCES.md). The kitty protocol's numbers (final 'u') are parsed with a check on
/// both sides and don't count.
pub fn wraps_in_csharp(bytes: &[u8]) -> bool {
    bytes.windows(2).enumerate().filter(|(_, w)| *w == b"\x1b[").any(|(at, _)| {
        let rest = &bytes[at + 2..];
        let len = rest.iter().take_while(|&&b| (0x20..=0x3f).contains(&b)).count();
        let (params, last) = (&rest[..len], rest.get(len));
        // the first parameter runs to the first ';', over anything else in between
        let first = params.split(|&b| b == b';').next().unwrap_or_default();
        last != Some(&b'u')
            && (too_long(first.iter().filter(|b| b.is_ascii_digit()))
                || params.split(|b| !b.is_ascii_digit()).any(|f| too_long(f.iter())))
    })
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
            && params.split(|&b| b == b';').any(|f| too_long(f.iter()))
    })
}

fn too_long<'a>(mut digits: impl Iterator<Item = &'a u8>) -> bool {
    digits.try_fold(0i32, |n, &d| n.checked_mul(10)?.checked_add(i32::from(d - b'0'))).is_none()
}
