//! A weighted luminance histogram on a log2 scale, and percentiles of it.

/// Range of log2 luminance the histogram covers; values outside land in the end bins.
const LOG_MIN: f32 = -20.0;
const LOG_MAX: f32 = 4.0;
/// 4096 bins over 24 stops: about 0.006 stops per bin.
const BINS: usize = 4096;

/// Weighted counts of log2 linear luminance.
#[derive(Debug, Clone)]
pub(crate) struct LogHistogram {
    bins: Vec<f32>,
    total: f32,
}

impl Default for LogHistogram {
    fn default() -> Self {
        Self {
            bins: vec![0.0; BINS],
            total: 0.0,
        }
    }
}

impl LogHistogram {
    fn bin(log_l: f32) -> usize {
        let t = (log_l - LOG_MIN) / (LOG_MAX - LOG_MIN);
        ((t * BINS as f32) as isize).clamp(0, BINS as isize - 1) as usize
    }

    /// log2 luminance at the centre of bin `i`.
    fn center(i: usize) -> f32 {
        LOG_MIN + (i as f32 + 0.5) / BINS as f32 * (LOG_MAX - LOG_MIN)
    }

    /// Add linear luminance `l` with weight `w`.
    pub fn add(&mut self, l: f32, w: f32) {
        let log_l = if l > 0.0 { l.log2() } else { LOG_MIN };
        self.bins[Self::bin(log_l)] += w;
        self.total += w;
    }

    pub fn total(&self) -> f32 {
        self.total
    }

    /// Non-empty bins as (linear luminance at the bin centre, weight).
    pub fn iter(&self) -> impl Iterator<Item = (f32, f32)> + '_ {
        self.bins
            .iter()
            .enumerate()
            .filter(|(_, w)| **w > 0.0)
            .map(|(i, w)| (Self::center(i).exp2(), *w))
    }

    /// Linear luminance below which a share `p` (0..1) of the weight lies.
    pub fn percentile(&self, p: f32) -> f32 {
        let target = p.clamp(0.0, 1.0) * self.total;
        let mut acc = 0.0;
        for (i, w) in self.bins.iter().enumerate() {
            acc += w;
            if acc >= target && *w > 0.0 {
                return Self::center(i).exp2();
            }
        }
        Self::center(BINS - 1).exp2()
    }

    /// Weighted mean of log2 luminance over the bins between percentiles `lo` and `hi`.
    pub fn log_mean_between(&self, lo: f32, hi: f32) -> f32 {
        let (a, b) = (lo * self.total, hi * self.total);
        let (mut acc, mut sum, mut weight) = (0.0f32, 0.0f32, 0.0f32);
        for (i, &w) in self.bins.iter().enumerate() {
            // The part of this bin's weight that falls inside [a, b].
            let inside = ((acc + w).min(b) - acc.max(a)).max(0.0);
            sum += inside * Self::center(i);
            weight += inside;
            acc += w;
        }
        if weight > 0.0 { sum / weight } else { LOG_MIN }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_of_two_values() {
        let mut h = LogHistogram::default();
        h.add(0.01, 1.0);
        h.add(0.5, 3.0);
        assert!((h.percentile(0.1) / 0.01 - 1.0).abs() < 0.01);
        assert!((h.percentile(0.5) / 0.5 - 1.0).abs() < 0.01);
        assert!((h.total() - 4.0).abs() < 1e-6);
    }

    #[test]
    fn log_mean_skips_trimmed_tails() {
        let mut h = LogHistogram::default();
        h.add(0.0, 1.0);
        h.add(0.25, 98.0);
        h.add(4.0, 1.0);
        assert!((h.log_mean_between(0.01, 0.99) - (-2.0)).abs() < 0.01);
    }
}
