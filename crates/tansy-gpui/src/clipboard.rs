//! Bounded explicit writes; reads never enter the platform pending the H7 gate.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tansy_core::{
    ClipboardCommand, ClipboardOperation, ClipboardResult, HOST_API_QUERY_BURST,
    HOST_API_QUERY_RATE, HostApiError, HostApiPolicy, NodeId,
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
    last: Duration,
    credit: u128,
}

impl Default for Controller {
    fn default() -> Self {
        Self {
            policy: HostApiPolicy::default(),
            epoch: Instant::now(),
            last: Duration::ZERO,
            credit: u128::from(HOST_API_QUERY_BURST) * 1_000_000_000,
        }
    }
}

impl Controller {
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
        self.credit = self
            .credit
            .saturating_add(
                now.saturating_sub(self.last)
                    .as_nanos()
                    .saturating_mul(u128::from(HOST_API_QUERY_RATE)),
            )
            .min(u128::from(HOST_API_QUERY_BURST) * 1_000_000_000);
        self.last = self.last.max(now);
        if self.credit < 1_000_000_000 {
            return Err(HostApiError::RateLimited);
        }
        self.credit -= 1_000_000_000;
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
