//! The lists of the drawings on a screen, copied when a widget paints with them: the widget's
//! own may have changed again, or be gone, before the terminal has all it needs.

use super::{Listed, MOST_MARKS, MOST_POINTS, Mark, Marks, Points};
use crate::render::{Kind, Shape};

struct Kept<T> {
    version: u32,
    /// No shape names it any more: the next new list takes its place.
    free: bool,
    items: Vec<T>,
}

/// One list for each version some shape names.
#[derive(Default)]
pub(crate) struct Drawings {
    points: Vec<Kept<[f32; 2]>>,
    marks: Vec<Kept<Mark>>,
}

fn keep<T: Copy>(all: &mut Vec<Kept<T>>, list: &Listed<T>, most: usize) {
    let version = list.version();
    if let Some(kept) = all.iter_mut().find(|kept| kept.version == version) {
        kept.free = false;
        return;
    }
    let at = all.iter().position(|kept| kept.free).unwrap_or_else(|| {
        all.push(Kept { version, free: false, items: Vec::new() });
        all.len() - 1
    });
    let kept = &mut all[at];
    (kept.version, kept.free) = (version, false);
    kept.items.clear();
    kept.items.extend_from_slice(&list[..list.len().min(most)]);
}

fn of<T>(all: &[Kept<T>], version: u32) -> &[T] {
    all.iter().find(|kept| kept.version == version).map_or(&[], |kept| &kept.items)
}

impl Drawings {
    /// Copies what is not here yet, and answers what a shape names the two by.
    pub fn keep(&mut self, points: &Points, marks: &Marks) -> [u32; 2] {
        keep(&mut self.points, points, MOST_POINTS);
        keep(&mut self.marks, marks, MOST_MARKS);
        [points.version(), marks.version()]
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// Lets go of what none of `shapes` names.
    pub fn sweep<'a>(&mut self, shapes: impl Iterator<Item = &'a Shape>) {
        self.points.iter_mut().for_each(|kept| kept.free = true);
        self.marks.iter_mut().for_each(|kept| kept.free = true);
        let mut any = false;
        for [points, marks] in shapes.filter(|s| s.kind == Kind::Drawing).map(|s| s.lists) {
            any = true;
            let points = self.points.iter_mut().filter(|kept| kept.version == points);
            points.for_each(|kept| kept.free = false);
            let marks = self.marks.iter_mut().filter(|kept| kept.version == marks);
            marks.for_each(|kept| kept.free = false);
        }
        if !any {
            *self = Self::default();
        }
    }

    pub fn points(&self, version: u32) -> &[[f32; 2]] {
        of(&self.points, version)
    }

    pub fn marks(&self, version: u32) -> &[Mark] {
        of(&self.marks, version)
    }

    /// How many lists it has room for, those that are free too.
    #[cfg(test)]
    pub fn held(&self) -> [usize; 2] {
        [self.points.len(), self.marks.len()]
    }
}
