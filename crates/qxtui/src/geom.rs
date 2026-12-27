//! Integer cell geometry, shared by layout, painting and input.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Size {
    pub w: i32,
    pub h: i32,
}

/// A rect in cells. It may lie outside the screen or be empty; painting clips it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Point {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

impl Size {
    pub const fn new(w: i32, h: i32) -> Self {
        Self { w, h }
    }
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    /// The first column past the right edge; `i32::MAX` for a rect that reaches further.
    pub const fn right(self) -> i32 {
        self.x.saturating_add(self.w)
    }

    /// The first row past the bottom edge; `i32::MAX` for a rect that reaches further.
    pub const fn bottom(self) -> i32 {
        self.y.saturating_add(self.h)
    }

    pub const fn is_empty(self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    pub const fn contains(self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    /// The part both rects cover; empty (w or h 0) when they don't meet.
    pub fn intersect(self, o: Rect) -> Rect {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        Rect::new(
            x,
            y,
            self.right().min(o.right()).saturating_sub(x).max(0),
            self.bottom().min(o.bottom()).saturating_sub(y).max(0),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX: i32 = i32::MAX;
    const MIN: i32 = i32::MIN;

    #[test]
    fn edges_stop_at_the_largest_and_smallest_numbers() {
        let far = Rect::new(1, 2, MAX, MAX);
        assert_eq!((far.right(), far.bottom()), (MAX, MAX));
        let before = Rect::new(-1, -2, MIN, MIN);
        assert_eq!((before.right(), before.bottom()), (MIN, MIN));
    }

    #[test]
    fn a_rect_reaching_past_the_end_contains_what_lies_before_it() {
        let far = Rect::new(1, 1, MAX, MAX);
        assert!(far.contains(1, 1) && far.contains(MAX - 1, MAX - 1));
        assert!(!far.contains(0, 1) && !far.contains(1, 0));
    }

    #[test]
    fn intersections_at_the_ends_do_not_overflow() {
        let wide = Rect::new(-5, -5, MAX, MAX);
        let far = Rect::new(10, 10, MAX, MAX);
        assert_eq!(wide.intersect(far), Rect::new(10, 10, MAX - 15, MAX - 15));
        // the right edge is the largest number, the left one negative
        let end = Rect::new(MAX, MAX, 1, 1);
        assert_eq!(end.intersect(wide), Rect::new(MAX, MAX, 0, 0));
        let negative = Rect::new(-3, -3, MIN, MIN);
        assert_eq!(far.intersect(negative), Rect::new(10, 10, 0, 0));
        assert_eq!(negative.intersect(negative), Rect::new(-3, -3, 0, 0));
    }
}
