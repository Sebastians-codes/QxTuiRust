#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseKind {
    Press,
    Release,
    Motion,
    WheelUp,
    WheelDown,
    WheelLeft,
    WheelRight,
}

/// A mouse event in 0-based cell coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MouseEvent {
    pub x: i32,
    pub y: i32,
    /// 0 left, 1 middle, 2 right, 3 none (a motion with no button held), 8 back, 9 forward,
    /// 10 and 11 further extra buttons; 0 for the wheel.
    pub button: i32,
    pub kind: MouseKind,
    /// The raw coordinates, 0-based: pixels when the terminal honours SGR pixel mode (?1016)
    /// and the app knows the cell size, which gives sub-cell drag resolution. -1 when unknown.
    pub px: i32,
    pub py: i32,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

impl MouseEvent {
    /// `px` and `py` of a release that no terminal sent: the button is up, but its release was
    /// lost. A widget holding the press gets it, where the pointer now is, to end its drag.
    pub const LOST: i32 = -2;

    /// Whether this is the release made up for a lost one: no click, so a widget does on it
    /// nothing that a click would.
    pub fn is_lost_release(&self) -> bool {
        self.kind == MouseKind::Release && self.px == Self::LOST
    }
}
