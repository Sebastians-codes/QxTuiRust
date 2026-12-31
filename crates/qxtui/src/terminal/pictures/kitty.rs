//! Pictures as kitty's graphics protocol has them: commands in the terminal's text stream. The
//! pixels come behind the command as text or lie in a file it names.

use std::io::Write;
use std::path::Path;

use super::pixels::{Held, halve};
use super::{Format, NAME, deflate};
use crate::Size;
use crate::terminal::keys::{KITTY_FILE_QUERY_ID, KITTY_QUERY_ID};

/// The most text one command may carry.
const CHUNK: usize = 4096;

/// What the pixels are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pixels {
    /// Red, green, blue, alpha.
    Rgba,
    /// The same, packed by zlib.
    PackedRgba,
    /// Red, green, blue, packed by zlib.
    PackedRgb,
    /// A PNG file.
    Png,
}

/// An image's pixels as commands carry them, all but the first one's head: that depends on what
/// the terminal has when they are sent.
#[derive(Clone, Debug)]
pub struct Body {
    pixels: Pixels,
    file: bool,
    rest: Vec<u8>,
}

impl Body {
    /// The pixels lie in the file at `path`.
    pub fn file(path: &Path, pixels: Pixels) -> Self {
        let mut rest = Vec::new();
        pieces(path.as_os_str().as_encoded_bytes(), &mut rest);
        Self { pixels, file: true, rest }
    }

    pub fn here(bytes: &[u8], pixels: Pixels) -> Self {
        let mut rest = Vec::with_capacity(bytes.len() / 3 * 4 + bytes.len() / 256 + 32);
        pieces(bytes, &mut rest);
        Self { pixels, file: false, rest }
    }

    pub fn pixels(&self) -> Pixels {
        self.pixels
    }

    /// Whether they can take the place of an image's pixels.
    pub fn replaces(&self) -> bool {
        self.pixels != Pixels::Png
    }
}

/// One picture sent.
#[derive(Clone, Copy, Debug)]
pub struct Image {
    pub id: u32,
    pub size: Size,
    /// Columns and rows it covers, where that is known.
    pub cells: Option<Size>,
    /// The terminal has an image of this size and id: only its pixels are replaced.
    pub again: bool,
}

/// The command that sends `image`. The terminal answers it.
pub fn send(image: &Image, body: &Body) -> Vec<u8> {
    let mut out = Vec::with_capacity(96 + body.rest.len());
    let Image { id, size, cells, again } = *image;
    let _ = match (again, cells) {
        (true, _) => write!(out, "\x1b_Ga=f,r=1,X=1,i={id}"),
        (false, Some(c)) => write!(out, "\x1b_Ga=T,U=1,i={id},c={},r={}", c.w, c.h),
        (false, None) => write!(out, "\x1b_Ga=t,i={id}"),
    };
    let _ = match body.pixels {
        Pixels::Rgba => write!(out, ",f=32,s={},v={}", size.w, size.h),
        Pixels::PackedRgba => write!(out, ",f=32,o=z,s={},v={}", size.w, size.h),
        Pixels::PackedRgb => write!(out, ",f=24,o=z,s={},v={}", size.w, size.h),
        Pixels::Png => write!(out, ",f=100"),
    };
    if body.file {
        out.extend_from_slice(b",t=f");
    }
    out.extend_from_slice(&body.rest);
    out
}

/// Writes `payload` as text behind a command's head, and the commands that carry on with it.
fn pieces(payload: &[u8], out: &mut Vec<u8>) {
    let mut pieces = payload.chunks(CHUNK / 4 * 3).peekable();
    let mut first = true;
    while let Some(piece) = pieces.next() {
        let more = pieces.peek().is_some();
        out.extend_from_slice(match (first, more) {
            (true, false) => b";",
            (true, true) => b",m=1;",
            (false, true) => b"\x1b_Gm=1;",
            (false, false) => b"\x1b_Gm=0;",
        });
        base64(piece, out);
        out.extend_from_slice(b"\x1b\\");
        first = false;
    }
}

/// Says how many cells a picture covers.
pub fn place(id: u32, cells: Size) -> Vec<u8> {
    format!("\x1b_Ga=p,U=1,i={id},c={},r={},q=2\x1b\\", cells.w, cells.h).into_bytes()
}

/// Takes a picture off the terminal, its pixels too.
pub fn delete(id: u32) -> Vec<u8> {
    format!("\x1b_Ga=d,d=I,i={id},q=2\x1b\\").into_bytes()
}

/// The ids of questions between images, from here on; pictures have lower ones.
pub const FENCES: u32 = 0x100_0000;

/// A question that changes nothing and is answered in its turn: once it is, no image sent
/// before it gets an answer any more.
pub fn question(id: u32) -> Vec<u8> {
    format!("\x1b_Gi={id},s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\").into_bytes()
}

/// The question every terminal answers: what it is.
pub const ATTRIBUTES: &[u8] = b"\x1b[c";

/// Asks whether the terminal has Zemes, and where.
pub fn ask_for_link() -> Vec<u8> {
    let mut out = b"\x1bP+q".to_vec();
    for b in NAME.bytes() {
        let _ = write!(out, "{b:02x}");
    }
    out.extend_from_slice(b"\x1b\\");
    out
}

/// Asks for all that decides how pictures are sent but Zemes: whether the terminal has kitty's
/// graphics and whether it can read `file` (3 bytes). The last question is one every terminal
/// answers: what has no answer by then has none.
pub fn questions(file: Option<&Path>) -> Vec<u8> {
    let mut out = question(KITTY_QUERY_ID);
    if let Some(file) = file {
        let _ = write!(out, "\x1b_Gi={KITTY_FILE_QUERY_ID},s=1,v=1,a=q,f=24,t=f");
        pieces(file.as_os_str().as_encoded_bytes(), &mut out);
    }
    out.extend_from_slice(ATTRIBUTES);
    out
}

/// A picture packed as text, at half its strength if it is to be `faint`.
pub fn pack(held: &Held, faint: bool) -> Body {
    let (w, h) = (held.size.w as usize, held.size.h as usize);
    if held.format.alpha() || faint {
        let mut rgba = vec![0; w * h * 4];
        held.copy(&mut rgba, w * 4, Format::Rgba);
        if faint {
            halve(&mut rgba);
        }
        return Body::here(&deflate::zlib(&rgba), Pixels::PackedRgba);
    }
    let blue_first = held.format.blue_first();
    let mut rgb = Vec::with_capacity(w * h * 3);
    for p in held.rows().flat_map(|row| row.as_chunks::<4>().0) {
        let [a, b, c, _] = *p;
        rgb.extend_from_slice(&if blue_first { [c, b, a] } else { [a, b, c] });
    }
    Body::here(&deflate::zlib(&rgb), Pixels::PackedRgb)
}

pub(in crate::terminal) fn base64(bytes: &[u8], out: &mut Vec<u8>) {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (threes, rest) = bytes.as_chunks::<3>();
    for t in threes {
        let n = u32::from_be_bytes([0, t[0], t[1], t[2]]);
        out.extend_from_slice(&[18, 12, 6, 0].map(|s| DIGITS[(n >> s) as usize & 63]));
    }
    if !rest.is_empty() {
        let n = u32::from(rest[0]) << 16 | u32::from(*rest.get(1).unwrap_or(&0)) << 8;
        let mut four = [18, 12, 6, 0].map(|s| DIGITS[(n >> s) as usize & 63]);
        four[rest.len() + 1..].fill(b'=');
        out.extend_from_slice(&four);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(bytes: Vec<u8>) -> String {
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn base64_as_everyone_writes_it() {
        for (plain, coded) in
            [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg==")]
        {
            let mut out = Vec::new();
            base64(plain.as_bytes(), &mut out);
            assert_eq!(text(out), coded);
        }
    }

    #[test]
    fn a_first_frame_places_itself_and_the_next_only_brings_pixels() {
        let first =
            Image { id: 7, size: Size::new(2, 3), cells: Some(Size::new(4, 5)), again: false };
        let body = Body::file(Path::new("foo"), Pixels::Rgba);
        assert_eq!(
            text(send(&first, &body)),
            "\x1b_Ga=T,U=1,i=7,c=4,r=5,f=32,s=2,v=3,t=f;Zm9v\x1b\\"
        );
        assert_eq!(
            text(send(&Image { again: true, ..first }, &body)),
            "\x1b_Ga=f,r=1,X=1,i=7,f=32,s=2,v=3,t=f;Zm9v\x1b\\"
        );
        let unplaced = Image { cells: None, ..first };
        let file = Body::here(b"foo", Pixels::Png);
        assert_eq!(text(send(&unplaced, &file)), "\x1b_Ga=t,i=7,f=100;Zm9v\x1b\\");
    }

    #[test]
    fn a_question_has_an_id_no_picture_has() {
        assert_eq!(text(question(FENCES | 5)), "\x1b_Gi=16777221,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\");
    }

    #[test]
    fn long_pixels_go_in_pieces() {
        let image = Image { id: 7, size: Size::new(1, 1), cells: None, again: false };
        let sent = text(send(&image, &Body::here(&[0; 3072 * 2 + 3], Pixels::Png)));
        let pieces: Vec<&str> = sent.split_terminator("\x1b\\").collect();
        assert_eq!(pieces.len(), 3);
        assert_eq!(pieces[0].len(), "\x1b_Ga=t,i=7,f=100,m=1;".len() + CHUNK);
        assert!(pieces[1].starts_with("\x1b_Gm=1;AAAA"));
        assert_eq!(pieces[2], "\x1b_Gm=0;AAAA");
    }

    #[test]
    fn the_questions_end_with_the_one_every_terminal_answers() {
        let asked = text(questions(Some(Path::new("foo"))));
        assert_eq!(
            asked,
            "\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\\
             \x1b_Gi=32,s=1,v=1,a=q,f=24,t=f;Zm9v\x1b\\\x1b[c"
        );
        assert_eq!(text(ask_for_link()), "\x1bP+q7a656d6573\x1b\\");
    }
}
