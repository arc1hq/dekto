//! The one end of a refresh that was asked for, whatever becomes of it.
use super::*;

/// Keeps how refreshes ended, each as its number and the end's `Debug` text.
#[derive(Default)]
pub(crate) struct Ends(Mutex<Vec<(u64, String)>>);

impl Observer for Ends {
    fn observe(&self, observation: Observation) {
        let Observation::Refresh { number, end, .. } = observation else {
            panic!("not the end of a refresh: {observation:?}")
        };
        lock(&self.0).push((number.get(), format!("{end:?}")));
    }
}

impl Ends {
    pub(crate) fn new() -> Arc<Self> {
        Arc::default()
    }

    /// A refresh of the first session, whose script does not exist.
    pub(crate) fn ask(self: &Arc<Self>, number: u64) -> Asked {
        RefreshTarget::off(self.clone()).ask(Refresh {
            session: SessionNumber::FIRST,
            number: RefreshNumber::new(number),
            script: "/nonexistent/refresh.js".into(),
        })
    }

    /// What ended since the last call, in order.
    pub(crate) fn take(&self) -> Vec<(u64, String)> {
        std::mem::take(&mut *lock(&self.0))
    }
}

/// One of [`Ends::take`]'s.
pub(crate) fn ended(number: u64, end: &str) -> (u64, String) {
    (number, end.to_owned())
}

#[test]
fn a_refresh_that_is_ended_ends_once_and_one_that_is_dropped_ends_as_stopped() {
    let ends = Ends::new();
    ends.ask(1).end(RefreshEnd::Superseded);
    assert_eq!(ends.take(), [ended(1, "Superseded")]);
    drop(ends.ask(2));
    assert_eq!(ends.take(), [ended(2, "Stopped")]);
}

#[test]
fn a_run_that_takes_no_refreshes_refuses_one_before_it_looks_for_its_script() {
    let ends = Ends::new();
    let target = RefreshTarget::off(ends.clone());
    target.serve(ends.ask(1));
    // Naming a session changes nothing.
    target.route(None);
    target.serve(ends.ask(2));
    assert_eq!(
        ends.take(),
        [ended(1, "Refused(Disabled)"), ended(2, "Refused(Disabled)")]
    );
}
