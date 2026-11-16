//! Owned environment data; independent of tree revisions and platform engines.

use crate::{Locale, LocaleError, MAX_ID, MAX_MAGNITUDE, NodeId};
use std::sync::Arc;

/// Effective sole-window appearance; unknown is represented by `None` on snapshots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum ColorScheme {
    /// Effective light appearance.
    Light,
    /// Effective dark appearance.
    Dark,
}

/// Logical content size, device scale and fixed v31 font scale.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct WindowDimensions {
    /// Logical content width, finite in 0..=2^24.
    pub width: f64,
    /// Logical content height, finite in 0..=2^24.
    pub height: f64,
    /// Device scale, finite in (0,16].
    pub scale: f64,
    /// Exactly one in v31; not device scale.
    pub font_scale: f64,
}

/// Native titlebar style fixed when the window opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum TitlebarStyle {
    /// Ordinary system titlebar outside the content viewport.
    #[default]
    Standard,
    /// Content extends beneath the native window controls.
    Transparent,
}

/// Native titlebar metrics in finite logical points, each in 0..=2^24.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct Titlebar {
    /// Style selected at native launch.
    pub style: TitlebarStyle,
    /// Reserved bar height, including while in full screen.
    pub height: f64,
    /// Leading space occupied by native window controls.
    pub leading: f64,
}

/// Latest owned snapshot; null color is the only nullable environment field. Decodes
/// from an object only, with object `window`, `titlebar` and `locale` fields.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(from = "crate::protocol::MapOnly<SnapshotWire>")
)]
pub struct EnvironmentSnapshot {
    /// Sole registered startup root.
    pub root: NodeId,
    /// Session monotonic safe integer, independent of tree revision.
    pub revision: u64,
    /// Effective window appearance, unknown only when the backend cannot identify it.
    pub color_scheme: Option<ColorScheme>,
    /// Logical viewport and scale.
    pub window: WindowDimensions,
    /// Native titlebar style and logical metrics.
    pub titlebar: Titlebar,
    /// Locale data for date formatting. Shared, so cloning a snapshot never copies
    /// the names, and comparing two clones of one capture is a pointer comparison.
    #[cfg_attr(feature = "serde", serde(serialize_with = "serialize_locale"))]
    pub locale: Arc<Locale>,
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SnapshotWire {
    root: NodeId,
    revision: u64,
    #[serde(deserialize_with = "required_color_scheme")]
    color_scheme: Option<ColorScheme>,
    #[serde(deserialize_with = "crate::protocol::map_only")]
    window: WindowDimensions,
    #[serde(deserialize_with = "crate::protocol::map_only")]
    titlebar: Titlebar,
    #[serde(deserialize_with = "crate::protocol::map_only")]
    locale: Locale,
}

#[cfg(feature = "serde")]
impl From<crate::protocol::MapOnly<SnapshotWire>> for EnvironmentSnapshot {
    fn from(crate::protocol::MapOnly(wire): crate::protocol::MapOnly<SnapshotWire>) -> Self {
        Self {
            root: wire.root,
            revision: wire.revision,
            color_scheme: wire.color_scheme,
            window: wire.window,
            titlebar: wire.titlebar,
            locale: Arc::new(wire.locale),
        }
    }
}

// The workspace serde has no `rc` feature; the shared value encodes as itself.
#[cfg(feature = "serde")]
fn serialize_locale<S: serde::Serializer>(
    locale: &Arc<Locale>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serde::Serialize::serialize(&**locale, serializer)
}

// A missing field differs from an explicit null service value.
#[cfg(feature = "serde")]
fn required_color_scheme<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<ColorScheme>, D::Error> {
    serde::Deserialize::deserialize(deserializer)
}

/// Invalid snapshot diagnostics never contain user text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EnvironmentError {
    /// Environment requires exactly one matching native root.
    #[error("environment requires the sole native startup root")]
    Root,
    /// Revisions cannot exceed JavaScript's safe integer range.
    #[error("environment revision exhausted or invalid")]
    Revision,
    /// Invalid logical dimensions, scale or font scale.
    #[error("invalid environment window dimensions")]
    Window,
    /// Invalid logical titlebar metrics.
    #[error("invalid environment titlebar metrics")]
    Titlebar,
    /// Locale data outside its v45 bounds or grammar. Native capture also reports a
    /// field it replaced with a fallback this way, without failing the snapshot.
    #[error("invalid environment locale: {0}")]
    Locale(LocaleError),
}

impl EnvironmentSnapshot {
    /// Validates all numeric bounds and sole-root ownership without platform work.
    ///
    /// # Errors
    /// Returns the violated environment constraint.
    pub fn validate(&self, roots: &[NodeId]) -> Result<(), EnvironmentError> {
        if roots != [self.root] || self.root.get() >= crate::FIRST_NODE_ID {
            return Err(EnvironmentError::Root);
        }
        if self.revision > MAX_ID {
            return Err(EnvironmentError::Revision);
        }
        if [self.titlebar.height, self.titlebar.leading]
            .iter()
            .any(|value| !value.is_finite() || !(0.0..=MAX_MAGNITUDE).contains(value))
        {
            return Err(EnvironmentError::Titlebar);
        }
        self.locale.validate().map_err(EnvironmentError::Locale)?;
        let window = self.window;
        if !window.width.is_finite()
            || !(0.0..=MAX_MAGNITUDE).contains(&window.width)
            || !window.height.is_finite()
            || !(0.0..=MAX_MAGNITUDE).contains(&window.height)
            || !window.scale.is_finite()
            || window.scale <= 0.0
            || window.scale > 16.0
            || window.font_scale.to_bits() != 1.0_f64.to_bits()
        {
            return Err(EnvironmentError::Window);
        }
        Ok(())
    }

    /// Advances the environment revision without wrapping.
    ///
    /// # Errors
    /// Returns `Revision` at or above the safe-integer limit.
    pub fn next_revision(&self) -> Result<u64, EnvironmentError> {
        if self.revision >= MAX_ID {
            return Err(EnvironmentError::Revision);
        }
        Ok(self.revision + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(clippy::unwrap_used)]
    // Constant native root zero is valid.
    fn sample() -> EnvironmentSnapshot {
        EnvironmentSnapshot {
            root: NodeId::new(0).unwrap(),
            revision: 0,
            color_scheme: None,
            titlebar: Titlebar::default(),
            locale: Arc::new(Locale::en_us()),
            window: WindowDimensions {
                width: 0.0,
                height: MAX_MAGNITUDE,
                scale: 16.0,
                font_scale: 1.0,
            },
        }
    }

    #[test]
    #[allow(clippy::unwrap_used)]
    // Constant native root one is valid.
    fn numeric_bounds_and_revision_exhaustion() {
        let mut snapshot = sample();
        assert_eq!(snapshot.validate(&[snapshot.root]), Ok(()));
        assert_eq!(snapshot.validate(&[]), Err(EnvironmentError::Root));
        assert_eq!(
            snapshot.validate(&[NodeId::new(1).unwrap()]),
            Err(EnvironmentError::Root)
        );
        snapshot.revision = MAX_ID;
        assert_eq!(snapshot.validate(&[snapshot.root]), Ok(()));
        assert_eq!(snapshot.next_revision(), Err(EnvironmentError::Revision));
        snapshot.revision += 1;
        assert_eq!(
            snapshot.validate(&[snapshot.root]),
            Err(EnvironmentError::Revision)
        );
        snapshot.revision = 0;
        assert_eq!(snapshot.next_revision(), Ok(1));
        for invalid in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            -1.0,
            MAX_MAGNITUDE + 1.0,
        ] {
            snapshot = sample();
            snapshot.window.width = invalid;
            assert_eq!(
                snapshot.validate(&[snapshot.root]),
                Err(EnvironmentError::Window)
            );
            snapshot = sample();
            snapshot.window.height = invalid;
            assert_eq!(
                snapshot.validate(&[snapshot.root]),
                Err(EnvironmentError::Window)
            );
        }
        for invalid in [f64::NAN, f64::INFINITY, -1.0, 0.0, 16.0001] {
            snapshot = sample();
            snapshot.window.scale = invalid;
            assert_eq!(
                snapshot.validate(&[snapshot.root]),
                Err(EnvironmentError::Window)
            );
        }
        for invalid in [f64::NAN, f64::INFINITY, 0.0, 2.0] {
            snapshot = sample();
            snapshot.window.font_scale = invalid;
            assert_eq!(
                snapshot.validate(&[snapshot.root]),
                Err(EnvironmentError::Window)
            );
        }
        snapshot = sample();
        snapshot.locale = Arc::new(Locale {
            first_weekday: 0,
            ..Locale::en_us()
        });
        assert_eq!(
            snapshot.validate(&[snapshot.root]),
            Err(EnvironmentError::Locale(LocaleError::FirstWeekday))
        );
    }
}
