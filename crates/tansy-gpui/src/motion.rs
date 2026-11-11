//! Main-thread motion preference reads, outside layout and paint.
use gpui::App;

pub(crate) struct Preference {
    read: Box<dyn Fn() -> Option<bool>>,
}

impl Preference {
    pub(crate) fn new(read: impl Fn() -> Option<bool> + 'static) -> Self {
        Self {
            read: Box::new(read),
        }
    }

    pub(crate) fn platform() -> Self {
        #[cfg(target_os = "macos")]
        {
            // These bindings are safe at objc2-app-kit 0.3.2; no thread marker is
            // required. Callers still read only on GPUI's main thread.
            Self::new(|| {
                Some(
                    objc2_app_kit::NSWorkspace::sharedWorkspace()
                        .accessibilityDisplayShouldReduceMotion(),
                )
            })
        }
        #[cfg(not(target_os = "macos"))]
        {
            Self::new(|| None)
        }
    }

    pub(crate) fn refresh(&self, cx: &mut App) {
        if let Some(reduce_motion) = (self.read)() {
            cx.set_reduce_motion(reduce_motion);
        }
    }
}
