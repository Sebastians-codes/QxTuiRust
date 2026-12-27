//! The parts of the screen a frame has to write.

/// A changed region, in cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DamageRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl DamageRect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub const fn right(self) -> i32 {
        self.x.saturating_add(self.w)
    }

    pub const fn bottom(self) -> i32 {
        self.y.saturating_add(self.h)
    }

    /// Overlapping or sharing an edge or a corner: writing both as one saves a cursor move.
    pub const fn touches(self, o: Self) -> bool {
        self.x <= o.right() && o.x <= self.right() && self.y <= o.bottom() && o.y <= self.bottom()
    }

    pub fn union(self, o: Self) -> Self {
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        let right = self.right().max(o.right());
        let bottom = self.bottom().max(o.bottom());
        Self::new(x, y, right.saturating_sub(x), bottom.saturating_sub(y))
    }
}

/// Merges rects until none touch, and leaves them top to bottom, left to right.
///
/// The result doesn't depend on the order of merging (bounding boxes only grow, so two that
/// touch end up together whatever comes first). That allows a fast order: sorted by row, each
/// rect is compared only with those starting no lower than its bottom edge.
pub fn coalesce(rects: &mut Vec<DamageRect>) {
    while rects.len() > 1 {
        rects.sort_unstable_by_key(|r| (r.y, r.x));
        let mut merged = false;
        for i in 0..rects.len() {
            // a negative width: merged away in this pass
            if rects[i].w < 0 {
                continue;
            }
            for j in i + 1..rects.len() {
                let other = rects[j];
                if other.y > rects[i].bottom() {
                    break;
                }
                if other.w < 0 || !rects[i].touches(other) {
                    continue;
                }
                rects[i] = rects[i].union(other);
                rects[j].w = -1;
                merged = true;
            }
        }
        if !merged {
            break;
        }
        rects.retain(|r| r.w >= 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joined(mut rects: Vec<DamageRect>) -> Vec<DamageRect> {
        coalesce(&mut rects);
        rects
    }

    const fn rect(x: i32, y: i32, w: i32, h: i32) -> DamageRect {
        DamageRect::new(x, y, w, h)
    }

    #[test]
    fn a_union_past_the_ends_of_i32_stops_there() {
        let far = rect(-5, -5, i32::MAX, i32::MAX).union(rect(i32::MAX - 1, i32::MAX - 1, 9, 9));
        assert_eq!(far, rect(-5, -5, i32::MAX, i32::MAX));
    }

    #[test]
    fn coalesce_merges_overlapping() {
        assert_eq!(joined(vec![rect(0, 0, 10, 5), rect(5, 2, 10, 5)]), [rect(0, 0, 15, 7)]);
    }

    #[test]
    fn coalesce_merges_touching() {
        assert_eq!(joined(vec![rect(0, 0, 10, 5), rect(10, 0, 10, 5)]), [rect(0, 0, 20, 5)]);
    }

    #[test]
    fn coalesce_keeps_disjoint_separate() {
        assert_eq!(joined(vec![rect(0, 0, 5, 5), rect(20, 20, 5, 5)]).len(), 2);
    }

    #[test]
    fn coalesce_sorts_raster_order() {
        let got = joined(vec![rect(30, 10, 2, 2), rect(0, 10, 2, 2), rect(0, 0, 2, 2)]);
        assert_eq!(got, [rect(0, 0, 2, 2), rect(0, 10, 2, 2), rect(30, 10, 2, 2)]);
    }

    #[test]
    fn coalesce_chain_merges() {
        let chain = vec![rect(0, 0, 5, 5), rect(5, 0, 5, 5), rect(10, 0, 5, 5)];
        assert_eq!(joined(chain), [rect(0, 0, 15, 5)]);
    }

    /// Merging any two that touch and starting over: slow, and plainly right.
    fn restarting(mut rects: Vec<DamageRect>) -> Vec<DamageRect> {
        let pair = |rects: &[DamageRect]| {
            (0..rects.len()).find_map(|i| {
                (i + 1..rects.len()).find(|&j| rects[i].touches(rects[j])).map(|j| (i, j))
            })
        };
        while let Some((i, j)) = pair(&rects) {
            rects[i] = rects[i].union(rects[j]);
            rects.swap_remove(j);
        }
        rects.sort_by_key(|r| (r.y, r.x));
        rects
    }

    #[test]
    fn coalesce_gives_exactly_what_restarting_after_every_merge_gives() {
        let mut state = 3u64;
        let mut below = |n: i32| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % n as u64) as i32
        };
        for _ in 0..3000 {
            let (n, spread) = (1 + below(64), 4 + below(117));
            let rects: Vec<_> = (0..n)
                .map(|_| rect(below(spread), below(spread / 2 + 1), 1 + below(6), 1 + below(3)))
                .collect();
            assert_eq!(joined(rects.clone()), restarting(rects));
        }
    }
}
