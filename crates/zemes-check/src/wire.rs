//! The messages of docs/PICTURE-PROTOCOL.md §4, written from its tables and from nothing else:
//! a mistake in a library's own code must not hide behind the same mistake here.

use std::os::fd::OwnedFd;

pub const CARD: u32 = 1;
pub const FENCE: u32 = 1 << 1;
pub const PACE: u32 = 1 << 2;
pub const ENCODED: u32 = 1 << 3;
pub const ELSEWHERE: u32 = 1 << 5;
pub const CELL: u32 = 1 << 10;

pub const XR24: u32 = 0x3432_5258;
pub const AR24: u32 = 0x3432_5241;

/// The modifier of plain rows.
pub const LINEAR: u64 = 0;

/// A card, by what kind of number and the number. Kind 0 is a card nobody named.
pub type Card = (u32, u64);

pub const HELLO: u16 = 1;
pub const PICTURE: u16 = 2;
pub const READY: u16 = 3;
pub const DROP: u16 = 4;

/// A message with this body, its length filled in. `body` is a multiple of 8 bytes long.
pub fn message(kind: u16, attached: u16, body: &[u32]) -> Vec<u8> {
    let mut m = (8 + 4 * body.len() as u32).to_le_bytes().to_vec();
    m.extend(kind.to_le_bytes());
    m.extend(attached.to_le_bytes());
    m.extend(body.iter().flat_map(|n| n.to_le_bytes()));
    m
}

pub fn hello(version: u16, features: u32, token: &[u8; 32]) -> Vec<u8> {
    let mut m = message(HELLO, 0, &[version.into(), features]);
    m.extend(token);
    m[0] = 48;
    m
}

/// What `Picture` asks for.
#[derive(Clone, Copy, Debug)]
pub struct Picture {
    pub id: u32,
    pub generation: u32,
    pub kind: u32,
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub color: u32,
    pub alpha: u32,
    pub buffers: u32,
    /// For kind 2: the card that will draw, and what it can draw into.
    pub card: Card,
    pub modifiers: &'static [u64],
}

impl Picture {
    pub fn new(id: u32, generation: u32, width: u32, height: u32) -> Self {
        let (kind, format, card) = (1, XR24, (0, 0));
        let (color, alpha, buffers, modifiers) = (0, 0, 3, &[]);
        Self { id, generation, kind, width, height, format, color, alpha, buffers, card, modifiers }
    }

    pub fn message(&self) -> Vec<u8> {
        let mut body = vec![0; 16];
        body[..4].copy_from_slice(&[self.id, self.generation, self.kind, self.width]);
        body[4..8].copy_from_slice(&[self.height, self.format, self.color, self.alpha]);
        let halves = |n: u64| [n as u32, (n >> 32) as u32];
        body[10..12].copy_from_slice(&halves(self.card.1));
        body[12..15].copy_from_slice(&[self.card.0, self.buffers, self.modifiers.len() as u32]);
        body.extend(self.modifiers.iter().flat_map(|modifier| halves(*modifier)));
        message(PICTURE, 0, &body)
    }
}

pub fn ready(id: u32, generation: u32, buffer: u32, frame: u64, parts: &[[u32; 4]]) -> Vec<u8> {
    let n = parts.len() as u32;
    let (low, high) = (frame as u32, (frame >> 32) as u32);
    let mut body = vec![id, generation, buffer, 0, low, high, 0, 0, n, 0];
    body.extend(parts.iter().flatten());
    message(READY, 0, &body)
}

/// The same `Ready` with a descriptor attached that says when the frame is done.
pub fn fenced(mut ready: Vec<u8>) -> Vec<u8> {
    (ready[6], ready[20]) = (1, 1);
    ready
}

pub fn drop(id: u32) -> Vec<u8> {
    message(DROP, 0, &[id, 0])
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Hello {
    pub version: u16,
    pub features: u32,
    /// The bytes all buffers may take together.
    pub room: u64,
    pub width: u32,
    pub height: u32,
    pub pictures: u32,
    /// The one that shows the pictures.
    pub card: Card,
}

#[derive(Debug)]
pub struct Buffers {
    pub id: u32,
    pub generation: u32,
    pub flags: u16,
    pub kind: u32,
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub stride: u32,
    pub offset: u64,
    pub modifier: u64,
    pub size: u64,
    pub memory: Vec<OwnedFd>,
}

/// What the terminal said.
#[derive(Debug)]
pub enum Said {
    Hello(Hello),
    Buffers(Buffers),
    Refused { id: u32, generation: u32, why: u32 },
    Gone { id: u32, generation: u32, why: u32 },
    Free { id: u32, generation: u32, buffer: u32, passed_over: bool, frame: u64 },
    Next { id: u32, frame: u64, at: u64, refresh: u32 },
    Hidden(u32),
    Move(OwnedFd),
    Cell { width: u32, height: u32 },
    End { why: u32, about: u32 },
    Unknown(u16),
}

/// Reads one packet, and says what is wrong with one that breaks §4.
pub fn read(m: &[u8], mut attached: Vec<OwnedFd>) -> Result<Said, String> {
    let u16_at = |at: usize| u16::from_le_bytes([m[at], m[at + 1]]);
    let u32_at = |at: usize| u32::from(u16_at(at)) | u32::from(u16_at(at + 2)) << 16;
    let u64_at = |at: usize| u64::from(u32_at(at)) | u64::from(u32_at(at + 4)) << 32;
    if m.len() < 8 {
        return Err(format!("a message of {} bytes", m.len()));
    }
    let (len, kind, count) = (u32_at(0) as usize, u16_at(4), u16_at(6) as usize);
    if len != m.len() || len % 8 != 0 || len > 4096 {
        return Err(format!("message {kind:#06x} says {len} bytes and has {}", m.len()));
    }
    if count != attached.len() {
        let got = attached.len();
        return Err(format!("message {kind:#06x} says {count} descriptors and has {got}"));
    }
    let (least, most_attached) = match kind {
        0x8001 => (56, 0),
        0x8002 => (64, 8),
        0x8003 | 0x8004 => (24, 0),
        0x8005 => (32, 0),
        0x8006 => (40, 0),
        0x8007 | 0x8009 | 0x800A => (16, 0),
        0x8008 => (16, 1),
        _ => return Ok(Said::Unknown(kind)),
    };
    if len < least || count > most_attached {
        return Err(format!("message {kind:#06x} of {len} bytes with {count} descriptors"));
    }
    let (id, generation) = (u32_at(8), u32_at(12));
    Ok(match kind {
        0x8001 => {
            if len < 56 + 4 * u32_at(52) as usize {
                return Err("Hello lists more formats than it holds".into());
            }
            Said::Hello(Hello {
                version: u16_at(8),
                features: u32_at(12),
                room: u64_at(16),
                width: u32_at(24),
                height: u32_at(28),
                pictures: u32_at(32),
                card: (u32_at(36), u64_at(40)),
            })
        }
        0x8002 => {
            if usize::from(u16_at(16)) != count || count == 0 {
                return Err(format!("Buffers says {} and brings {count}", u16_at(16)));
            }
            Said::Buffers(Buffers {
                id,
                generation,
                flags: u16_at(18),
                kind: u32_at(20),
                width: u32_at(24),
                height: u32_at(28),
                format: u32_at(32),
                stride: u32_at(36),
                offset: u64_at(40),
                modifier: u64_at(48),
                size: u64_at(56),
                memory: attached,
            })
        }
        0x8003 => Said::Refused { id, generation, why: u32_at(16) },
        0x8004 => Said::Gone { id, generation, why: u32_at(16) },
        0x8005 => Said::Free {
            id,
            generation,
            buffer: u32_at(16),
            passed_over: u32_at(20) & 1 != 0,
            frame: u64_at(24),
        },
        0x8006 => Said::Next { id, frame: u64_at(16), at: u64_at(24), refresh: u32_at(32) },
        0x8007 => Said::Hidden(id),
        0x8008 => Said::Move(attached.pop().ok_or("Move without a connection")?),
        0x800A => Said::Cell { width: id, height: generation },
        _ => Said::End { why: id, about: generation },
    })
}
