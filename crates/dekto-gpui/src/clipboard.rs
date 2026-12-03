//! Bounded explicit writes; reads never enter the platform pending the H7 gate.

use dekto_core::{
    ClipboardCommand, ClipboardOperation, ClipboardResult, HostApiError, HostApiPolicy,
    HostApiRateKind, HostApiRateLimiter, NodeId,
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

pub(crate) type Completion = Box<dyn FnOnce(Result<ClipboardResult, HostApiError>) + Send>;

pub(crate) struct Pending {
    pub(crate) command: ClipboardCommand,
    pub(crate) stopped: Arc<AtomicBool>,
    pub(crate) complete: Completion,
}

pub(crate) struct Controller {
    pub(crate) policy: HostApiPolicy,
    epoch: Instant,
    pub(crate) limiter: Arc<Mutex<HostApiRateLimiter>>,
}

impl Default for Controller {
    fn default() -> Self {
        Self::new(
            HostApiPolicy::default(),
            Arc::new(Mutex::new(HostApiRateLimiter::new(Duration::ZERO))),
        )
    }
}

impl Controller {
    /// A controller under `policy` whose requests `limiter` admits.
    pub(crate) fn new(policy: HostApiPolicy, limiter: Arc<Mutex<HostApiRateLimiter>>) -> Self {
        Self {
            policy,
            epoch: Instant::now(),
            limiter,
        }
    }

    pub(crate) fn execute(
        &mut self,
        command: ClipboardCommand,
        root: NodeId,
        stopped: &AtomicBool,
        write: impl FnOnce(String) -> Result<(), HostApiError>,
    ) -> Result<ClipboardResult, HostApiError> {
        self.execute_at(command, root, stopped, self.epoch.elapsed(), write)
    }

    fn execute_at(
        &mut self,
        command: ClipboardCommand,
        root: NodeId,
        stopped: &AtomicBool,
        now: Duration,
        write: impl FnOnce(String) -> Result<(), HostApiError>,
    ) -> Result<ClipboardResult, HostApiError> {
        if stopped.load(Ordering::Acquire) {
            return Err(HostApiError::Stopped);
        }
        command.request.validate(&[root])?;
        let permitted = match command.request.operation {
            ClipboardOperation::GetString => self.policy.read_clipboard,
            ClipboardOperation::SetString { .. } => self.policy.write_clipboard,
        };
        if !permitted {
            return Err(HostApiError::PermissionDenied);
        }
        self.limiter
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .admit(HostApiRateKind::Clipboard, now, Ok(()))?;
        match command.request.operation {
            ClipboardOperation::GetString => Err(HostApiError::Unavailable),
            ClipboardOperation::SetString { text } => {
                // Recheck native authority immediately before starting an OS effect.
                if stopped.load(Ordering::Acquire) {
                    return Err(HostApiError::Stopped);
                }
                write(text)?;
                Ok(ClipboardResult::Written)
            }
        }
    }
}

pub(crate) fn write(text: String, cx: &gpui::App) -> Result<(), HostApiError> {
    if !cfg!(target_os = "macos") {
        return Err(HostApiError::Unavailable);
    }
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
    Ok(())
}

#[cfg(test)]
mod tests;
