//! Owned engine-independent protocol, validated values and transactional retained tree.
mod accessibility;

mod alert;

mod environment;

mod host_api;

mod locale;

pub use environment::*;

pub use locale::*;

pub use host_api::*;

mod menu_bar;

pub use menu_bar::*;

mod node_hash;

pub use node_hash::{NodeIdHasher, NodeIdState, NodeMap, NodeSet};

pub use alert::*;

pub mod editing;

mod error;

mod protocol;

mod style;

/// Native slider declarations and live state.
pub mod slider;

pub mod civil;

/// Arrows-only numeric leaf declarations.
pub mod stepper;

mod scroll;

pub use scroll::*;

mod tree;

mod values;

mod list;

mod multiline;

mod outline;

pub use outline::*;

mod chevron;

pub use chevron::*;

mod split;

pub use split::*;

mod table;

pub use table::{MAX_TABLE_COLUMN, Table, TableCell};

pub use multiline::*;

pub use list::*;

pub use accessibility::*;

pub use error::*;

pub use protocol::*;

pub use style::*;

pub use civil::*;

pub use slider::{SliderPatch, SliderProps, SliderState, ValueChange};
pub use stepper::{
    DateMode, StepperAdjust, StepperAdjustError, StepperDirection, StepperPatch, StepperProps,
    StepperState,
};

pub use tree::*;

pub use values::*;

/// Wire version required at startup and on every commit.
pub const PROTOCOL_VERSION: u32 = 52;

/// Largest integer exactly representable by JavaScript numbers.
pub const MAX_ID: u64 = 9_007_199_254_740_991;

/// First JS allocation; lower IDs are reserved for native roots.
pub const FIRST_NODE_ID: u64 = 65_536;

/// Maximum UTF-8 byte length of an owned native key name.
pub const MAX_KEY_BYTES: usize = 32;
