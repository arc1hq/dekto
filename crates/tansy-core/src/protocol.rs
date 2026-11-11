use crate::editing::{MAX_EDIT_REVISION, Utf16Offset};
use crate::{MAX_TEXT_BYTES, NodeId, Overlay, Style, ValueError};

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
    /// Full snapshot of an editable field after a native text, selection or
    /// composition change. Delivery may skip intermediate snapshots of one node.
    ChangeText(TextChange),
}

impl EventKind {
    /// Authoritative priority mapping shared by constructors and wire encoding.
    ///
    /// `ChangeText` is discrete so that its state is committed before the handler of
    /// any later discrete event (submit, blur, press) runs.
    #[must_use]
    pub const fn priority(&self) -> Priority {
        match self {
            Self::Press
            | Self::Focus
            | Self::Blur
            | Self::KeyDown { .. }
            | Self::KeyUp { .. }
            | Self::ChangeText(_) => Priority::Discrete,
        }
    }

    /// Authoritative delivery mapping: the transport routes every event by this table
    /// and nothing else, so a kind's delivery class cannot vary per event.
    #[must_use]
    pub const fn delivery(&self) -> Delivery {
        match self {
            Self::Press | Self::Focus | Self::Blur | Self::KeyDown { .. } | Self::KeyUp { .. } => {
                Delivery::Ordered
            }
            Self::ChangeText(_) => Delivery::Latest(Channel::Text),
        }
    }

    /// UTF-8 bytes of the variable-length strings this event owns: the key name of a
    /// key event (at most `MAX_KEY_BYTES`) or the text of a `ChangeText` (at most
    /// `MAX_TEXT_BYTES`). Payload-free kinds report zero. The transport charges this
    /// against its byte budgets; fixed-size fields are covered by its per-entry overhead.
    #[must_use]
    pub fn payload_bytes(&self) -> usize {
        match self {
            Self::Press | Self::Focus | Self::Blur => 0,
            Self::KeyDown { key, .. } | Self::KeyUp { key, .. } => key.as_str().len(),
            Self::ChangeText(change) => change.text().len(),
        }
    }
}

/// How the transport carries an event. Always derived from the kind by
/// [`EventKind::delivery`], never chosen per event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Delivery {
    /// FIFO in post order, bounded; an event refused at post is never delivered.
    Ordered,
    /// Only the newest value per (node, channel) must arrive; intermediate values may be
    /// coalesced, but the newest value of a live node is never dropped.
    Latest(Channel),
}

/// A latest-value stream: each node has at most one value per channel in flight.
/// Variants are added together with the event kind that uses them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Channel {
    /// Editable text state carried by `change_text`.
    Text,
}

/// Direction-preserving selection in UTF-16 code units of the snapshot's text. A caret
/// has `anchor == head`; `head < anchor` is a backward selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextSelection {
    /// Fixed end of the selection.
    pub anchor: Utf16Offset,
    /// Active end of the selection, where the caret is drawn.
    pub head: Utf16Offset,
}

/// Ordered range in UTF-16 code units of the snapshot's text; `start == end` is empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextRange {
    /// First code unit of the range.
    pub start: Utf16Offset,
    /// One past the last code unit of the range.
    pub end: Utf16Offset,
}

/// Validated `change_text` payload. Construction guarantees that `text` has at most
/// `MAX_TEXT_BYTES` UTF-8 bytes, that `revision` is at most `MAX_EDIT_REVISION`
/// (2^53 - 1), and that every selection and composing offset is a scalar boundary no
/// greater than the text's UTF-16 length, so none splits a surrogate pair. A composing
/// range also has `start <= end`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(try_from = "TextChangeWire", into = "TextChangeWire")
)]
pub struct TextChange {
    text: String,
    revision: u64,
    selection: TextSelection,
    composing: Option<TextRange>,
}

impl TextChange {
    /// Validates a snapshot of native edit state before it can be posted or encoded.
    ///
    /// # Errors
    /// Returns `TextLength` for oversized text, `EditRevision` for a revision above
    /// `MAX_EDIT_REVISION`, `SelectionOffset` for a selection endpoint past the end of
    /// the text or inside a surrogate pair, and `ComposingRange` for a reversed composing
    /// range or one with such an endpoint.
    pub fn new(
        text: String,
        revision: u64,
        selection: TextSelection,
        composing: Option<TextRange>,
    ) -> Result<Self, ValueError> {
        if text.len() > MAX_TEXT_BYTES {
            return Err(ValueError::TextLength { bytes: text.len() });
        }
        if revision > MAX_EDIT_REVISION {
            return Err(ValueError::EditRevision {
                value: revision,
                maximum: MAX_EDIT_REVISION,
            });
        }
        for offset in [selection.anchor, selection.head] {
            if !is_scalar_boundary(&text, offset) {
                return Err(ValueError::SelectionOffset { offset: offset.0 });
            }
        }
        if let Some(range) = composing
            && (range.start > range.end
                || !is_scalar_boundary(&text, range.start)
                || !is_scalar_boundary(&text, range.end))
        {
            return Err(ValueError::ComposingRange {
                start: range.start.0,
                end: range.end.0,
            });
        }
        Ok(Self {
            text,
            revision,
            selection,
            composing,
        })
    }

    /// Complete field text, at most `MAX_TEXT_BYTES` UTF-8 bytes.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Edit-state revision of this snapshot, at most `MAX_EDIT_REVISION`. It is the
    /// field's own counter, not the tree revision.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// Selection in UTF-16 code units of [`Self::text`], on scalar boundaries.
    #[must_use]
    pub const fn selection(&self) -> TextSelection {
        self.selection
    }

    /// Marked (input-method composition) range in UTF-16 code units of
    /// [`Self::text`], or `None` when no composition is in progress.
    #[must_use]
    pub const fn composing(&self) -> Option<TextRange> {
        self.composing
    }
}

/// Whether `offset` UTF-16 code units into `text` is within the text and not inside a
/// surrogate pair. Linear in the text before the offset.
fn is_scalar_boundary(text: &str, offset: Utf16Offset) -> bool {
    let mut units = 0;
    for character in text.chars() {
        if units >= offset.0 {
            break;
        }
        units += character.len_utf16();
    }
    units == offset.0
}

/// Decodes `T` only from a map. Derived struct decoding also accepts a sequence, which
/// the TypeScript schema rejects; both decoders must give the same outcome.
#[cfg(feature = "serde")]
struct MapOnly<T>(T);

#[cfg(feature = "serde")]
impl<T: serde::Serialize> serde::Serialize for MapOnly<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

#[cfg(feature = "serde")]
impl<'de, T: serde::Deserialize<'de>> serde::Deserialize<'de> for MapOnly<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct MapVisitor<T>(std::marker::PhantomData<T>);

        impl<'de, T: serde::Deserialize<'de>> serde::de::Visitor<'de> for MapVisitor<T> {
            type Value = T;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("an object")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
                T::deserialize(serde::de::value::MapAccessDeserializer::new(map))
            }
        }

        deserializer
            .deserialize_map(MapVisitor(std::marker::PhantomData))
            .map(Self)
    }
}

/// Decodes a field that must be present but may be `null`; a derived `Option` field
/// would otherwise treat absence as `null`.
#[cfg(feature = "serde")]
fn required_nullable<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    serde::Deserialize::deserialize(deserializer)
}

#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TextSelectionWire {
    anchor: usize,
    head: usize,
}

#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TextRangeWire {
    start: usize,
    end: usize,
}

#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TextChangeWire {
    text: String,
    revision: u64,
    selection: MapOnly<TextSelectionWire>,
    #[serde(deserialize_with = "required_nullable")]
    composing: Option<MapOnly<TextRangeWire>>,
}

#[cfg(feature = "serde")]
impl From<TextChange> for TextChangeWire {
    fn from(change: TextChange) -> Self {
        Self {
            text: change.text,
            revision: change.revision,
            selection: MapOnly(TextSelectionWire {
                anchor: change.selection.anchor.0,
                head: change.selection.head.0,
            }),
            composing: change.composing.map(|range| {
                MapOnly(TextRangeWire {
                    start: range.start.0,
                    end: range.end.0,
                })
            }),
        }
    }
}

#[cfg(feature = "serde")]
impl TryFrom<TextChangeWire> for TextChange {
    type Error = ValueError;

    fn try_from(wire: TextChangeWire) -> Result<Self, Self::Error> {
        let MapOnly(selection) = wire.selection;
        Self::new(
            wire.text,
            wire.revision,
            TextSelection {
                anchor: Utf16Offset(selection.anchor),
                head: Utf16Offset(selection.head),
            },
            wire.composing.map(|MapOnly(range)| TextRange {
                start: Utf16Offset(range.start),
                end: Utf16Offset(range.end),
            }),
        )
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
            ChangeText(TextChange),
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
            Input::ChangeText(change) => Self::ChangeText(change),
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
