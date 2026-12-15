//! Serde mirror of the `protocol` wire shapes, compiled only with the `serde` feature: the
//! Rust test DSL and the oracle the production decoder is diffed against. It also holds the
//! helpers every other `wire` module uses: [`MapOnly`], [`map_only`], [`map_only_patch`],
//! [`present`] and [`required_nullable`].
use super::{
    Acknowledgement, ActivityIndicatorProps, Batch, Combobox, DragDropError, Drop, DropFiles,
    DroppedFile, DroppedFileHandle, Event, EventKind, FocusGroup, ImageDimension, ImageErrorCode,
    ImageProps, ImageRequestId, InputStateRequest, Kind, Layer, LayerAnimation, LayoutChange,
    ListAxis, ListConfig, ListExtent, MAX_IMAGE_DATA_BYTES, MAX_IMAGE_PATH_BYTES, ModalLayer,
    Modifiers, Op, Patch, PopoverInitialFocus, PopoverLayer, Priority, Props, Reorder,
    ReorderInput, SheetLayer, SliderValueRequest, Startup, StepperValueRequest, TextChange,
    TextInputProps, TextRange, TextSelection, WindowPoint, submitted_metadata_entries,
};
use crate::editing::Utf16Offset;
use crate::{NodeId, ValueError};

pub(super) mod focus_group;

/// Wire shape of `Text` props: `Props` without `scroll`.
pub(super) mod text_props;

pub(super) mod props_patch;

pub(super) mod input_props;

pub(super) mod image_props;

pub(super) mod indicator_props;

pub(super) fn decode_focus_group<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<FocusGroup>, D::Error> {
    serde::Deserialize::deserialize(deserializer).map(Some)
}

impl<'de> serde::Deserialize<'de> for Drop {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            #[serde(deserialize_with = "decode_true")]
            files: bool,
        }
        let MapOnly(wire) = MapOnly::<Wire>::deserialize(deserializer)?;
        Ok(Self { files: wire.files })
    }
}

pub(super) fn decode_true<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<bool, D::Error> {
    if <bool as serde::Deserialize>::deserialize(deserializer)? {
        Ok(true)
    } else {
        Err(serde::de::Error::custom("must be true"))
    }
}

fn decode_true_patch<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Patch<bool>, D::Error> {
    let patch = <Patch<bool> as serde::Deserialize>::deserialize(deserializer)?;
    if patch == Patch::Set(false) {
        return Err(serde::de::Error::custom("must be true"));
    }
    Ok(patch)
}

pub(super) fn decode_drop<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Drop>, D::Error> {
    serde::Deserialize::deserialize(deserializer).map(Some)
}

impl<'de> serde::Deserialize<'de> for Combobox {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            #[serde(default, deserialize_with = "present")]
            list: Option<NodeId>,
            #[serde(default, deserialize_with = "present")]
            button: Option<NodeId>,
        }
        let MapOnly(wire) = MapOnly::<Wire>::deserialize(deserializer)?;
        Ok(Self {
            list: wire.list,
            button: wire.button,
        })
    }
}

impl<'de> serde::Deserialize<'de> for Kind {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "snake_case")]
        enum Wire {
            Slider(Box<crate::SliderProps>),
            Stepper(Box<crate::StepperProps>),
            ActivityIndicator(Box<ActivityIndicatorProps>),
            Image(Box<ImageProps>),
            View(Props),
            TextInput(Box<TextInputProps>),
            Text(#[serde(deserialize_with = "text_props::deserialize")] Props),
            Raw(String),
        }

        let kind = match Wire::deserialize(deserializer)? {
            Wire::Slider(props) => Self::Slider(props),
            Wire::Stepper(props) => Self::Stepper(props),
            Wire::ActivityIndicator(props) => Self::ActivityIndicator(props),
            Wire::Image(props) => Self::Image(props),
            Wire::View(props) => Self::View(props),
            Wire::TextInput(props) => Self::TextInput(props),
            Wire::Text(props) => Self::Text(props),
            Wire::Raw(text) => Self::Raw(text),
        };
        let props = match &kind {
            Self::View(props) | Self::Text(props) => props,
            Self::Image(props) => &props.props,
            Self::Slider(props) => &props.props,
            Self::Stepper(props) => &props.props,
            Self::ActivityIndicator(props) => &props.props,
            Self::TextInput(_) | Self::Raw(_) => return Ok(kind),
        };
        if props
            .accessibility
            .as_ref()
            .and_then(|declaration| declaration.role)
            == Some(crate::AccessibilityRole::SearchBox)
        {
            return Err(serde::de::Error::custom(
                "searchbox role requires TextInput",
            ));
        }
        Ok(kind)
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InputStateWire {
    id: NodeId,
    expected_revision: u64,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    text: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    selection: Option<MapOnly<TextSelectionWire>>,
}

impl From<InputStateRequest> for InputStateWire {
    fn from(request: InputStateRequest) -> Self {
        Self {
            id: request.id,
            expected_revision: request.expected_revision,
            text: request.text,
            selection: request.selection.map(|selection| {
                MapOnly(TextSelectionWire {
                    anchor: selection.anchor.0,
                    head: selection.head.0,
                })
            }),
        }
    }
}

impl TryFrom<MapOnly<InputStateWire>> for InputStateRequest {
    type Error = ValueError;

    fn try_from(MapOnly(wire): MapOnly<InputStateWire>) -> Result<Self, Self::Error> {
        Self::new(
            wire.id,
            wire.expected_revision,
            wire.text,
            wire.selection.map(|MapOnly(selection)| TextSelection {
                anchor: Utf16Offset(selection.anchor),
                head: Utf16Offset(selection.head),
            }),
        )
    }
}

/// Decodes an optional field that, when present, must not be `null`.
pub(crate) fn present<'de, D: serde::Deserializer<'de>, T: serde::Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

impl<'de> serde::Deserialize<'de> for Startup {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            version: u32,
            roots: Vec<NodeId>,
            environment: crate::EnvironmentSnapshot,
            fonts: crate::FontFamilies,
        }
        let MapOnly(wire) = MapOnly::<Wire>::deserialize(deserializer)?;
        if wire.version != crate::PROTOCOL_VERSION {
            return Err(serde::de::Error::custom("unsupported startup version"));
        }
        wire.environment
            .validate(&wire.roots)
            .map_err(serde::de::Error::custom)?;
        Ok(Self {
            version: wire.version,
            roots: wire.roots,
            environment: wire.environment,
            fonts: wire.fonts,
        })
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AcknowledgementWire {
    version: u32,
}

impl From<MapOnly<AcknowledgementWire>> for Acknowledgement {
    fn from(MapOnly(wire): MapOnly<AcknowledgementWire>) -> Self {
        Self {
            version: wire.version,
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DroppedFileWire {
    name: String,
    handle: DroppedFileHandle,
    #[serde(deserialize_with = "required_path")]
    path: Option<String>,
}

impl From<MapOnly<DroppedFileWire>> for DroppedFile {
    fn from(MapOnly(wire): MapOnly<DroppedFileWire>) -> Self {
        Self {
            name: wire.name,
            handle: wire.handle,
            path: wire.path,
        }
    }
}

pub(super) fn required_path<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    serde::Deserialize::deserialize(deserializer)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DropFilesWire {
    x: crate::Finite,
    y: crate::Finite,
    files: Vec<DroppedFile>,
    total: u32,
}

impl TryFrom<MapOnly<DropFilesWire>> for DropFiles {
    type Error = DragDropError;
    fn try_from(MapOnly(wire): MapOnly<DropFilesWire>) -> Result<Self, Self::Error> {
        let value = Self {
            x: wire.x,
            y: wire.y,
            files: wire.files,
            total: wire.total,
        };
        if value.is_valid() {
            Ok(value)
        } else {
            Err(DragDropError::DropPayload)
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReorderWire {
    row: NodeId,
    from: u32,
    to: u32,
    input: ReorderInput,
}

impl TryFrom<MapOnly<ReorderWire>> for Reorder {
    type Error = DragDropError;
    fn try_from(MapOnly(wire): MapOnly<ReorderWire>) -> Result<Self, Self::Error> {
        if wire.from == wire.to
            || wire.from >= crate::MAX_LIST_COUNT
            || wire.to >= crate::MAX_LIST_COUNT
        {
            return Err(DragDropError::ReorderIndices);
        }
        Ok(Self {
            row: wire.row,
            from: wire.from,
            to: wire.to,
            input: wire.input,
        })
    }
}

/// Decodes `T` only from a map. Derived struct decoding also accepts a sequence, which
/// the TypeScript schema rejects; both decoders must give the same outcome.
pub(crate) struct MapOnly<T>(pub(crate) T);

impl<T: serde::Serialize> serde::Serialize for MapOnly<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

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

/// [`MapOnly`] as a `deserialize_with` function, for a field whose type derives its
/// struct decoding.
pub(crate) fn map_only<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    let MapOnly(value) = serde::Deserialize::deserialize(deserializer)?;
    Ok(value)
}

/// [`map_only`] for the value of a keep/reset/set patch.
pub(crate) fn map_only_patch<'de, D, T>(deserializer: D) -> Result<Patch<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    Ok(match serde::Deserialize::deserialize(deserializer)? {
        Patch::Keep => Patch::Keep,
        Patch::Reset => Patch::Reset,
        Patch::Set(MapOnly(value)) => Patch::Set(value),
    })
}

/// Decodes a field that must be present but may be `null`; a derived `Option` field
/// would otherwise treat absence as `null`.
pub(crate) fn required_nullable<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    serde::Deserialize::deserialize(deserializer)
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TextSelectionWire {
    anchor: usize,
    head: usize,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TextRangeWire {
    start: usize,
    end: usize,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TextChangeWire {
    text: String,
    revision: u64,
    selection: MapOnly<TextSelectionWire>,
    #[serde(deserialize_with = "required_nullable")]
    composing: Option<MapOnly<TextRangeWire>>,
    sync: bool,
}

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
            sync: change.sync,
        }
    }
}

impl TryFrom<MapOnly<TextChangeWire>> for TextChange {
    type Error = ValueError;

    fn try_from(MapOnly(wire): MapOnly<TextChangeWire>) -> Result<Self, Self::Error> {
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
        .map(|change| change.with_sync(wire.sync))
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct EventWire {
    node: NodeId,
    #[serde(flatten)]
    kind: EventKind,
    priority: Priority,
}

impl From<Event> for EventWire {
    fn from(error: Event) -> Self {
        Self {
            node: error.node,
            priority: error.kind.priority(),
            kind: error.kind,
        }
    }
}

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

/// The payload of an `at_end_change` event.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AtEndWire {
    at_end: bool,
}

impl<'de> serde::Deserialize<'de> for EventKind {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Empty struct variants reject surplus payload fields, unlike serde unit variants.
        #[derive(serde::Deserialize)]
        #[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
        enum Input {
            DropFiles(Box<DropFiles>),
            Reorder(Reorder),
            SelectionChange(Box<crate::SelectionChange>),
            RowAction(crate::RowAction),
            /// Ordered structural intent in a revisioned outline row space.
            Disclosure(crate::Disclosure),
            SplitChange(Box<crate::SplitChange>),
            MenuSelect {
                item: crate::MenuItemToken,
            },
            ListRange(crate::ListRange),
            /// A committed image request began loading.
            ImageLoadStart {
                /// Request identity for stale-event rejection.
                request: ImageRequestId,
            },
            /// Image metadata became ready (not a display acknowledgement).
            ImageLoad {
                /// Request identity.
                request: ImageRequestId,
                /// Validated pixel width.
                width: ImageDimension,
                /// Validated pixel height.
                height: ImageDimension,
            },
            /// Image request failed without exposing source contents.
            ImageError {
                /// Request identity.
                request: ImageRequestId,
                /// Stable sanitized error code.
                code: ImageErrorCode,
            },

            ValueChange(crate::ValueChange),
            SlideStart {},
            SlideEnd {},
            Submit {},
            RequestClose {},
            WindowKey {},
            Show {},
            Dismiss {},
            ContextMenu(WindowPoint),
            ToolbarOverflow(Box<crate::ToolbarOverflow>),
            LayoutChange(LayoutChange),
            AtEndChange(AtEndWire),
            Press {},
            Focus {},
            Blur {},
            KeyDown {
                key: crate::Key,
                #[serde(deserialize_with = "map_only")]
                modifiers: Modifiers,
                repeat: bool,
            },
            KeyUp {
                key: crate::Key,
                #[serde(deserialize_with = "map_only")]
                modifiers: Modifiers,
            },
            ChangeText(TextChange),
        }
        Ok(match Input::deserialize(deserializer)? {
            Input::DropFiles(drop) => Self::DropFiles(drop),
            Input::Reorder(reorder) => Self::Reorder(reorder),
            Input::SelectionChange(change) => Self::SelectionChange(change),
            Input::RowAction(action) => Self::RowAction(action),
            Input::Disclosure(intent) => Self::Disclosure(intent),
            Input::SplitChange(change) => Self::SplitChange(change),
            Input::MenuSelect { item } => Self::MenuSelect { item },
            Input::ListRange(range) => Self::ListRange(range),
            Input::ImageLoadStart { request } => Self::ImageLoadStart { request },
            Input::ImageLoad {
                request,
                width,
                height,
            } => Self::ImageLoad {
                request,
                width,
                height,
            },
            Input::ImageError { request, code } => Self::ImageError { request, code },
            Input::ValueChange(change) => Self::ValueChange(change),
            Input::SlideStart {} => Self::SlideStart,
            Input::SlideEnd {} => Self::SlideEnd,
            Input::Submit {} => Self::Submit,
            Input::RequestClose {} => Self::RequestClose,
            Input::WindowKey {} => Self::WindowKey,
            Input::Show {} => Self::Show,
            Input::Dismiss {} => Self::Dismiss,
            Input::ContextMenu(point) => Self::ContextMenu(point),
            Input::ToolbarOverflow(overflow) => Self::ToolbarOverflow(overflow),
            Input::LayoutChange(frame) => Self::LayoutChange(frame),
            Input::AtEndChange(AtEndWire { at_end }) => Self::AtEndChange { at_end },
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

pub(super) fn popover_offset() -> crate::NonNegative {
    crate::NonNegative::ZERO
}

impl PopoverInitialFocus {
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde passes skipped fields by reference"
    )]
    pub(super) fn is_first(&self) -> bool {
        *self == Self::First
    }
}

// Externally tagged, so null, an empty object, an unknown key and two keys all fail.
// The inner object goes through `MapOnly` because derived struct decoding would also
// accept a sequence, which the TypeScript schema and the live decoder reject.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum LayerWire {
    Modal(MapOnly<ModalLayerWire>),
    Sheet(MapOnly<SheetLayer>),
    Popover(MapOnly<PopoverLayer>),
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ModalLayerWire {
    #[serde(default)]
    animation: LayerAnimation,
    #[serde(default = "modal_open")]
    open: bool,
}

pub(super) const fn modal_open() -> bool {
    true
}

impl From<LayerWire> for Layer {
    fn from(wire: LayerWire) -> Self {
        match wire {
            LayerWire::Sheet(MapOnly(sheet)) => Self::Sheet(sheet),
            LayerWire::Popover(MapOnly(popover)) => Self::Popover(popover),
            LayerWire::Modal(MapOnly(modal)) => Self::Modal(ModalLayer {
                animation: modal.animation,
                open: modal.open,
            }),
        }
    }
}

impl From<Layer> for LayerWire {
    fn from(layer: Layer) -> Self {
        match layer {
            Layer::Sheet(sheet) => Self::Sheet(MapOnly(sheet)),
            Layer::Popover(popover) => Self::Popover(MapOnly(popover)),
            Layer::Modal(modal) => Self::Modal(MapOnly(ModalLayerWire {
                animation: modal.animation,
                open: modal.open,
            })),
        }
    }
}

pub(super) fn decode_layer<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Box<Layer>>, D::Error> {
    serde::Deserialize::deserialize(deserializer).map(|layer| Some(Box::new(layer)))
}

// Separate strict variants preserve the flat wire shape and reject both/neither,
// including explicit nulls, without allowing invalid public Rust configurations.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub(super) enum ListWire {
    Fixed(FixedListWire),
    Estimated(EstimatedListWire),
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(clippy::struct_excessive_bools, reason = "independent wire flags")]
pub(super) struct FixedListWire {
    #[serde(default, skip_serializing_if = "crate::ListMetadata::is_empty")]
    row_metadata: crate::ListMetadata,
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "decode_windowed"
    )]
    windowed: bool,
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "decode_true"
    )]
    outline: bool,
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "decode_true"
    )]
    reorder: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    selection: Option<crate::SelectionConfig>,
    axis: ListAxis,
    item_extent: crate::ItemExtent,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "decode_overscan"
    )]
    overscan: Option<crate::Overscan>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    stick_to_end: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(clippy::struct_excessive_bools, reason = "independent wire flags")]
pub(super) struct EstimatedListWire {
    #[serde(default, skip_serializing_if = "crate::ListMetadata::is_empty")]
    row_metadata: crate::ListMetadata,
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "decode_windowed"
    )]
    windowed: bool,
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "decode_true"
    )]
    outline: bool,
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "decode_true"
    )]
    reorder: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    selection: Option<crate::SelectionConfig>,
    axis: ListAxis,
    estimated_item_extent: crate::EstimatedItemExtent,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "decode_overscan"
    )]
    overscan: Option<crate::Overscan>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    stick_to_end: bool,
}

impl From<MapOnly<ListWire>> for ListConfig {
    fn from(MapOnly(value): MapOnly<ListWire>) -> Self {
        match value {
            ListWire::Fixed(value) => Self {
                row_metadata: value.row_metadata,
                axis: value.axis,
                extent: ListExtent::Fixed(value.item_extent),
                overscan: value.overscan,
                windowed: value.windowed,
                outline: value.outline,
                reorder: value.reorder,
                selection: value.selection,
                stick_to_end: value.stick_to_end,
            },
            ListWire::Estimated(value) => Self {
                row_metadata: value.row_metadata,
                axis: value.axis,
                extent: ListExtent::Estimated(value.estimated_item_extent),
                overscan: value.overscan,
                windowed: value.windowed,
                outline: value.outline,
                reorder: value.reorder,
                selection: value.selection,
                stick_to_end: value.stick_to_end,
            },
        }
    }
}

impl From<ListConfig> for ListWire {
    fn from(value: ListConfig) -> Self {
        match value.extent {
            ListExtent::Fixed(item_extent) => Self::Fixed(FixedListWire {
                row_metadata: value.row_metadata,
                axis: value.axis,
                item_extent,
                overscan: value.overscan,
                windowed: value.windowed,
                outline: value.outline,
                reorder: value.reorder,
                selection: value.selection,
                stick_to_end: value.stick_to_end,
            }),
            ListExtent::Estimated(estimated_item_extent) => Self::Estimated(EstimatedListWire {
                row_metadata: value.row_metadata,
                axis: value.axis,
                estimated_item_extent,
                overscan: value.overscan,
                windowed: value.windowed,
                outline: value.outline,
                reorder: value.reorder,
                selection: value.selection,
                stick_to_end: value.stick_to_end,
            }),
        }
    }
}

pub(super) fn decode_list<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Box<ListConfig>>, D::Error> {
    serde::Deserialize::deserialize(deserializer).map(Some)
}

fn decode_overscan<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<crate::Overscan>, D::Error> {
    serde::Deserialize::deserialize(deserializer).map(Some)
}

pub(super) fn decode_image_path<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<String, D::Error> {
    decode_image_string::<D, MAX_IMAGE_PATH_BYTES>(deserializer)
}

pub(super) fn decode_image_data<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<String, D::Error> {
    decode_image_string::<D, MAX_IMAGE_DATA_BYTES>(deserializer)
}

fn decode_image_string<'de, D: serde::Deserializer<'de>, const LIMIT: usize>(
    deserializer: D,
) -> Result<String, D::Error> {
    struct Bounded<const CAP: usize>;

    impl<const CAP: usize> serde::de::Visitor<'_> for Bounded<CAP> {
        type Value = String;
        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a bounded image source string")
        }
        fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<String, E> {
            if value.len() > CAP {
                return Err(E::custom("image source exceeds byte limit"));
            }
            Ok(value.to_owned())
        }
    }
    deserializer.deserialize_str(Bounded::<LIMIT>)
}

fn indicator_default_true() -> bool {
    true
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SliderValueWire {
    id: NodeId,
    expected_revision: u64,
    value: f64,
}

impl TryFrom<MapOnly<SliderValueWire>> for SliderValueRequest {
    type Error = crate::ValueError;
    fn try_from(MapOnly(wire): MapOnly<SliderValueWire>) -> Result<Self, Self::Error> {
        Self::new(wire.id, wire.expected_revision, wire.value)
    }
}

impl From<SliderValueRequest> for SliderValueWire {
    fn from(request: SliderValueRequest) -> Self {
        Self {
            id: request.id,
            expected_revision: request.expected_revision,
            value: request.value,
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct StepperValueWire {
    id: NodeId,
    expected_revision: u64,
    value: f64,
}

impl TryFrom<MapOnly<StepperValueWire>> for StepperValueRequest {
    type Error = crate::ValueError;
    fn try_from(MapOnly(wire): MapOnly<StepperValueWire>) -> Result<Self, Self::Error> {
        Self::new(wire.id, wire.expected_revision, wire.value)
    }
}

impl From<StepperValueRequest> for StepperValueWire {
    fn from(request: StepperValueRequest) -> Self {
        Self {
            id: request.id,
            expected_revision: request.expected_revision,
            value: request.value,
        }
    }
}

fn decode_windowed<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    if <bool as serde::Deserialize>::deserialize(deserializer)? {
        Ok(true)
    } else {
        Err(serde::de::Error::custom("windowed must be true or absent"))
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BatchWire {
    version: u32,
    #[serde(deserialize_with = "decode_batch_ops")]
    ops: Vec<Op>,
}

impl From<MapOnly<BatchWire>> for Batch {
    fn from(MapOnly(wire): MapOnly<BatchWire>) -> Self {
        Self {
            version: wire.version,
            ops: wire.ops,
        }
    }
}

fn decode_batch_ops<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<Op>, D::Error> {
    struct Visitor;
    impl<'de> serde::de::Visitor<'de> for Visitor {
        type Value = Vec<Op>;
        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("operations within the submitted metadata budget")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut sequence: A,
        ) -> Result<Self::Value, A::Error> {
            let mut ops = Vec::new();
            let mut entries = 0usize;
            // Internally tagged enums also decode a sequence led by the tag.
            while let Some(MapOnly(op)) = sequence.next_element::<MapOnly<Op>>()? {
                entries = entries.saturating_add(submitted_metadata_entries(&op));
                if entries > crate::MAX_BATCH_LIST_METADATA_ENTRIES {
                    return Err(serde::de::Error::custom(crate::ValueError::ListMetadata));
                }
                ops.push(op);
            }
            Ok(ops)
        }
    }
    deserializer.deserialize_seq(Visitor)
}

pub(super) fn decode_menu<'de, D: serde::Deserializer<'de>>(
    decoder: D,
) -> Result<Option<Box<crate::MenuBar>>, D::Error> {
    let menu: Option<MapOnly<Box<crate::MenuBar>>> = serde::Deserialize::deserialize(decoder)?;
    Ok(menu.map(|MapOnly(menu)| menu))
}

// Keep title required: serde otherwise treats a missing Option field as null.
pub(super) fn decode_window_title<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    serde::Deserialize::deserialize(deserializer)
}
