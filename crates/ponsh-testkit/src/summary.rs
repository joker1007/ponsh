//! Summary statistics over latency samples.

use std::time::Duration;

use serde::Serialize;

/// Order statistics of a set of samples, in microseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Summary {
    /// The number of samples.
    pub count: usize,
    /// The smallest sample.
    pub min_us: u64,
    /// The 50th percentile.
    pub median_us: u64,
    /// The 95th percentile.
    pub p95_us: u64,
    /// The largest sample.
    pub max_us: u64,
}

impl Summary {
    /// Summarizes `samples`, or returns `None` when there are none.
    ///
    /// Percentiles use the nearest-rank method, so every reported value is an actual sample.
    #[must_use]
    pub fn from_samples(samples: &[Duration]) -> Option<Self> {
        let mut sorted: Vec<u64> = samples.iter().map(|sample| micros(*sample)).collect();
        sorted.sort_unstable();
        let (min_us, max_us) = (*sorted.first()?, *sorted.last()?);
        Some(Summary {
            count: sorted.len(),
            min_us,
            median_us: nearest_rank(&sorted, 50),
            p95_us: nearest_rank(&sorted, 95),
            max_us,
        })
    }
}

/// Converts to whole microseconds, saturating at `u64::MAX`.
#[must_use]
pub fn micros(duration: Duration) -> u64 {
    u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
}

/// Returns the smallest value that at least `percent` percent of `sorted` does not exceed.
fn nearest_rank(sorted: &[u64], percent: usize) -> u64 {
    let rank = (sorted.len() * percent).div_ceil(100).max(1);
    sorted[rank - 1]
}

#[cfg(test)]
mod tests {
    use proptest::prelude::{prop, proptest};

    use super::*;

    fn summarize(micros: &[u64]) -> Option<Summary> {
        let samples: Vec<Duration> = micros.iter().map(|us| Duration::from_micros(*us)).collect();
        Summary::from_samples(&samples)
    }

    #[test]
    fn no_samples_have_no_summary() {
        assert_eq!(summarize(&[]), None);
    }

    #[test]
    fn single_sample_is_every_statistic() {
        let want = Summary {
            count: 1,
            min_us: 7,
            median_us: 7,
            p95_us: 7,
            max_us: 7,
        };
        assert_eq!(summarize(&[7]), Some(want));
    }

    #[test]
    fn percentiles_use_nearest_rank() {
        let samples: Vec<u64> = (1..=100).rev().collect();
        let want = Summary {
            count: 100,
            min_us: 1,
            median_us: 50,
            p95_us: 95,
            max_us: 100,
        };
        assert_eq!(summarize(&samples), Some(want));
        assert_eq!(
            summarize(&[10, 20, 30, 40]).map(|summary| summary.median_us),
            Some(20)
        );
    }

    proptest! {
        #[test]
        fn statistics_are_ordered_samples(samples in prop::collection::vec(0u64..1_000_000, 1..50)) {
            let summary = summarize(&samples).expect("there is at least one sample");
            assert_eq!(summary.count, samples.len());
            assert!(summary.min_us <= summary.median_us, "{summary:?}");
            assert!(summary.median_us <= summary.p95_us, "{summary:?}");
            assert!(summary.p95_us <= summary.max_us, "{summary:?}");
            for value in [summary.min_us, summary.median_us, summary.p95_us, summary.max_us] {
                assert!(samples.contains(&value), "{value} is not a sample");
            }
        }
    }
}
