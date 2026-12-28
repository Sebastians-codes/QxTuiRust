//! The text stream: questions, and the cells a picture stands in.

use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::termios::{OptionalActions, Termios, tcgetattr, tcsetattr};

/// The protocol's name, as it is asked for.
const NAME: &str = "7a656d6573";

/// The marks for rows and columns 0 to 39 of a placeholder cell, from kitty's list.
const MARKS: [u16; 40] = [
    0x305, 0x30D, 0x30E, 0x310, 0x312, 0x33D, 0x33E, 0x33F, 0x346, 0x34A, 0x34B, 0x34C, 0x350,
    0x351, 0x352, 0x357, 0x35B, 0x363, 0x364, 0x365, 0x366, 0x367, 0x368, 0x369, 0x36A, 0x36B,
    0x36C, 0x36D, 0x36E, 0x36F, 0x483, 0x484, 0x485, 0x486, 0x487, 0x592, 0x593, 0x594, 0x595,
    0x597,
];

/// Where a screen's pictures go: what the terminal answers to the question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    pub token: [u8; 32],
    pub path: PathBuf,
}

/// The terminal this program runs in, on its other screen until this is dropped.
pub struct Tty {
    file: File,
    before: Termios,
}

impl Tty {
    pub fn open() -> io::Result<Self> {
        // not the standard streams: the report goes there, and may go to a file
        let mut file = OpenOptions::new().read(true).write(true).open("/dev/tty")?;
        let before = tcgetattr(&file)?;
        let mut raw = before.clone();
        raw.make_raw();
        tcsetattr(&file, OptionalActions::Flush, &raw)?;
        file.write_all(b"\x1b[?1049h\x1b[?25l\x1b[0m\x1b[2J")?;
        Ok(Self { file, before })
    }

    pub fn write(&mut self, text: &str) {
        // a terminal that is gone is noticed where something is read
        let _ = self.file.write_all(text.as_bytes());
    }

    /// Reads what was typed or answered, waiting as long as `limit` for it. `None` once the
    /// terminal is gone.
    pub fn read(&mut self, limit: Duration) -> Option<Vec<u8>> {
        let limit = Timespec {
            tv_sec: limit.as_secs().try_into().unwrap_or(i64::MAX),
            tv_nsec: limit.subsec_nanos().into(),
        };
        let mut waiting = [PollFd::new(&self.file, PollFlags::IN)];
        if poll(&mut waiting, Some(&limit)) == Ok(0) {
            return Some(Vec::new());
        }
        let mut bytes = vec![0; 4096];
        let len = self.file.read(&mut bytes).ok().filter(|len| *len > 0)?;
        bytes.truncate(len);
        Some(bytes)
    }

    /// Asks `question` and, behind it, what every terminal answers. Gives what came up to that
    /// answer, and how long it took.
    pub fn ask(&mut self, question: &str) -> Result<(Vec<u8>, Duration), String> {
        let start = Instant::now();
        self.write(&format!("{question}\x1b[c"));
        let mut all = Vec::new();
        while start.elapsed() < Duration::from_secs(5) {
            all.extend(self.read(Duration::from_millis(100)).ok_or("the terminal is gone")?);
            if let Some(end) = attributes(&all) {
                all.truncate(end);
                return Ok((all, start.elapsed()));
            }
        }
        Err("the terminal doesn't answer ESC [ c within five seconds".into())
    }

    /// How long the terminal takes to answer something it reads in the text stream.
    pub fn round_trip(&mut self) -> Result<Duration, String> {
        Ok(self.ask("")?.1)
    }

    /// Where to connect to, or `None` where the terminal doesn't speak the protocol.
    pub fn address(&mut self) -> Result<Option<Address>, String> {
        let (answer, _) = self.ask(&format!("\x1bP+q{NAME}\x1b\\"))?;
        address(&answer)
    }

    /// Width and height of a cell in pixels, if the terminal says it.
    pub fn cell(&mut self) -> Option<(u32, u32)> {
        let (answer, _) = self.ask("\x1b[16t").ok()?;
        let text = String::from_utf8_lossy(&answer).into_owned();
        let (h, w) = text.split_once("\x1b[6;")?.1.split_once('t')?.0.split_once(';')?;
        Some((w.parse().ok()?, h.parse().ok()?))
    }

    /// Says how many cells picture `id` covers and writes them, from column `x` and row `y`.
    pub fn place(&mut self, id: u32, x: u32, y: u32, cols: u32, rows: u32) {
        self.write(&(placement(id, cols, rows) + &cells(id, x, y, cols, rows)));
    }

    pub fn clear(&mut self) {
        self.write("\x1b[0m\x1b[2J");
    }

    /// A line of text at the top.
    pub fn title(&mut self, text: &str) {
        self.write(&format!("\x1b[0m\x1b[1;1H\x1b[K{text}"));
    }
}

impl Drop for Tty {
    fn drop(&mut self) {
        self.write("\x1b[0m\x1b[?25h\x1b[?1049l");
        let _ = tcsetattr(&self.file, OptionalActions::Flush, &self.before);
    }
}

pub fn placement(id: u32, cols: u32, rows: u32) -> String {
    format!("\x1b_Ga=p,U=1,i={id},c={cols},r={rows},q=2\x1b\\")
}

pub fn cells(id: u32, x: u32, y: u32, cols: u32, rows: u32) -> String {
    let mark = |n: u32| char::from_u32(MARKS[n as usize].into()).expect("a mark");
    let mut out = format!("\x1b[38;2;{};{};{}m", id >> 16 & 255, id >> 8 & 255, id & 255);
    for row in 0..rows {
        let _ = write!(out, "\x1b[{};{}H", y + row + 1, x + 1);
        for col in 0..cols {
            out.extend(['\u{10EEEE}', mark(row), mark(col)]);
        }
    }
    out + "\x1b[0m"
}

/// Where the answer to `ESC [ c` begins.
fn attributes(bytes: &[u8]) -> Option<usize> {
    (0..bytes.len()).find(|&at| {
        bytes[at..].strip_prefix(b"\x1b[?").is_some_and(|rest| {
            let numbers = rest.iter().take_while(|b| b.is_ascii_digit() || **b == b';').count();
            rest.get(numbers) == Some(&b'c')
        })
    })
}

fn address(answer: &[u8]) -> Result<Option<Address>, String> {
    let text = String::from_utf8_lossy(answer).into_owned();
    let Some((_, behind)) = text.split_once("\x1bP1+r") else { return Ok(None) };
    let (body, _) = behind.split_once("\x1b\\").ok_or("the answer has no end")?;
    let (name, value) = body.split_once('=').ok_or("the answer has no value")?;
    if !name.eq_ignore_ascii_case(NAME) {
        return Err(format!("the answer is about {name}"));
    }
    let digits: Vec<u32> = value.chars().map_while(|c| c.to_digit(16)).collect();
    if digits.len() != value.len() || !digits.len().is_multiple_of(2) {
        return Err("the answer's value isn't in hex".into());
    }
    let value: Vec<u8> = digits.chunks(2).map(|two| (two[0] << 4 | two[1]) as u8).collect();
    let value = String::from_utf8(value).map_err(|_| "the answer isn't UTF-8")?;
    let mut parts = value.splitn(3, ';');
    let (version, token, place) = (parts.next(), parts.next(), parts.next());
    let (Some(version), Some(token), Some(place)) = (version, token, place) else {
        return Err(format!("the answer has not three parts: {value}"));
    };
    if version.parse::<u32>().is_err() {
        return Err(format!("the version is {version}"));
    }
    let hex = token.bytes().all(|b| b.is_ascii_hexdigit());
    let token = token.as_bytes().try_into().ok().filter(|_| hex);
    let token = token.ok_or("the token isn't 32 hex digits")?;
    let path = place.strip_prefix("unix:").ok_or(format!("the scheme of {place}"))?;
    Ok(Some(Address { token, path: path.into() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_read() {
        let value = "1;00112233445566778899aabbccddeeff;unix:/run/x;y";
        let hex: String = value.bytes().map(|b| format!("{b:02X}")).collect();
        let answer = format!("abc\x1bP1+r{NAME}={hex}\x1b\\\x1b[?62;22c");
        let end = attributes(answer.as_bytes()).unwrap();
        assert_eq!(&answer[end..], "\x1b[?62;22c");
        let got = address(&answer.as_bytes()[..end]).unwrap().unwrap();
        assert_eq!(&got.token, b"00112233445566778899aabbccddeeff");
        assert_eq!(got.path, PathBuf::from("/run/x;y"));

        assert_eq!(address(b"\x1bP0+r7a656d6573\x1b\\"), Ok(None));
        assert_eq!(address(b""), Ok(None));
        for wrong in ["1;00;unix:/x", "1;zz112233445566778899aabbccddeeff;unix:/x", "1", ""] {
            let hex: String = wrong.bytes().map(|b| format!("{b:02x}")).collect();
            assert!(address(format!("\x1bP1+r{NAME}={hex}\x1b\\").as_bytes()).is_err());
        }
    }
}
