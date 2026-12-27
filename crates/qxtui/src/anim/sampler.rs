/// Samples a source at an interval, smooths it exponentially, and interpolates between the last
/// two samples when drawn.
#[derive(Clone, Copy, Debug)]
pub struct SmoothedSampler {
    interval_ms: f64,
    alpha: f64,
    previous: f64,
    current: f64,
    value: f64,
    phase: f32,
    sampled_at: Option<i64>,
}

impl SmoothedSampler {
    /// `alpha` is the weight of a new sample; 0.35 suits a readout.
    pub fn new(interval_ms: f64, alpha: f64) -> Self {
        Self {
            interval_ms,
            alpha,
            previous: 0.0,
            current: 0.0,
            value: 0.0,
            phase: 0.0,
            sampled_at: None,
        }
    }

    /// The smoothed value at the last sample.
    pub fn current(&self) -> f64 {
        self.current
    }

    /// The value for the time of the last [`SmoothedSampler::update`].
    pub fn value(&self) -> f64 {
        self.value
    }

    /// 0..1 between the last two samples (a sparkline's phase).
    pub fn phase(&self) -> f32 {
        self.phase
    }

    /// Call once per frame; answers whether it sampled the source.
    pub fn update(&mut self, now_ms: i64, source: impl FnOnce() -> f64) -> bool {
        let (at, sampled) = match self.sampled_at {
            None => {
                self.current = source();
                self.previous = self.current;
                (now_ms, true)
            }
            Some(at) if now_ms.saturating_sub(at) as f64 >= self.interval_ms => {
                self.previous = self.current;
                self.current += (source() - self.current) * self.alpha;
                (now_ms, true)
            }
            Some(at) => (at, false),
        };
        self.sampled_at = Some(at);
        // with no interval there is nothing to cross between two samples
        let f = if self.interval_ms == 0.0 {
            1.0
        } else {
            (now_ms.saturating_sub(at) as f64 / self.interval_ms).clamp(0.0, 1.0) as f32
        };
        self.phase = f;
        self.value = self.previous + (self.current - self.previous) * f64::from(f);
        sampled
    }
}
