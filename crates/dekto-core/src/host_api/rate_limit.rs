use std::time::Duration;

use super::{
    HOST_API_OPEN_BURST, HOST_API_OPEN_RATE, HOST_API_QUERY_BURST, HOST_API_QUERY_RATE,
    HostApiError, MAX_SESSION_URL_OPENS, NOTIFICATION_POST_BURST, NOTIFICATION_POST_INTERVAL,
    NOTIFICATION_QUERY_BURST, NOTIFICATION_QUERY_RATE,
};

/// Independent native admission buckets; Clipboard read and write share one bucket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostApiRateKind {
    /// Clipboard family, ten per second with burst two.
    Clipboard,
    /// Handler queries, ten per second with burst two.
    CanOpenUrl,
    /// URL opens, one per second with burst one and a session cap.
    OpenUrl,
    /// Notification posts, one per three seconds with burst ten (NTF-1).
    NotificationPost,
    /// Notification permission reads and requests, ten per second with burst two
    /// (NTF-1). `listen` takes no token.
    NotificationQuery,
}

#[derive(Debug)]
struct Bucket {
    updated: Duration,
    /// Accumulated refill time in nanoseconds; one token costs `period`.
    credit: u128,
    /// Nanoseconds that refill one token.
    period: u128,
    burst: u32,
}

/// The refill period of `rate` tokens per second. Evaluated only in the constants below,
/// so a rate that is zero or does not divide a second fails to compile.
const fn per_second(rate: u32) -> Duration {
    const NANOS_PER_SECOND: u32 = 1_000_000_000;
    assert!(
        rate > 0 && NANOS_PER_SECOND.is_multiple_of(rate),
        "a per-second rate divides a second into whole nanoseconds"
    );
    Duration::new(0, NANOS_PER_SECOND / rate)
}

const QUERY_PERIOD: Duration = per_second(HOST_API_QUERY_RATE);
const OPEN_PERIOD: Duration = per_second(HOST_API_OPEN_RATE);
const NOTIFICATION_QUERY_PERIOD: Duration = per_second(NOTIFICATION_QUERY_RATE);
// A zero period would admit every post.
const _: () = assert!(!NOTIFICATION_POST_INTERVAL.is_zero());

impl Bucket {
    /// A full bucket refilling one token per `period`.
    fn new(now: Duration, period: Duration, burst: u32) -> Self {
        let period = period.as_nanos();
        Self {
            updated: now,
            credit: u128::from(burst).saturating_mul(period),
            period,
            burst,
        }
    }

    fn admit(&mut self, now: Duration) -> Result<(), HostApiError> {
        // Regressing injected clocks never mint tokens or move the baseline backward.
        let elapsed = now.saturating_sub(self.updated).as_nanos();
        self.updated = self.updated.max(now);
        self.credit = self
            .credit
            .saturating_add(elapsed)
            .min(u128::from(self.burst).saturating_mul(self.period));
        if self.credit < self.period {
            return Err(HostApiError::RateLimited);
        }
        self.credit -= self.period;
        Ok(())
    }
}

/// Fixed-size native token buckets driven only by injected elapsed time.
///
/// Clipboard and linking keep one limiter per session. Notifications keep one for the
/// whole process, so a reload or an update apply never refills their buckets (NTF-1).
///
/// Call admission after reservation/submission can succeed, passing any Busy, invalid,
/// policy, or lifecycle failure as `prerequisites`. Such failures consume no tokens.
/// Admitted calls count even when the OS later refuses. Do not reset per request.
#[derive(Debug)]
pub struct HostApiRateLimiter {
    clipboard: Bucket,
    query: Bucket,
    open: Bucket,
    notification_post: Bucket,
    notification_query: Bucket,
    accepted_opens: u32,
}

impl HostApiRateLimiter {
    /// Starts full buckets and a zero open count at the native clock's origin.
    #[must_use]
    pub fn new(now: Duration) -> Self {
        Self {
            clipboard: Bucket::new(now, QUERY_PERIOD, HOST_API_QUERY_BURST),
            query: Bucket::new(now, QUERY_PERIOD, HOST_API_QUERY_BURST),
            open: Bucket::new(now, OPEN_PERIOD, HOST_API_OPEN_BURST),
            notification_post: Bucket::new(
                now,
                NOTIFICATION_POST_INTERVAL,
                NOTIFICATION_POST_BURST,
            ),
            notification_query: Bucket::new(
                now,
                NOTIFICATION_QUERY_PERIOD,
                NOTIFICATION_QUERY_BURST,
            ),
            accepted_opens: 0,
        }
    }

    /// Admits one eligible call, charging exactly one token and optionally one open.
    ///
    /// # Errors
    /// Returns the prerequisite error unchanged, or `RateLimited` at bucket/session bounds.
    pub fn admit(
        &mut self,
        kind: HostApiRateKind,
        now: Duration,
        prerequisites: Result<(), HostApiError>,
    ) -> Result<(), HostApiError> {
        prerequisites?;
        match kind {
            HostApiRateKind::Clipboard => self.clipboard.admit(now),
            HostApiRateKind::CanOpenUrl => self.query.admit(now),
            HostApiRateKind::OpenUrl => {
                self.check_open_session_limit()?;
                self.open.admit(now)?;
                self.accepted_opens += 1;
                Ok(())
            }
            HostApiRateKind::NotificationPost => self.notification_post.admit(now),
            HostApiRateKind::NotificationQuery => self.notification_query.admit(now),
        }
    }

    /// Number of admitted opens, including subsequent OS failures; never exceeds 60.
    #[must_use]
    pub const fn accepted_opens(&self) -> u32 {
        self.accepted_opens
    }

    /// Rechecks the session ceiling before admission; the sixtieth admitted open is valid.
    ///
    /// Execution must retain admission order and the admission's ordinal: an admitted
    /// open may execute iff its ordinal is at most `MAX_SESSION_URL_OPENS`. Rechecking
    /// this admission guard after charging the sixtieth would incorrectly reject it.
    ///
    /// # Errors
    /// Returns `RateLimited` once no further open may be admitted.
    pub fn check_open_session_limit(&self) -> Result<(), HostApiError> {
        if self.accepted_opens >= MAX_SESSION_URL_OPENS {
            return Err(HostApiError::RateLimited);
        }
        Ok(())
    }
}
