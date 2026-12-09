//! Hardened file access that dekto-assets, dekto-updates, dekto-storage and the runner
//! share, so each security- or durability-critical primitive exists once.
//!
//! Every primitive is for a directory whose own location is trusted (it came from native
//! code) but whose contents are not: another program, a crash or a disk fault can leave any
//! entry there. So entries are opened relative to a directory handle, a symlink is never
//! followed, a FIFO never blocks an open, and a read never takes more than one byte past
//! its caller's limit. Each primitive reports the failures its callers tell apart today and
//! keeps the operating system's error wherever there is one, so a caller decides how to
//! name it.
//!
//! - [`open_confined`] and [`open_directory_at`]: confined opens, one path segment at a time;
//!   [`open_directory`]: a trusted directory path, never following its last component.
//! - [`try_lock`]: a store's exclusive advisory lock, released on drop.
//! - [`open_regular_at`], [`open_regular`] and [`create_new_at`]: single entries.
//! - [`read_capped`] and [`read_within`]: bounded reads.
//! - [`replace_at`]: replacing one file's whole content atomically, through a temporary
//!   sibling renamed over it.
//! - [`remove_if_present`], [`list`] and [`remove_entry`]: removal that never leaves the
//!   directory; [`list_first`]: a listing that holds a bounded number of entries.
//!
//! The primitives that open, replace or remove entries are Unix-only, as their callers'
//! confined paths are; elsewhere only the bounded reads exist and each caller keeps its own
//! unsupported-platform error.
//!
//! This crate depends on std, rustix and thiserror only. It must never depend on another
//! dekto crate, a UI crate (GPUI), the JS engine (rquickjs) or an HTTP or TLS crate:
//! `pnpm check:repo` enforces that on its manifest.

#[cfg(unix)]
mod confined;
#[cfg(unix)]
mod lock;
mod read;
#[cfg(unix)]
mod regular;
#[cfg(unix)]
mod remove;
#[cfg(unix)]
mod replace;

#[cfg(any(test, feature = "test-support"))]
pub mod testing;

#[cfg(test)]
mod test_support;

#[cfg(unix)]
pub use confined::{ConfinedError, Segment, open_confined, open_directory, open_directory_at};
#[cfg(unix)]
pub use lock::{LockError, StoreLock, try_lock};
pub use read::{ReadWithinError, read_capped, read_within};
#[cfg(unix)]
pub use regular::{
    Access, OpenRegularError, Regular, create_new_at, open_regular, open_regular_at,
};
#[cfg(unix)]
pub use remove::{Directories, Entry, Listing, list, list_first, remove_entry, remove_if_present};
#[cfg(unix)]
pub use replace::{ReplaceError, replace_at};
