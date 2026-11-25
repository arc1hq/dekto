//! Policy-gated native URL dispatch; no URL is included in diagnostics.
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tansy_core::{
    HostApiError, HostApiPolicy, HostApiRateKind, HostApiRateLimiter, LinkCommand, LinkOperation,
    LinkResult, MAX_SESSION_URL_OPENS, NodeId, ParsedUrl, check_url,
};

pub(crate) struct Admission {
    root: NodeId,
    policy: HostApiPolicy,
    epoch: Instant,
    pub(crate) limiter: Arc<Mutex<HostApiRateLimiter>>,
}

impl Admission {
    pub(crate) fn new(root: NodeId, policy: HostApiPolicy) -> Self {
        Self {
            root,
            policy,
            epoch: Instant::now(),
            limiter: Arc::new(Mutex::new(HostApiRateLimiter::new(Duration::ZERO))),
        }
    }

    pub(crate) fn shared(root: NodeId, policy: HostApiPolicy) -> SharedAdmission {
        Arc::new(Mutex::new(Self::new(root, policy)))
    }

    pub(crate) fn shared_limiter(session: &SharedAdmission) -> Arc<Mutex<HostApiRateLimiter>> {
        session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .limiter
            .clone()
    }

    pub(crate) fn admit(
        &mut self,
        command: &LinkCommand,
        stopped: &AtomicBool,
    ) -> Result<u32, HostApiError> {
        self.admit_at(command, stopped, self.epoch.elapsed())
    }

    fn admit_at(
        &mut self,
        command: &LinkCommand,
        stopped: &AtomicBool,
        now: Duration,
    ) -> Result<u32, HostApiError> {
        prerequisites(command, self.root, &self.policy, stopped)?;
        // Denied queries resolve false without probing or consuming admission tokens.
        if check_url(&command.request.url, &self.policy) == Err(HostApiError::Denied) {
            return Ok(0);
        }
        let kind = match command.request.op {
            LinkOperation::CanOpenUrl => HostApiRateKind::CanOpenUrl,
            LinkOperation::OpenUrl => HostApiRateKind::OpenUrl,
        };
        let mut limiter = self
            .limiter
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        limiter.admit(kind, now, Ok(()))?;
        Ok(limiter.accepted_opens())
    }
}

pub(crate) type SharedAdmission = Arc<Mutex<Admission>>;
pub(crate) type Completion = Box<dyn FnOnce(Result<LinkResult, HostApiError>) + Send>;

pub(crate) struct Pending {
    pub(crate) command: Arc<LinkCommand>,
    pub(crate) admission: Arc<Mutex<Result<u32, HostApiError>>>,
    pub(crate) stopped: Arc<AtomicBool>,
    pub(crate) complete: Completion,
}

impl Pending {
    /// Runs the request as [`execute`] does, under the ordinal its admission gave it.
    pub(crate) fn execute(
        &self,
        root: NodeId,
        policy: &HostApiPolicy,
        adapter: impl FnOnce(&ParsedUrl<'_>, LinkOperation) -> Result<bool, HostApiError>,
    ) -> Result<LinkResult, HostApiError> {
        let ordinal = (*self
            .admission
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner))?;
        execute(&self.command, ordinal, root, policy, &self.stopped, adapter)
    }
}

fn prerequisites(
    command: &LinkCommand,
    root: NodeId,
    policy: &HostApiPolicy,
    stopped: &AtomicBool,
) -> Result<(), HostApiError> {
    if stopped.load(Ordering::Acquire) {
        return Err(HostApiError::Stopped);
    }
    command.request.validate(&[root])?;
    match check_url(&command.request.url, policy) {
        Ok(_) => Ok(()),
        Err(HostApiError::Denied) if command.request.op == LinkOperation::CanOpenUrl => Ok(()),
        Err(error) => Err(error),
    }
}

pub(crate) fn execute(
    command: &LinkCommand,
    ordinal: u32,
    root: NodeId,
    policy: &HostApiPolicy,
    stopped: &AtomicBool,
    adapter: impl FnOnce(&ParsedUrl<'_>, LinkOperation) -> Result<bool, HostApiError>,
) -> Result<LinkResult, HostApiError> {
    prerequisites(command, root, policy, stopped)?;
    let checked = match check_url(&command.request.url, policy) {
        Err(HostApiError::Denied) if command.request.op == LinkOperation::CanOpenUrl => {
            return Ok(LinkResult::CanOpen(false));
        }
        result => result?,
    };
    if command.request.op == LinkOperation::OpenUrl
        && !(1..=MAX_SESSION_URL_OPENS).contains(&ordinal)
    {
        return Err(HostApiError::RateLimited);
    }
    if stopped.load(Ordering::Acquire) {
        return Err(HostApiError::Stopped);
    }
    let accepted = adapter(&checked, command.request.op)?;
    match command.request.op {
        LinkOperation::CanOpenUrl => Ok(LinkResult::CanOpen(accepted)),
        LinkOperation::OpenUrl if accepted => Ok(LinkResult::Opened),
        LinkOperation::OpenUrl => Err(HostApiError::OpenFailed),
    }
}

#[cfg(target_os = "macos")]
fn platform_url(
    checked: &ParsedUrl<'_>,
) -> Result<objc2::rc::Retained<objc2_foundation::NSURL>, HostApiError> {
    use objc2_foundation::{NSString, NSURL};
    use tansy_core::UrlScheme;
    let url = NSURL::URLWithString(&NSString::from_str(checked.as_str()))
        .ok_or(HostApiError::InvalidArgument)?;
    // Fail closed if Foundation repairs or interprets any part differently. Dispatch
    // this same retained object, never reconstruct it from a normalized string.
    let scheme = match checked.scheme() {
        UrlScheme::Https => "https",
        UrlScheme::Http => "http",
        UrlScheme::Mailto => "mailto",
    };
    let host = url.host().map(|value| value.to_string());
    let port = url.port().map(|value| value.unsignedIntegerValue());
    if url
        .absoluteString()
        .as_deref()
        .map(ToString::to_string)
        .as_deref()
        != Some(checked.as_str())
        || !url
            .scheme()
            .is_some_and(|value| value.to_string().eq_ignore_ascii_case(scheme))
        || host
            .as_deref()
            .map(|value| value.trim_start_matches('[').trim_end_matches(']'))
            != checked.host()
        || port != checked.port().map(usize::from)
        || url.user().is_some()
        || url.password().is_some()
        || url.baseURL().is_some()
    {
        return Err(HostApiError::InvalidArgument);
    }
    Ok(url)
}

pub(crate) fn native(
    checked: &ParsedUrl<'_>,
    operation: LinkOperation,
) -> Result<bool, HostApiError> {
    // Unit and fake-platform tests must never discover handlers or launch real apps.
    #[cfg(all(target_os = "macos", not(test)))]
    {
        let url = platform_url(checked)?;
        let workspace = objc2_app_kit::NSWorkspace::sharedWorkspace();
        Ok(match operation {
            LinkOperation::CanOpenUrl => workspace.URLForApplicationToOpenURL(&url).is_some(),
            LinkOperation::OpenUrl => workspace.openURL(&url),
        })
    }
    #[cfg(any(not(target_os = "macos"), test))]
    {
        let _ = (checked, operation);
        Err(HostApiError::Unavailable)
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) type TestAdapter = fn(&ParsedUrl<'_>, LinkOperation) -> Result<bool, HostApiError>;
