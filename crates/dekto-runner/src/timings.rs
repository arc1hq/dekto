use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Clone)]
pub(crate) struct Timings(Arc<Mutex<State>>);

struct State {
    started: Instant,
    marks: Vec<(&'static str, Duration)>,
    pending: BTreeMap<u64, Instant>,
    submitted: u64,
    first_applied: bool,
    latencies: Vec<Duration>,
    first_decoded: bool,
}

impl Timings {
    pub(crate) fn new(started: Instant) -> Self {
        Self(Arc::new(Mutex::new(State {
            started,
            marks: Vec::new(),
            pending: BTreeMap::new(),
            submitted: 1, // Native root registration advances revision to one.
            first_applied: false,
            latencies: Vec::new(),
            first_decoded: true,
        })))
    }

    pub(crate) fn mark(&self, name: &'static str) {
        let mut state = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let elapsed = state.started.elapsed();
        state.marks.push((name, elapsed));
    }

    pub(crate) fn submitted(&self) {
        let mut state = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.first_decoded {
            let elapsed = state.started.elapsed();
            state.marks.push(("first batch decoded", elapsed));
            state.first_decoded = false;
        }
        // This sink is the runner's only submitter. Each accepted batch advances
        // revision once; rejection freezes the surface, and a closed transport
        // cannot accept later submissions. Thus no successful apply can drift.
        state.submitted += 1;
        let revision = state.submitted;
        state.pending.insert(revision, Instant::now());
    }

    pub(crate) fn applied(&self, revision: u64) {
        let mut state = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let submitted = state.take_submission(revision);
        let elapsed = submitted.elapsed();
        if state.first_applied {
            state.latencies.push(elapsed);
        } else {
            state.first_applied = true;
            let elapsed = state.started.elapsed();
            state.marks.push(("first batch applied", elapsed));
        }
    }

    pub(crate) fn report(&self) {
        for line in self.lines() {
            eprintln!("{line}");
        }
    }

    /// The report, one milestone or summary per line.
    pub(crate) fn lines(&self) -> Vec<String> {
        let mut state = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut lines: Vec<_> = state
            .marks
            .iter()
            .map(|(name, elapsed)| {
                format!("[timings] {name}: {:.3} ms", elapsed.as_secs_f64() * 1000.0)
            })
            .collect();
        lines.push(if let Some(summary) = summarize(&mut state.latencies) {
            format!(
                "[timings] later commits: count={} median={:.3} p95={:.3} max={:.3} ms",
                summary.count,
                summary.median.as_secs_f64() * 1000.0,
                summary.p95.as_secs_f64() * 1000.0,
                summary.max.as_secs_f64() * 1000.0
            )
        } else {
            "[timings] later commits: count=0".to_owned()
        });
        lines
    }
}

impl State {
    // Every successful revision has a timestamp installed before enqueueing by
    // the sole submitter; fatal rejection/closure permits no later successful apply.
    fn take_submission(&mut self, revision: u64) -> Instant {
        debug_assert!(self.pending.contains_key(&revision));
        self.pending
            .remove(&revision)
            .unwrap_or_else(|| unreachable!("every applied revision has a submission timestamp"))
    }
}

struct Summary {
    count: usize,
    median: Duration,
    p95: Duration,
    max: Duration,
}

#[expect(
    clippy::indexing_slicing,
    clippy::unchecked_time_subtraction,
    reason = "indices are below the checked nonzero count; sorting guarantees upper >= lower"
)]
fn summarize(latencies: &mut [Duration]) -> Option<Summary> {
    let count = latencies.len();
    if count == 0 {
        return None;
    }
    latencies.sort_unstable();
    let lower = latencies[(count - 1) / 2];
    let upper = latencies[count / 2];
    Some(Summary {
        count,
        median: lower + (upper - lower) / 2,
        p95: latencies[count - count / 20 - 1],
        max: latencies[count - 1],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statistics_cover_empty_single_even_and_nearest_rank() {
        assert!(summarize(&mut []).is_none());
        let mut latencies: Vec<_> = (1..=20).rev().map(Duration::from_millis).collect();
        let summary = summarize(&mut latencies).expect("nonempty");
        assert_eq!(summary.count, 20);
        assert_eq!(summary.median, Duration::from_micros(10_500));
        assert_eq!(summary.p95, Duration::from_millis(19));
        assert_eq!(summary.max, Duration::from_millis(20));
        let summary = summarize(&mut [Duration::from_millis(7)]).expect("nonempty");
        assert_eq!(summary.median, summary.max);
        assert_eq!(summary.p95, summary.max);
    }

    #[test]
    fn first_commit_is_excluded_from_later_latencies() {
        let timings = Timings::new(Instant::now());
        timings.submitted();
        timings.applied(2);
        timings.submitted();
        timings.applied(3);
        let state = timings
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(state.pending.is_empty());
        assert_eq!(state.latencies.len(), 1);
        assert_eq!(
            state
                .marks
                .iter()
                .map(|(name, _)| *name)
                .collect::<Vec<_>>(),
            ["first batch decoded", "first batch applied"]
        );
    }
}

#[cfg(test)]
mod revision_tests {
    use super::*;

    #[test]
    fn missing_apply_does_not_shift_later_revision_sample() {
        let timings = Timings::new(Instant::now());
        timings.submitted();
        timings.submitted();
        timings.applied(3);
        let state = timings
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(state.pending.contains_key(&2));
        assert!(!state.pending.contains_key(&3));
    }
}
