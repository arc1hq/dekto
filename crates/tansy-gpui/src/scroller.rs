//! Main-thread reads of the system scroller style, outside layout and paint.

/// Reads whether the system shows overlay scrollers, which hide at rest.
pub(crate) struct Preference {
    read: Box<dyn Fn() -> Option<bool>>,
}

impl Preference {
    /// A reader returning `Some(true)` for overlay scrollers, `Some(false)` for legacy
    /// ones and `None` when the platform reports no style.
    pub(crate) fn new(read: impl Fn() -> Option<bool> + 'static) -> Self {
        Self {
            read: Box::new(read),
        }
    }

    /// `NSScroller.preferredScrollerStyle` on macOS: overlay unless System Settings
    /// shows scroll bars "Always", or "Automatically" with a mouse attached. Other
    /// platforms report nothing.
    pub(crate) fn platform() -> Self {
        #[cfg(target_os = "macos")]
        {
            Self::new(|| {
                // Callers read only on GPUI's main thread (activation and startup).
                let marker = objc2::MainThreadMarker::new()?;
                Some(
                    objc2_app_kit::NSScroller::preferredScrollerStyle(marker)
                        == objc2_app_kit::NSScrollerStyle::Overlay,
                )
            })
        }
        #[cfg(not(target_os = "macos"))]
        {
            Self::new(|| None)
        }
    }

    /// The current style: `Some(true)` for overlay.
    pub(crate) fn overlay(&self) -> Option<bool> {
        (self.read)()
    }
}
