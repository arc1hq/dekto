use crate::{NodeId, Overlay, Style};

/// Three-way property update; absence defaults to Keep.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum Patch<T> {
    /// Leave the current value unchanged.
    #[default]
    Keep,
    /// Restore its default.
    Reset,
    /// Replace with this complete value.
    Set(T),
}

/// Axes along which a `View` scrolls its content. The scroll offset itself is native
/// state owned by the renderer, never a prop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum Scroll {
    /// Not a scroll container.
    #[default]
    None,
    /// Scrolls along the vertical axis only.
    Vertical,
    /// Scrolls along the horizontal axis only.
    Horizontal,
    /// Scrolls along both axes.
    Both,
}

impl Scroll {
    /// Whether content can move horizontally.
    #[must_use]
    pub const fn horizontal(self) -> bool {
        matches!(self, Self::Horizontal | Self::Both)
    }

    /// Whether content can move vertically.
    #[must_use]
    pub const fn vertical(self) -> bool {
        matches!(self, Self::Vertical | Self::Both)
    }
}

/// Initial view or paragraph properties. Raw text has no properties.
///
/// The effective style is `style`, then `focus_style` while focus-visible, then
/// `hover_style` while hovered, then `pressed_style` while pressed. Each field
/// overrides the one before; the renderer evaluates these states without JS.
///
/// `scroll` is valid on `View` only. A `Text` carrying anything but `Scroll::None` is
/// rejected: by decoders, whose Text shape has no `scroll` field, and by `Tree::apply`
/// with a `kind` error for batches built in Rust.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct Props {
    /// Declarative style overrides.
    #[cfg_attr(feature = "serde", serde(default))]
    pub style: Style,
    /// Fields applied over `style` while the pointer is over this node or a descendant.
    /// Omitted from serialized output when empty.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Overlay::is_empty")
    )]
    pub hover_style: Overlay,
    /// Fields applied over `style` while the node is focus-visible.
    /// Omitted from serialized output when empty.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Overlay::is_empty")
    )]
    pub focus_style: Overlay,
    /// Fields applied over `style` and `hover_style` while a primary press that began on
    /// this node, or on a pressable descendant, is held. Omitted when empty.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Overlay::is_empty")
    )]
    pub pressed_style: Overlay,
    /// Whether native press events should be delivered.
    #[cfg_attr(feature = "serde", serde(default))]
    pub press: bool,
    /// Whether this node participates in native focus navigation.
    #[cfg_attr(feature = "serde", serde(default))]
    pub focusable: bool,
    /// Hide this node and its subtree from layout, paint and input.
    #[cfg_attr(feature = "serde", serde(default))]
    pub hidden: bool,
    /// Scroll axes of a `View`; always `Scroll::None` on `Text`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub scroll: Scroll,
    /// Fixed-extent native list configuration, valid only on View.
    /// Stored out of line so nodes without a list pay only one pointer of storage.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "decode_list"
        )
    )]
    pub list: Option<Box<ListConfig>>,
}

// These records travel through every mount, including non-list trees. Keep cold list
// data out of line: larger inline records measurably regress first-mount throughput.
const _: () = assert!(size_of::<Props>() <= 384);
const _: () = assert!(size_of::<Op>() <= 424);

/// Patch style as a whole; callers merge individual style fields in JS.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct PropsPatch {
    /// Keep, reset or replace the complete style.
    #[cfg_attr(feature = "serde", serde(default))]
    pub style: Patch<Style>,
    /// Keep, reset or replace the complete hover overlay.
    #[cfg_attr(feature = "serde", serde(default))]
    pub hover_style: Patch<Overlay>,
    /// Keep, reset or replace the complete focus overlay.
    #[cfg_attr(feature = "serde", serde(default))]
    pub focus_style: Patch<Overlay>,
    /// Keep, reset or replace the complete pressed overlay.
    #[cfg_attr(feature = "serde", serde(default))]
    pub pressed_style: Patch<Overlay>,
    /// Keep, reset or replace press interest.
    #[cfg_attr(feature = "serde", serde(default))]
    pub press: Patch<bool>,
    /// Keep, reset or replace focus eligibility.
    #[cfg_attr(feature = "serde", serde(default))]
    pub focusable: Patch<bool>,
    /// Hide this node and its subtree from layout, paint and input.
    #[cfg_attr(feature = "serde", serde(default))]
    pub hidden: Patch<bool>,
    /// Keep, reset or replace scroll axes. Anything but `Keep` on a `Text` target is
    /// rejected by `Tree::apply` with a `kind` error.
    #[cfg_attr(feature = "serde", serde(default))]
    pub scroll: Patch<Scroll>,
    /// Keep, reset or replace the View-only list configuration.
    /// Replacement data is stored out of line to keep non-list operations compact.
    #[cfg_attr(feature = "serde", serde(default))]
    pub list: Patch<Box<ListConfig>>,
}

/// A created node'value content; roots can only be registered by native code.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum Kind {
    /// Container of views and paragraphs.
    View(Props),
    /// Paragraph containing raw text and nested paragraphs/spans. Its wire shape has no
    /// `scroll` field, so decoding one is an unknown-field error.
    #[cfg_attr(
        feature = "serde",
        serde(
            serialize_with = "text_props::serialize",
            deserialize_with = "text_props::deserialize"
        )
    )]
    Text(Props),
    /// React text instance, containing no children.
    Raw(String),
}

/// Sequential operation; structural moves require removal first.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)
)]
pub enum Op {
    /// Allocate a detached node with initial content.
    Create {
        /// Fresh increasing JS ID.
        id: NodeId,
        /// Node content.
        kind: Kind,
    },
    /// Patch a view or paragraph'value properties.
    Patch {
        /// Existing non-root target.
        id: NodeId,
        /// Property changes.
        props: PropsPatch,
    },
    /// Replace raw text content.
    Text {
        /// Raw target.
        id: NodeId,
        /// Replacement text.
        text: String,
    },
    /// Attach a detached child at the end.
    Append {
        /// Existing root or node.
        parent: NodeId,
        /// Detached node.
        child: NodeId,
    },
    /// Attach a detached child before a direct child.
    Insert {
        /// Existing root or node.
        parent: NodeId,
        /// Detached node.
        child: NodeId,
        /// Direct child used as insertion anchor.
        before: NodeId,
    },
    /// Detach a direct child without destroying it.
    Remove {
        /// Current parent.
        parent: NodeId,
        /// Direct child.
        child: NodeId,
    },
    /// Destroy a detached subtree iteratively, retiring every ID.
    Destroy {
        /// Detached non-root subtree root.
        id: NodeId,
    },
}

/// All host mutations of one React commit, applied atomically. A commit that mutates
/// nothing sends no batch; an empty batch is legal and still advances the revision.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct Batch {
    /// Must equal `PROTOCOL_VERSION`.
    pub version: u32,
    /// Operations evaluated in order.
    pub ops: Vec<Op>,
}

/// Wire shape of `Text` props: `Props` without `scroll`.
#[cfg(feature = "serde")]
mod text_props {
    use super::{Props, Scroll};
    use crate::{Overlay, Style};

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct TextProps {
        #[serde(default)]
        style: Style,
        #[serde(default)]
        hover_style: Overlay,
        #[serde(default)]
        focus_style: Overlay,
        #[serde(default)]
        pressed_style: Overlay,
        #[serde(default)]
        press: bool,
        #[serde(default)]
        focusable: bool,
        #[serde(default)]
        hidden: bool,
    }

    #[derive(serde::Serialize)]
    struct TextPropsRef<'a> {
        style: &'a Style,
        #[serde(skip_serializing_if = "empty")]
        hover_style: &'a Overlay,
        #[serde(skip_serializing_if = "empty")]
        focus_style: &'a Overlay,
        #[serde(skip_serializing_if = "empty")]
        pressed_style: &'a Overlay,
        press: bool,
        focusable: bool,
        hidden: bool,
    }

    // serde passes a reference to the borrowed field.
    #[allow(clippy::trivially_copy_pass_by_ref)]
    fn empty(overlay: &&Overlay) -> bool {
        overlay.is_empty()
    }

    pub(super) fn serialize<S: serde::Serializer>(
        props: &Props,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        if props.scroll != Scroll::None || props.list.is_some() {
            return Err(serde::ser::Error::custom("text has no scroll or list prop"));
        }
        serde::Serialize::serialize(
            &TextPropsRef {
                style: &props.style,
                hover_style: &props.hover_style,
                focus_style: &props.focus_style,
                pressed_style: &props.pressed_style,
                press: props.press,
                focusable: props.focusable,
                hidden: props.hidden,
            },
            serializer,
        )
    }

    pub(super) fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Props, D::Error> {
        let TextProps {
            style,
            hover_style,
            focus_style,
            pressed_style,
            press,
            focusable,
            hidden,
        } = serde::Deserialize::deserialize(deserializer)?;
        Ok(Props {
            style,
            hover_style,
            focus_style,
            pressed_style,
            press,
            focusable,
            hidden,
            scroll: Scroll::None,
            list: None,
        })
    }
}

/// Native startup data, supplied before executing app code.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct Startup {
    /// Contract version; the receiver must reject mismatches.
    pub version: u32,
    /// Native window roots already registered in the tree.
    pub roots: Vec<NodeId>,
}

/// JS acknowledgement; native checks the version before accepting commits.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct Acknowledgement {
    /// Version understood by JS.
    pub version: u32,
}

/// Event classes mapped by JS to reconciler priorities.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum Priority {
    /// Synchronous user activation.
    Discrete,
    /// Continuous input such as pointer movement.
    Continuous,
    /// Ordinary asynchronous updates.
    Default,
}

/// Exact modifier state carried with native key events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
// Each physical modifier is independent; the exact wire shape requires five booleans.
#[allow(clippy::struct_excessive_bools)]
pub struct Modifiers {
    /// Control key state.
    pub control: bool,
    /// Alt key state.
    pub alt: bool,
    /// Shift key state.
    pub shift: bool,
    /// Platform command key state.
    pub platform: bool,
    /// Function key state.
    pub function: bool,
}

/// Native input with owned, validated payload data.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(
    feature = "serde",
    serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)
)]
pub enum EventKind {
    /// Pointer or keyboard activation of an interested target.
    Press,
    /// Target gained focus.
    Focus,
    /// Target lost focus.
    Blur,
    /// Key pressed while the target was focused.
    KeyDown {
        /// Bounded native key name.
        key: crate::Key,
        /// Modifier snapshot.
        modifiers: Modifiers,
        /// Whether this is an auto-repeat.
        repeat: bool,
    },
    /// Key released while the target was focused.
    KeyUp {
        /// Bounded native key name.
        key: crate::Key,
        /// Modifier snapshot.
        modifiers: Modifiers,
    },
}

impl EventKind {
    /// Authoritative priority mapping shared by constructors and wire encoding.
    #[must_use]
    pub const fn priority(&self) -> Priority {
        match self {
            Self::Press | Self::Focus | Self::Blur | Self::KeyDown { .. } | Self::KeyUp { .. } => {
                Priority::Discrete
            }
        }
    }
}

/// Owned native event. Priority is derived, never independently mutable.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "EventWire", into = "EventWire"))]
pub struct Event {
    /// Live target at production time; JS discards stale events.
    pub node: NodeId,
    /// Activation kind, which determines the wire priority.
    pub kind: EventKind,
}

#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
struct EventWire {
    node: NodeId,
    #[serde(flatten)]
    kind: EventKind,
    priority: Priority,
}

#[cfg(feature = "serde")]
impl From<Event> for EventWire {
    fn from(error: Event) -> Self {
        Self {
            node: error.node,
            priority: error.kind.priority(),
            kind: error.kind,
        }
    }
}

#[cfg(feature = "serde")]
impl TryFrom<EventWire> for Event {
    type Error = crate::ValueError;
    fn try_from(error: EventWire) -> Result<Self, Self::Error> {
        if error.priority != error.kind.priority() {
            return Err(crate::ValueError::EventPriority);
        }
        Ok(Self {
            node: error.node,
            kind: error.kind,
        })
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for EventKind {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Empty struct variants reject surplus payload fields, unlike serde unit variants.
        #[derive(serde::Deserialize)]
        #[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
        enum Input {
            Press {},
            Focus {},
            Blur {},
            KeyDown {
                key: crate::Key,
                modifiers: Modifiers,
                repeat: bool,
            },
            KeyUp {
                key: crate::Key,
                modifiers: Modifiers,
            },
        }
        Ok(match Input::deserialize(deserializer)? {
            Input::Press {} => Self::Press,
            Input::Focus {} => Self::Focus,
            Input::Blur {} => Self::Blur,
            Input::KeyDown {
                key,
                modifiers,
                repeat,
            } => Self::KeyDown {
                key,
                modifiers,
                repeat,
            },
            Input::KeyUp { key, modifiers } => Self::KeyUp { key, modifiers },
        })
    }
}

/// Main axis of a fixed-extent list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum ListAxis {
    /// Rows advance downwards.
    Vertical,
    /// Rows advance rightwards.
    Horizontal,
}

/// Validated fixed-extent list declaration; offsets remain native state.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct ListConfig {
    /// Axis along which rows advance and scroll.
    pub axis: ListAxis,
    /// Exact main-axis row size, strictly positive and at most 2^24 points.
    pub item_extent: crate::ItemExtent,
    /// Window extension on either side; absent means one viewport length.
    #[cfg_attr(
        feature = "serde",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "decode_overscan"
        )
    )]
    pub overscan: Option<crate::Overscan>,
}

#[cfg(feature = "serde")]
fn decode_list<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Box<ListConfig>>, D::Error> {
    serde::Deserialize::deserialize(deserializer).map(Some)
}

#[cfg(feature = "serde")]
fn decode_overscan<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<crate::Overscan>, D::Error> {
    serde::Deserialize::deserialize(deserializer).map(Some)
}
