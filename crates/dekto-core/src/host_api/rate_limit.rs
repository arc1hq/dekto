use std::time::Duration;

use super::{
    HOST_API_OPEN_BURST, HOST_API_OPEN_RATE, HOST_API_QUERY_BURST, HOST_API_QUERY_RATE,
    HostApiError, MAX_SESSION_URL_OPENS,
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
}

#[derive(Debug)]
struct Bucket {
    updated: Duration,
    credit: u128,
    rate: u32,
    burst: u32,
}

const TOKEN: u128 = 1_000_000_000;

impl Bucket {
    fn new(now: Duration, rate: u32, burst: u32) -> Self {
        Self {
            updated: now,
            credit: u128::from(burst) * TOKEN,
            rate,
            burst,
        }
    }

    fn admit(&mut self, now: Duration) -> Result<(), HostApiError> {
        // Regressing injected clocks never mint tokens or move the baseline backward.
        let elapsed = now.saturating_sub(self.updated).as_nanos();
        self.updated = self.updated.max(now);
        self.credit = self
            .credit
            .saturating_add(elapsed.saturating_mul(u128::from(self.rate)))
            .min(u128::from(self.burst) * TOKEN);
        if self.credit < TOKEN {
            return Err(HostApiError::RateLimited);
        }
        self.credit -= TOKEN;
        Ok(())
    }
}

/// Fixed-size per-session native token buckets driven only by injected elapsed time.
///
/// Call admission after reservation/submission can succeed, passing any Busy, invalid,
/// policy, or lifecycle failure as `prerequisites`. Such failures consume no tokens.
/// Admitted calls count even when the OS later refuses. Do not reset per request.
#[derive(Debug)]
pub struct HostApiRateLimiter {
    clipboard: Bucket,
    query: Bucket,
    open: Bucket,
    accepted_opens: u32,
}

impl HostApiRateLimiter {
    /// Starts full buckets and a zero open count at the native clock's origin.
    #[must_use]
    pub fn new(now: Duration) -> Self {
        Self {
            clipboard: Bucket::new(now, HOST_API_QUERY_RATE, HOST_API_QUERY_BURST),
            query: Bucket::new(now, HOST_API_QUERY_RATE, HOST_API_QUERY_BURST),
            open: Bucket::new(now, HOST_API_OPEN_RATE, HOST_API_OPEN_BURST),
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
