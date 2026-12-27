//! Finds the cursor position report in the input while a query for it is pending.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Ground,
    Esc,
    Csi,
}

/// Watches for CSI row ; col R. Every other byte passes through in order (keys typed during
/// the query, other sequences whole), so nothing is lost or leaks as a typed key.
#[derive(Debug, Default)]
pub struct CprSniffer {
    /// Let "CSI 1 ; 2..16 R" through as a key: it is also Shift/Ctrl/Alt+F3 on xterm-style
    /// keyboards. For filtering a reply that may never come, over seconds the user types in: a
    /// real report from row 1 is then passed on too, which only costs a stray key event, while
    /// eating F3 would lose the user's key.
    pub pass_key_shapes: bool,
    state: State,
    seq: Vec<u8>,
    row: i32,
    col: i32,
    in_col: bool,
    // digits and at most one ';' so far: still a possible report
    shaped: bool,
    result: Option<(i32, i32)>,
}

impl CprSniffer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Row and column of the report, once it has come.
    pub fn result(&self) -> Option<(i32, i32)> {
        self.result
    }

    /// Reads one byte. Bytes that are not part of the report are appended to `pass` as they
    /// are ruled out.
    pub fn feed(&mut self, b: u8, pass: &mut Vec<u8>) {
        if self.result.is_some() {
            return pass.push(b);
        }
        match self.state {
            State::Ground if b == 0x1b => {
                self.seq.push(b);
                self.state = State::Esc;
            }
            State::Ground => pass.push(b),
            State::Esc => match b {
                b'[' => {
                    self.seq.push(b);
                    self.state = State::Csi;
                    (self.row, self.col, self.in_col, self.shaped) = (0, 0, false, true);
                }
                0x1b => {
                    pass.append(&mut self.seq);
                    self.seq.push(b);
                }
                _ => {
                    self.seq.push(b);
                    self.flush_pending(pass);
                }
            },
            State::Csi => {
                self.seq.push(b);
                match b {
                    0x30..=0x3f => {
                        if b.is_ascii_digit() {
                            let n = if self.in_col { &mut self.col } else { &mut self.row };
                            match n.checked_mul(10).and_then(|n| n.checked_add(i32::from(b - b'0')))
                            {
                                Some(more) => *n = more,
                                None => self.shaped = false, // too long to be a position
                            }
                        } else if b == b';' && !self.in_col {
                            self.in_col = true;
                        } else {
                            self.shaped = false; // a '?' prefix, ':', a second ';' …
                        }
                    }
                    0x40..=0x7e => {
                        let key_shape =
                            self.pass_key_shapes && self.row == 1 && (2..=16).contains(&self.col);
                        let report = b == b'R' && self.shaped && self.in_col;
                        if report && self.row > 0 && self.col > 0 && !key_shape {
                            self.result = Some((self.row, self.col));
                            self.seq.clear();
                            self.state = State::Ground;
                        } else {
                            self.flush_pending(pass);
                        }
                    }
                    0x1b => {
                        // a new sequence aborts this one
                        self.seq.pop();
                        self.flush_pending(pass);
                        self.seq.push(b);
                        self.state = State::Esc;
                    }
                    0x20..=0x2f => self.shaped = false, // intermediate
                    _ => self.flush_pending(pass),      // a control byte inside CSI: malformed
                }
            }
        }
    }

    /// Gives up (the query timed out): releases any half-seen sequence.
    pub fn flush_pending(&mut self, pass: &mut Vec<u8>) {
        pass.append(&mut self.seq);
        self.state = State::Ground;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_reply_filter_lets_modified_f3_through() {
        let mut sniffer = CprSniffer { pass_key_shapes: true, ..CprSniffer::new() };
        let mut pass = Vec::new();
        b"\x1b[1;5R".iter().for_each(|&b| sniffer.feed(b, &mut pass)); // Ctrl+F3
        assert_eq!(sniffer.result(), None);
        assert_eq!(pass, b"\x1b[1;5R");

        b"\x1b[12;40R".iter().for_each(|&b| sniffer.feed(b, &mut pass)); // a real report
        assert_eq!(sniffer.result(), Some((12, 40)));
    }

    #[test]
    fn a_report_with_an_overflowing_number_is_none() {
        let mut sniffer = CprSniffer::new();
        let mut pass = Vec::new();
        let seq = b"\x1b[4294967297;5R";
        seq.iter().for_each(|&b| sniffer.feed(b, &mut pass));
        assert_eq!(sniffer.result(), None);
        assert_eq!(pass, seq);
    }

    #[test]
    fn keys_around_the_report_pass_in_order() {
        let mut sniffer = CprSniffer::new();
        let mut pass = Vec::new();
        b"a\x1b[A\x1b[3;7Rb\x1b".iter().for_each(|&b| sniffer.feed(b, &mut pass));
        assert_eq!(sniffer.result(), Some((3, 7)));
        assert_eq!(pass, b"a\x1b[Ab\x1b");
    }
}
