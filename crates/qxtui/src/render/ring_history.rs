//! The last so many samples of a series, for sparklines and graphs.

/// A ring of samples: pushing into a full one drops the oldest.
#[derive(Clone, Debug)]
pub struct RingHistory {
    data: Vec<f32>,
    head: usize,
    len: usize,
    pushed: u64,
}

impl RingHistory {
    pub fn new(capacity: usize) -> Self {
        Self { data: vec![0.0; capacity], head: 0, len: 0, pushed: 0 }
    }

    /// How many samples were ever pushed: what shows the history is stale when this moved.
    pub fn pushed(&self) -> u64 {
        self.pushed
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn capacity(&self) -> usize {
        self.data.len()
    }

    /// Adds a sample; a history of capacity 0 keeps none.
    pub fn push(&mut self, value: f32) {
        self.pushed += 1;
        let capacity = self.data.len();
        if capacity == 0 {
            return;
        }
        self.data[self.head] = value;
        self.head = (self.head + 1) % capacity;
        self.len = capacity.min(self.len + 1);
    }

    /// The `i`th oldest sample, 0 the oldest.
    pub fn get(&self, i: usize) -> Option<f32> {
        (i < self.len).then(|| {
            // one turn around at most, so no division
            let at = self.oldest() + i;
            self.data[if at < self.data.len() { at } else { at - self.data.len() }]
        })
    }

    /// The value at a fractional index, on the line between its neighbours and held at the
    /// ends: lets a sparkline scroll smoothly between samples. 0 for no samples.
    pub fn at_interp(&self, index: f32) -> f32 {
        let at = |i| self.get(i).unwrap_or(0.0);
        let Some(last) = self.len.checked_sub(1) else { return 0.0 };
        if index <= 0.0 {
            return at(0);
        }
        if index >= last as f32 {
            return at(last);
        }
        let i = index as usize;
        let t = index - i as f32;
        at(i) * (1.0 - t) + at(i + 1) * t
    }

    /// The largest sample, at least `floor`. A sample that is no number makes it none.
    pub fn max(&self, floor: f32) -> f32 {
        // the samples lie in two runs at most
        let from = self.data.len().min(self.oldest() + self.len);
        let older = &self.data[self.oldest()..from];
        let newer = &self.data[..self.len - older.len()];
        older.iter().chain(newer).fold(floor, |max, &v| {
            let above = v.is_nan() || v > max || (v == max && max.is_sign_negative());
            if above { v } else { max }
        })
    }

    /// Where the oldest sample is.
    fn oldest(&self) -> usize {
        let at = self.head + self.data.len() - self.len;
        if at < self.data.len() { at } else { at - self.data.len() }
    }

    pub fn clear(&mut self) {
        self.len = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(capacity: usize, values: &[f32]) -> RingHistory {
        let mut history = RingHistory::new(capacity);
        values.iter().for_each(|&v| history.push(v));
        history
    }

    #[test]
    fn pushing_wraps_around() {
        let h = of(3, &[1.0, 2.0, 3.0, 4.0]);
        assert_eq!(h.len(), 3);
        assert_eq!([0, 1, 2, 3].map(|i| h.get(i)), [Some(2.0), Some(3.0), Some(4.0), None]);
    }

    #[test]
    fn the_largest_is_found_however_the_ring_has_turned() {
        for pushed in 1..12 {
            for capacity in 1..5 {
                for tallest in 0..pushed {
                    let values: Vec<f32> =
                        (0..pushed).map(|i| if i == tallest { 9.0 } else { 1.0 }).collect();
                    let held = tallest + capacity >= pushed;
                    let max = of(capacity, &values).max(0.0);
                    assert_eq!(max, if held { 9.0 } else { 1.0 }, "{capacity} {pushed} {tallest}");
                }
            }
        }
    }

    #[test]
    fn between_samples_is_on_the_line() {
        let h = of(4, &[0.0, 10.0]);
        assert!((h.at_interp(0.5) - 5.0).abs() < 1e-4);
        assert_eq!((h.at_interp(-1.0), h.at_interp(99.0)), (0.0, 10.0));
    }

    #[test]
    fn the_largest_is_at_least_the_floor() {
        let h = of(4, &[3.0]);
        assert_eq!((h.max(100.0), h.max(1.0)), (100.0, 3.0));
    }

    #[test]
    fn every_push_is_counted() {
        let mut h = of(8, &[1.0, 1.0]);
        assert_eq!(h.pushed(), 2);
        h.clear();
        assert_eq!((h.pushed(), h.len()), (2, 0));
        assert_eq!(of(0, &[1.0]).len(), 0);
    }
}
