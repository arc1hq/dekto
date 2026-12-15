//! Owned engine-independent protocol, validated values and transactional retained tree.
// First, so `wire_enum!` is in textual scope for every module below.
#[macro_use]
mod wire_enum;

pub mod civil;

pub mod editing;

pub mod files;

pub mod http;

/// Native slider declarations and live state.
pub mod slider;

pub mod socket;

/// Arrows-only numeric leaf declarations.
pub mod stepper;

mod accessibility;

mod alert;

mod chevron;

mod environment;

mod error;

mod focus_request;

mod font_family;

mod host_api;

mod list;

mod locale;

mod menu_bar;

mod multiline;

mod node_hash;

mod outline;

mod protocol;

mod scroll;

mod split;

mod status_item;

mod style;

mod table;

mod toolbar;

mod tree;

mod values;

mod window;

// The integration tests' fixture loader. Gated here because dekto-js, which compiles the
// same file, has no `serde` feature.
#[cfg(all(test, feature = "serde"))]
#[path = "../tests/integration/support/fixture.rs"]
mod fixture;

pub use accessibility::*;

pub use alert::*;

pub use chevron::*;

pub use civil::*;

pub use environment::*;

pub use error::*;

pub use focus_request::*;

pub use font_family::*;

pub use host_api::*;

pub use list::*;

pub use locale::*;

pub use menu_bar::*;

pub use multiline::*;

pub use node_hash::{NodeIdHasher, NodeIdState, NodeMap, NodeSet};

pub use outline::*;

pub use protocol::*;

pub use scroll::*;

pub use slider::{SliderPatch, SliderProps, SliderState, ValueChange};

pub use split::*;

pub use status_item::*;

pub use stepper::{
    DateMode, StepperAdjust, StepperAdjustError, StepperDirection, StepperPatch, StepperProps,
    StepperState,
};

pub use style::*;

pub use table::{MAX_TABLE_COLUMN, Table, TableCell};

pub use toolbar::{
    MAX_TOOLBAR_CHILDREN, MAX_TOOLBAR_OVERFLOW_ITEMS, Toolbar, ToolbarOverflow, ToolbarPriority,
};

pub use tree::*;

pub use values::*;

pub use window::*;

pub use wire_enum::WireEnum;

/// Wire version required at startup and on every commit.
pub const PROTOCOL_VERSION: u32 = 69;

/// Largest integer exactly representable by JavaScript numbers.
pub const MAX_ID: u64 = 9_007_199_254_740_991;

/// First JS allocation; lower IDs are reserved for native roots.
pub const FIRST_NODE_ID: u64 = 65_536;

/// Maximum UTF-8 byte length of an owned native key name.
pub const MAX_KEY_BYTES: usize = 32;
