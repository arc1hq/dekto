use rquickjs::{Atom, Ctx, Object, Persistent, Value};
use tansy_core::{
    Accessibility, AccessibilityRole, AccessibilityState, AccessibilityText, AccessibilityValue,
    Acknowledgement, Align, Batch, Checked, Color, Cursor, Direction, Edges, Finite, FocusGroup,
    FocusGroupActivation, FocusGroupOrientation, FontWeight, ItemExtent, Justify, Kind, Layer,
    LayerAnimation, Length, ListAxis, ListConfig, MAX_ACCESSIBILITY_TEXT_BYTES,
    MAX_BATCH_TEXT_BYTES, MAX_OPS, MAX_TEXT_BYTES, ModalLayer, NodeId, NonNegative, Op, Opacity,
    Overflow, Overlay, Overscan, Patch, PopoverAlign, PopoverAnchor, PopoverInitialFocus,
    PopoverLayer, PopoverNavigation, PopoverSide, Position, Props, PropsPatch, Scroll,
    SignedLength, Style, TextAlign, TextInputPatch, TextSelection, TransitionDuration,
    TransitionEasing, ValueError, editing::Utf16Offset,
};

/// The keys of one scan list that an object carries, one bit per key in list order.
/// By convention decoders take single-key values only from `scan_list!`, which derives
/// each bit from the key's place in the list, so no presence test names a bit by
/// number; only the scan machinery (`scan_object`, `fields_object`) works on places.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Presence(u64);

impl Presence {
    /// The widest scan list a mask can describe.
    const BITS: usize = u64::BITS as usize;

    /// The bit of the key at `position` in its list. `scan_list!` calls it in a
    /// constant, so a position past the mask fails compilation.
    const fn at(position: u32) -> Self {
        Self(1 << position)
    }

    /// The keys of both sets.
    const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether any key of `keys` is present; for one key, whether it is present.
    const fn has(self, keys: Self) -> bool {
        self.0 & keys.0 != 0
    }

    /// Whether no key of `keys` is present; for one key, whether it is absent.
    const fn lacks(self, keys: Self) -> bool {
        self.0 & keys.0 == 0
    }

    /// Whether every key of `keys` is present.
    const fn has_all(self, keys: Self) -> bool {
        self.0 & keys.0 == keys.0
    }

    /// Whether no key outside `keys` is present.
    const fn only(self, keys: Self) -> bool {
        self.0 & !keys.0 == 0
    }

    /// The present keys that are also in `keys`.
    const fn intersection(self, keys: Self) -> Self {
        Self(self.0 & keys.0)
    }

    /// The present keys that are not in `keys`.
    const fn without(self, keys: Self) -> Self {
        Self(self.0 & !keys.0)
    }

    /// How many keys are present.
    const fn count(self) -> u32 {
        self.0.count_ones()
    }
}

/// Declares the scan list of one object shape: a module holding its keys in scan order
/// (`keys`, the slice `scan` takes) and one `Presence` constant per key, named after
/// it, whose bit is the key's place in the list. Both come from the one list, so
/// inserting a key cannot re-map another key's bit. A repeated key is a duplicate
/// definition and a list wider than the mask fails const evaluation, so no two keys
/// share a bit. `name: prefix { .. }` also checks at compile time that the list begins
/// with every key of `prefix` in the same order, so code shared between shapes may
/// test the prefix's bits on this list's presence.
macro_rules! scan_list {
    ($name:ident $(: $prefix:ident)? { $($key:ident),+ $(,)? }) => {
        mod $name {
            use super::{Atom, Keys, Persistent, Presence};

            /// The place of each key in the list.
            #[allow(non_camel_case_types, reason = "each place is named after its wire key")]
            #[repr(u32)]
            enum Place {
                $($key,)+
            }

            /// The wire keys, in scan order.
            pub(super) const NAMES: [&str; [$(stringify!($key)),+].len()] =
                [$(stringify!($key)),+];

            const _: () = assert!(
                NAMES.len() <= Presence::BITS,
                "a scan list must fit the presence mask"
            );

            $(
                const _: () = assert!(
                    super::starts_with(&NAMES, &super::$prefix::NAMES),
                    "a scan list must begin with its prefix's keys, in order"
                );
            )?

            $(
                #[allow(
                    non_upper_case_globals,
                    reason = "a presence bit is named after its wire key"
                )]
                #[allow(dead_code, reason = "a required key is read without a presence test")]
                pub(super) const $key: Presence = Presence::at(Place::$key as u32);
            )+

            /// The interned keys, in scan order, for `scan`.
            #[allow(dead_code, reason = "a list that only serves as a prefix is never scanned")]
            pub(super) fn keys(keys: &Keys) -> [&Persistent<Atom<'static>>; NAMES.len()] {
                [$(&keys.$key),+]
            }
        }
    };
}

/// Whether `list` begins with every name of `prefix`, in order; `scan_list!` asserts it
/// in a constant.
const fn starts_with(list: &[&str], prefix: &[&str]) -> bool {
    match (list, prefix) {
        (_, []) => true,
        ([name, list @ ..], [expected, prefix @ ..]) => {
            same_bytes(name.as_bytes(), expected.as_bytes()) && starts_with(list, prefix)
        }
        ([], [_, ..]) => false,
    }
}

/// Byte equality usable in a constant.
const fn same_bytes(left: &[u8], right: &[u8]) -> bool {
    match (left, right) {
        ([], []) => true,
        ([left_byte, left @ ..], [right_byte, right @ ..]) => {
            *left_byte == *right_byte && same_bytes(left, right)
        }
        _ => false,
    }
}

#[derive(Debug)]
enum Segment {
    Field(&'static str),
    Index(usize),
    Key(String),
}

#[derive(Debug)]
pub(crate) enum Budget {
    StringBytes,
    ImageBytes,
    BatchImageBytes,
    TextBytes,
    BatchTextBytes,
    ArrayEntries,
    BatchListMetadataEntries,
}

impl std::fmt::Display for Budget {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::ImageBytes => "image_bytes",
            Self::BatchImageBytes => "batch_image_bytes",
            Self::StringBytes => "string bytes",
            Self::TextBytes => "text_bytes",
            Self::BatchTextBytes => "batch_text_bytes",
            Self::ArrayEntries => "array entries",
            Self::BatchListMetadataEntries => "batch_list_metadata_entries",
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum Reason {
    #[error(transparent)]
    Menu(#[from] tansy_core::MenuBarError),
    #[error(transparent)]
    Alert(#[from] tansy_core::AlertValidationError),
    #[error(transparent)]
    Scroll(#[from] tansy_core::ScrollError),
    #[error("expected {0}")]
    Type(&'static str),
    #[error(transparent)]
    Multiline(#[from] tansy_core::MultilineError),
    #[error(transparent)]
    FocusGroup(#[from] tansy_core::FocusGroupError),
    #[error("expected nonnegative safe integer")]
    Integer,
    #[error(transparent)]
    Range(#[from] ValueError),
    #[error(transparent)]
    AccessibilityValue(#[from] tansy_core::AccessibilityValueError),
    #[error("unknown field")]
    UnknownField,
    #[error("unknown variant")]
    UnknownVariant,
    #[error("{0} budget exceeded")]
    Budget(Budget),
    #[error("engine property/conversion exception: {0}")]
    Engine(rquickjs::Error),
    #[error("expected exactly one variant")]
    VariantCount,
    #[error("expected four tuple entries, got {0}")]
    TupleLength(usize),
    #[error("missing required field")]
    MissingField,
}

#[derive(Debug)]
pub(crate) struct DecodeError {
    path: Vec<Segment>,
    reason: Reason,
}

impl std::error::Error for DecodeError {}
impl std::fmt::Display for DecodeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (index, segment) in self.path.iter().rev().enumerate() {
            match segment {
                Segment::Field(name) => {
                    if index != 0 {
                        formatter.write_str(".")?;
                    }
                    formatter.write_str(name)?;
                }
                Segment::Key(name) => {
                    if index != 0 {
                        formatter.write_str(".")?;
                    }
                    formatter.write_str(name)?;
                }
                Segment::Index(index) => write!(formatter, "[{index}]")?,
            }
        }
        write!(formatter, ": {}", self.reason)
    }
}

fn fail(reason: Reason) -> DecodeError {
    DecodeError {
        path: Vec::new(),
        reason,
    }
}

trait At<T> {
    fn field(self, name: &'static str) -> Result<T, DecodeError>;
    fn index(self, index: usize) -> Result<T, DecodeError>;
}

impl<T> At<T> for Result<T, DecodeError> {
    fn field(self, name: &'static str) -> Self {
        self.map_err(|mut error| {
            error.path.push(Segment::Field(name));
            error
        })
    }

    fn index(self, index: usize) -> Self {
        self.map_err(|mut error| {
            error.path.push(Segment::Index(index));
            error
        })
    }
}

fn engine(error: rquickjs::Error) -> DecodeError {
    fail(Reason::Engine(error))
}

fn persistent_key(ctx: &Ctx<'_>, name: &str) -> rquickjs::Result<Persistent<Atom<'static>>> {
    Ok(Persistent::save(ctx, Atom::from_str(ctx.clone(), name)?))
}

/// Generates `Keys` and `Keys::new` from one list of wire keys. Each field is named
/// after its wire key, so `stringify!` gives the string the engine interns.
macro_rules! keys {
    ($($name:ident),+ $(,)?) => {
        /// The engine atoms of every wire key, interned once per context so decoding
        /// compares atoms instead of strings.
        pub(crate) struct Keys {
            array_is_array: Persistent<rquickjs::Function<'static>>,
            $($name: Persistent<Atom<'static>>,)+
        }

        impl Keys {
            /// Interns every wire key and saves `Array.isArray`; fails only when the
            /// engine does.
            pub(crate) fn new(ctx: &Ctx<'_>) -> rquickjs::Result<Self> {
                Ok(Self {
                    array_is_array: Persistent::save(
                        ctx,
                        ctx.eval::<rquickjs::Function, _>("Array.isArray")?,
                    ),
                    $($name: persistent_key(ctx, stringify!($name))?,)+
                })
            }
        }
    };
}

keys! {
    root,
    title,
    message,
    buttons,
    level,
    accessibility,
    role,
    label,
    hint,
    tooltip,
    state,
    disabled,
    selected,
    checked,
    expanded,
    busy,

    stepper,
    set_stepper_value,
    wraps,
    date,
    arrows,
    autorepeat,
    slider,
    now,
    min,
    max,
    step,
    value_change,
    slide,
    track_color,
    fill_color,
    thumb_color,
    activity_indicator,
    animating,
    image,
    source,
    request,
    bundle,
    file,
    data,
    resize_mode,
    load_start,
    load,
    error,

    row_metadata,
    sticky,
    index,
    menu_bar,
    window,
    menu,
    edited,
    app_items,
    menus,
    standard,
    items,
    item,
    shortcut,
    key,
    mods,
    separator,
    scroll_list,
    view_position,
    view_offset,
    end,
    list_rows,
    windowed,
    mounted,
    splices,
    count,
    start,
    at,
    create,
    patch,
    append,
    insert,
    remove,
    destroy,
    set_slider_value,
    set_input_state,
    revision,
    expected_revision,
    selection,
    anchor,
    head,

    version,
    ops,
    length,
    op,
    id,
    kind,
    props,
    text,
    parent,
    child,
    before,
    view,
    text_input,
    default_value,
    placeholder,
    editable,
    max_length_utf16,
    value,
    change_text,
    multiline,
    combobox,
    button,
    enter,
    min_lines,
    max_lines,
    submit,
    raw,
    style,
    focus_style,
    focusable,
    hover_style,
    pressed_style,
    hidden,
    press,
    context_menu,
    selectable,
    number_of_lines,
    ellipsize_mode,
    list,
    window_drag,
    drop,
    files,
    selected_style,
    inactive_style,
    split,
    outline,
    outline_row,
    table,
    table_cell,
    chevron,
    focus_entry,
    alternating,
    column,
    expandable,
    split_pane,
    thickness,
    divider_color,
    split_change,
    drag,
    divider_inset,
    priority,
    collapsible,
    default_size,
    default_collapsed,
    set_split_pane,
    size,
    collapsed,
    set_list_selection,
    ranges,
    allow_empty,
    highlight,
    mode,
    drop_style,
    reorder,
    dropped,
    live,
    focus_group,
    orientation,
    wrap,
    activation,
    columns,
    layer,
    popover,
    point,
    side,
    offset,
    match_width,
    navigation,
    initial_focus,
    node,
    sheet,
    modal,
    animation,
    open,
    axis,
    estimated_item_extent,
    item_extent,
    overscan,
    scroll,
    set,
    points,
    percent,
    direction,
    justify,
    align,
    gap,
    padding,
    margin,
    position,
    inset,
    width,
    height,
    min_width,
    min_height,
    max_width,
    max_height,
    basis,
    grow,
    shrink,
    border_width,
    border_radius,
    font_size,
    line_height,
    background,
    border_color,
    color,
    opacity,
    font_weight,
    text_align,
    overflow,
    transition_duration,
    transition_easing,
    cursor,
}

/// Whether a props shape includes the View-only `scroll` key.
#[derive(Clone, Copy)]
enum Scrollable {
    Yes,
    No,
}

// The keys every props shape lists first, in this order: `common_props` reads these
// bits on the presence of any shape that declares `common` as its prefix.
scan_list! {
    common {
        style,
        hover_style,
        pressed_style,
        press,
        hidden,
        focus_style,
        focusable,
    }
}

// View props. The `common` keys come first; `common_props` also reads `scroll` and
// `list` from this list when the shape is scrollable.
scan_list! {
    view: common {
        style,
        hover_style,
        pressed_style,
        press,
        hidden,
        focus_style,
        focusable,
        scroll,
        list,
        accessibility,
        layer,
        context_menu,
        focus_group,
        drop,
        drop_style,
        selected_style,
        split,
        split_pane,
        outline_row,
        table,
        table_cell,
        window_drag,
        chevron,
        focus_entry,
        inactive_style,
    }
}

// Text props: View's shape without `scroll`, so a Text that names one fails as an
// unknown field.
scan_list! {
    text: common {
        style,
        hover_style,
        pressed_style,
        press,
        hidden,
        focus_style,
        focusable,
        accessibility,
        context_menu,
        selectable,
        selected_style,
        number_of_lines,
        ellipsize_mode,
        inactive_style,
    }
}

// Every key a props patch may carry; 55 keys, so the mask is wider than 32 bits.
scan_list! {
    props_patch {
        style,
        hover_style,
        pressed_style,
        press,
        hidden,
        focus_style,
        focusable,
        scroll,
        list,
        default_value,
        placeholder,
        editable,
        max_length_utf16,
        value,
        change_text,
        submit,
        source,
        resize_mode,
        load_start,
        load,
        error,
        accessibility,
        animating,
        min,
        max,
        step,
        disabled,
        value_change,
        slide,
        track_color,
        fill_color,
        thumb_color,
        layer,
        multiline,
        context_menu,
        selectable,
        focus_group,
        drop,
        drop_style,
        selected_style,
        split,
        split_pane,
        outline_row,
        wraps,
        autorepeat,
        table,
        table_cell,
        number_of_lines,
        ellipsize_mode,
        window_drag,
        combobox,
        date,
        chevron,
        focus_entry,
        inactive_style,
    }
}

struct Decoder<'keys> {
    keys: &'keys Keys,
    text_left: usize,
    image_left: usize,
    metadata_left: std::cell::Cell<usize>,
}

fn object(value: Value<'_>) -> Result<Object<'_>, DecodeError> {
    if value.is_array() || value.is_function() {
        return Err(fail(Reason::Type("object")));
    }
    value
        .into_object()
        .ok_or_else(|| fail(Reason::Type("object")))
}

// All scalar decoders share an owning signature for tuple/patch composition.
#[allow(clippy::needless_pass_by_value)]
fn integer(value: Value<'_>) -> Result<u64, DecodeError> {
    let number = value
        .as_number()
        .ok_or_else(|| fail(Reason::Type("number")))?;
    if !number.is_finite()
        || number.fract() != 0.0
        || !(0.0..=9_007_199_254_740_991.0).contains(&number)
    {
        return Err(fail(Reason::Integer));
    }
    // The checked safe-integer range makes both casts exact.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Ok(number as u64)
}

fn version(value: Value<'_>) -> Result<u32, DecodeError> {
    u32::try_from(integer(value)?).map_err(|_| fail(Reason::Integer))
}

/// A focus group's entry position: any `u32`, like serde's.
fn focus_entry(value: Value<'_>) -> Result<u32, DecodeError> {
    u32::try_from(integer(value)?).map_err(|_| fail(Reason::Integer))
}

fn id(value: Value<'_>) -> Result<NodeId, DecodeError> {
    NodeId::new(integer(value)?).map_err(|error| fail(error.into()))
}

// All scalar decoders share an owning signature for tuple/patch composition.
#[allow(clippy::needless_pass_by_value)]
fn boolean(value: Value<'_>) -> Result<bool, DecodeError> {
    value.as_bool().ok_or_else(|| fail(Reason::Type("boolean")))
}

// All scalar decoders share an owning signature for tuple/patch composition.
#[allow(clippy::needless_pass_by_value)]
fn number(value: Value<'_>) -> Result<f64, DecodeError> {
    value
        .as_number()
        .ok_or_else(|| fail(Reason::Type("number")))
}

fn nonnegative(value: Value<'_>) -> Result<NonNegative, DecodeError> {
    NonNegative::new(number(value)?).map_err(|error| fail(error.into()))
}

fn finite(value: Value<'_>) -> Result<Finite, DecodeError> {
    Finite::new(number(value)?).map_err(|error| fail(error.into()))
}

fn opacity(value: Value<'_>) -> Result<Opacity, DecodeError> {
    Opacity::new(number(value)?).map_err(|error| fail(error.into()))
}

fn text(value: Value<'_>, limit: usize) -> Result<String, DecodeError> {
    let string = value
        .into_string()
        .ok_or_else(|| fail(Reason::Type("string")))?;
    if string.clone().to_cstring().map_err(engine)?.len() > limit {
        return Err(fail(Reason::Budget(Budget::StringBytes)));
    }
    // rquickjs 0.14 CString::as_str assumes UTF-8, which lone surrogates violate.
    // Use its checked conversion until upstream exposes checked borrowed bytes.
    string.to_string().map_err(engine)
}

impl Decoder<'_> {
    // Stateless field access keeps call sites uniform with schema readers.
    #[allow(clippy::unused_self)]
    fn get<'js>(
        &self,
        object: &Object<'js>,
        key: &Persistent<Atom<'static>>,
    ) -> Result<Value<'js>, DecodeError> {
        object
            .get(key.clone().restore(object.ctx()).map_err(engine)?)
            .map_err(engine)
    }

    fn scan<'js>(
        &self,
        value: Value<'js>,
        allowed: &[&Persistent<Atom<'static>>],
    ) -> Result<(Object<'js>, Presence), DecodeError> {
        self.scan_object(object(value)?, allowed)
    }

    // Stateless scanning keeps call sites uniform with schema readers.
    #[allow(clippy::unused_self)]
    fn scan_object<'js>(
        &self,
        object: Object<'js>,
        allowed: &[&Persistent<Atom<'static>>],
    ) -> Result<(Object<'js>, Presence), DecodeError> {
        debug_assert!(
            allowed.len() <= Presence::BITS,
            "a scan list must fit the presence mask"
        );
        let mut present = 0;
        for key in object.own_keys::<Atom>(rquickjs::Filter::new().string().symbol()) {
            let key = Persistent::save(object.ctx(), key.map_err(engine)?);
            if let Some(index) = allowed.iter().position(|allowed| **allowed == key) {
                present |= 1 << index;
            } else {
                let atom = key.restore(object.ctx()).map_err(engine)?;
                let name = text(atom.to_js_string().map_err(engine)?.into_value(), 32)?;
                let mut error = fail(Reason::UnknownField);
                error.path.push(Segment::Key(name));
                return Err(error);
            }
        }
        Ok((object, Presence(present)))
    }

    fn fields<'js>(
        &self,
        value: Value<'js>,
        allowed: &[&Persistent<Atom<'static>>],
    ) -> Result<Object<'js>, DecodeError> {
        self.fields_object(object(value)?, allowed)
    }

    fn fields_object<'js>(
        &self,
        object: Object<'js>,
        allowed: &[&Persistent<Atom<'static>>],
    ) -> Result<Object<'js>, DecodeError> {
        let (object, present) = self.scan_object(object, allowed)?;
        if let Some((index, key)) = allowed
            .iter()
            .enumerate()
            .find(|(index, _)| present.0 & (1 << index) == 0)
        {
            debug_assert!(index < allowed.len());
            let mut error = fail(Reason::MissingField);
            error.path.push(Segment::Key(
                (*key)
                    .clone()
                    .restore(object.ctx())
                    .map_err(engine)?
                    .to_string()
                    .map_err(engine)?,
            ));
            return Err(error);
        }
        Ok(object)
    }

    fn array<'js>(
        &self,
        value: Value<'js>,
        cap: usize,
    ) -> Result<(Object<'js>, usize), DecodeError> {
        if !value.is_array() {
            return Err(fail(Reason::Type("array")));
        }
        let object = value
            .into_object()
            .ok_or_else(|| fail(Reason::Type("array")))?;
        let length = usize::try_from(integer(
            self.get(&object, &self.keys.length).field("length")?,
        )?)
        .map_err(|_| fail(Reason::Integer))?;
        if length > cap {
            return Err(fail(Reason::Budget(Budget::ArrayEntries)));
        }
        Ok((object, length))
    }

    fn raw(&mut self, value: Value<'_>) -> Result<String, DecodeError> {
        let limit = MAX_TEXT_BYTES.min(self.text_left);
        let text = text(value, limit).map_err(|mut error| {
            if matches!(error.reason, Reason::Budget(_)) {
                error.reason = Reason::Budget(if self.text_left < MAX_TEXT_BYTES {
                    Budget::BatchTextBytes
                } else {
                    Budget::TextBytes
                });
            }
            error
        })?;
        self.text_left -= text.len();
        Ok(text)
    }

    fn op(&mut self, value: Value<'_>) -> Result<Op, DecodeError> {
        let object = object(value)?;
        let tag_value = self.get(&object, &self.keys.op).field("op")?;
        if !tag_value.is_string() {
            return Err(fail(Reason::Type("string")));
        }
        let tag = Persistent::save(
            object.ctx(),
            Atom::from_value(object.ctx().clone(), &tag_value).map_err(engine)?,
        );
        match tag {
            tag if tag == self.keys.create => {
                let object =
                    self.fields_object(object, &[&self.keys.op, &self.keys.id, &self.keys.kind])?;
                Ok(Op::Create {
                    id: id(self.get(&object, &self.keys.id).field("id")?).field("id")?,
                    kind: self
                        .kind(self.get(&object, &self.keys.kind).field("kind")?)
                        .field("kind")?,
                })
            }
            tag if tag == self.keys.patch => {
                let object =
                    self.fields_object(object, &[&self.keys.op, &self.keys.id, &self.keys.props])?;
                Ok(Op::Patch {
                    id: id(self.get(&object, &self.keys.id).field("id")?).field("id")?,
                    props: self
                        .props_patch(self.get(&object, &self.keys.props).field("props")?)
                        .field("props")?,
                })
            }
            tag if tag == self.keys.text => {
                let object =
                    self.fields_object(object, &[&self.keys.op, &self.keys.id, &self.keys.text])?;
                Ok(Op::Text {
                    id: id(self.get(&object, &self.keys.id).field("id")?).field("id")?,
                    text: self
                        .raw(self.get(&object, &self.keys.text).field("text")?)
                        .field("text")?,
                })
            }
            tag if tag == self.keys.append => {
                let object = self.fields_object(
                    object,
                    &[&self.keys.op, &self.keys.parent, &self.keys.child],
                )?;
                Ok(Op::Append {
                    parent: id(self.get(&object, &self.keys.parent).field("parent")?)
                        .field("parent")?,
                    child: id(self.get(&object, &self.keys.child).field("child")?)
                        .field("child")?,
                })
            }
            tag if tag == self.keys.insert => {
                let object = self.fields_object(
                    object,
                    &[
                        &self.keys.op,
                        &self.keys.parent,
                        &self.keys.child,
                        &self.keys.before,
                    ],
                )?;
                Ok(Op::Insert {
                    parent: id(self.get(&object, &self.keys.parent).field("parent")?)
                        .field("parent")?,
                    child: id(self.get(&object, &self.keys.child).field("child")?)
                        .field("child")?,
                    before: id(self.get(&object, &self.keys.before).field("before")?)
                        .field("before")?,
                })
            }
            tag if tag == self.keys.remove => {
                let object = self.fields_object(
                    object,
                    &[&self.keys.op, &self.keys.parent, &self.keys.child],
                )?;
                Ok(Op::Remove {
                    parent: id(self.get(&object, &self.keys.parent).field("parent")?)
                        .field("parent")?,
                    child: id(self.get(&object, &self.keys.child).field("child")?)
                        .field("child")?,
                })
            }
            tag if tag == self.keys.destroy => {
                let object = self.fields_object(object, &[&self.keys.op, &self.keys.id])?;
                Ok(Op::Destroy {
                    id: id(self.get(&object, &self.keys.id).field("id")?).field("id")?,
                })
            }
            tag if tag == self.keys.menu_bar => self.menu_bar(object),
            tag if tag == self.keys.window => self.window(object),
            tag if tag == self.keys.scroll_list => self.scroll_list(object),
            tag if tag == self.keys.list_rows => self.list_rows(object),
            tag if tag == self.keys.set_list_selection => self.list_selection(object),
            tag if tag == self.keys.set_split_pane => self.split_pane_request(object),
            tag if tag == self.keys.set_stepper_value => self.stepper_value(object),
            tag if tag == self.keys.set_slider_value => self.slider_value(object),
            tag if tag == self.keys.set_input_state => self.input_state(object),
            _ => Err(fail(Reason::UnknownVariant)).field("op"),
        }
    }

    fn window(&self, object: Object<'_>) -> Result<Op, DecodeError> {
        let object = self.fields_object(
            object,
            &[
                &self.keys.op,
                &self.keys.root,
                &self.keys.title,
                &self.keys.edited,
            ],
        )?;
        Ok(Op::Window {
            root: id(self.get(&object, &self.keys.root)?)?,
            title: {
                let title = self.get(&object, &self.keys.title)?;
                if title.is_null() {
                    None
                } else {
                    Some(text(title, tansy_core::MAX_WINDOW_TITLE_BYTES)?)
                }
            },
            edited: boolean(self.get(&object, &self.keys.edited)?)?,
        })
    }

    fn menu_bar(&self, object: Object<'_>) -> Result<Op, DecodeError> {
        use tansy_core::{MAX_MENUS, Menu, MenuBar, StandardMenu};

        scan_list! { menu_bar { standard, label, items } }

        let object =
            self.fields_object(object, &[&self.keys.op, &self.keys.root, &self.keys.menu])?;
        let root = id(self.get(&object, &self.keys.root)?)?;
        let menu = self.get(&object, &self.keys.menu)?;
        if menu.is_null() {
            return Ok(Op::MenuBar { root, menu: None });
        }
        let menu = self.fields(menu, &[&self.keys.app_items, &self.keys.menus])?;
        let mut count = 0;
        let mut label_bytes = 0;
        let app_items = self.menu_items(
            self.get(&menu, &self.keys.app_items)?,
            1,
            &mut count,
            &mut label_bytes,
        )?;
        let (menus, length) = self.array(self.get(&menu, &self.keys.menus)?, MAX_MENUS)?;
        let mut decoded = Vec::with_capacity(length);
        for index in 0..length {
            let value: Value<'_> = menus
                .get(u32::try_from(index).map_err(|_| fail(Reason::Integer))?)
                .map_err(engine)?;
            let (object, present) = self.scan(value, &menu_bar::keys(self.keys))?;
            decoded.push(if present == menu_bar::standard {
                let standard = text(self.get(&object, &self.keys.standard)?, 16)?;
                Menu::Standard {
                    standard: match standard.as_str() {
                        "edit" => StandardMenu::Edit,
                        "window" => StandardMenu::Window,
                        _ => return Err(fail(Reason::UnknownVariant)),
                    },
                }
            } else if present == menu_bar::label.union(menu_bar::items) {
                Menu::Custom {
                    label: menu_label(self.get(&object, &self.keys.label)?, &mut label_bytes)?,
                    items: self.menu_items(
                        self.get(&object, &self.keys.items)?,
                        1,
                        &mut count,
                        &mut label_bytes,
                    )?,
                }
            } else {
                return Err(fail(Reason::VariantCount));
            });
        }
        let menu = MenuBar {
            app_items,
            menus: decoded,
        };
        menu.validate().map_err(|error| fail(Reason::Menu(error)))?;
        Ok(Op::MenuBar {
            root,
            menu: Some(Box::new(menu)),
        })
    }

    fn menu_items(
        &self,
        value: Value<'_>,
        depth: usize,
        count: &mut usize,
        label_bytes: &mut usize,
    ) -> Result<Vec<tansy_core::MenuItem>, DecodeError> {
        use tansy_core::{MAX_MENU_DEPTH, MAX_MENU_ITEMS, MenuBarError, MenuItem, MenuRole};

        scan_list! {
            menu_items {
                item,
                label,
                shortcut,
                checked,
                disabled,
                role,
                separator,
                items,
            }
        }

        // A command carries its token and label and may carry only the optional
        // command keys besides.
        const COMMAND_REQUIRED: Presence = menu_items::item.union(menu_items::label);
        const COMMAND: Presence = COMMAND_REQUIRED
            .union(menu_items::shortcut)
            .union(menu_items::checked)
            .union(menu_items::disabled);
        if depth > MAX_MENU_DEPTH {
            return Err(fail(Reason::Menu(MenuBarError::Depth)));
        }
        let (array, length) = self.array(value, MAX_MENU_ITEMS.saturating_sub(*count))?;
        *count += length;
        let mut items = Vec::with_capacity(length);
        for index in 0..length {
            let value: Value<'_> = array
                .get(u32::try_from(index).map_err(|_| fail(Reason::Integer))?)
                .map_err(engine)?;
            let (object, present) = self.scan(value, &menu_items::keys(self.keys))?;
            let decoded = if present == menu_items::role {
                let role = text(self.get(&object, &self.keys.role)?, 16)?;
                MenuItem::Role {
                    role: match role.as_str() {
                        "about" => MenuRole::About,
                        "hide" => MenuRole::Hide,
                        "hideOthers" => MenuRole::HideOthers,
                        "showAll" => MenuRole::ShowAll,
                        "quit" => MenuRole::Quit,
                        "undo" => MenuRole::Undo,
                        "redo" => MenuRole::Redo,
                        "cut" => MenuRole::Cut,
                        "copy" => MenuRole::Copy,
                        "paste" => MenuRole::Paste,
                        "selectAll" => MenuRole::SelectAll,
                        "minimize" => MenuRole::Minimize,
                        "zoom" => MenuRole::Zoom,
                        "close" => MenuRole::Close,
                        "services" => MenuRole::Services,
                        _ => return Err(fail(Reason::UnknownVariant)),
                    },
                }
            } else if present == menu_items::separator {
                if !boolean(self.get(&object, &self.keys.separator)?)? {
                    return Err(fail(Reason::UnknownVariant));
                }
                MenuItem::Separator {
                    separator: tansy_core::MenuSeparator,
                }
            } else if present == menu_items::label.union(menu_items::items) {
                MenuItem::Submenu {
                    label: menu_label(self.get(&object, &self.keys.label)?, label_bytes)?,
                    items: self.menu_items(
                        self.get(&object, &self.keys.items)?,
                        depth + 1,
                        count,
                        label_bytes,
                    )?,
                }
            } else if present.has_all(COMMAND_REQUIRED) && present.only(COMMAND) {
                MenuItem::Command {
                    item: tansy_core::MenuItemToken::new(integer(
                        self.get(&object, &self.keys.item)?,
                    )?)
                    .map_err(|error| fail(error.into()))?,
                    label: menu_label(self.get(&object, &self.keys.label)?, label_bytes)?,
                    shortcut: if present.has(menu_items::shortcut) {
                        Some(self.menu_shortcut(self.get(&object, &self.keys.shortcut)?)?)
                    } else {
                        None
                    },
                    checked: present.has(menu_items::checked)
                        && boolean(self.get(&object, &self.keys.checked)?)?,
                    disabled: present.has(menu_items::disabled)
                        && boolean(self.get(&object, &self.keys.disabled)?)?,
                }
            } else {
                return Err(fail(Reason::VariantCount));
            };
            items.push(decoded);
        }
        Ok(items)
    }

    fn menu_shortcut(&self, value: Value<'_>) -> Result<tansy_core::MenuShortcut, DecodeError> {
        use tansy_core::{MenuModifier, MenuShortcut};
        let object = self.fields(value, &[&self.keys.key, &self.keys.mods])?;
        let key = text(self.get(&object, &self.keys.key)?, 16)?;
        let (array, length) = self.array(self.get(&object, &self.keys.mods)?, 4)?;
        let mut mods = Vec::with_capacity(length);
        for index in 0..length {
            let value: Value<'_> = array
                .get(u32::try_from(index).map_err(|_| fail(Reason::Integer))?)
                .map_err(engine)?;
            mods.push(match text(value, 8)?.as_str() {
                "cmd" => MenuModifier::Cmd,
                "ctrl" => MenuModifier::Ctrl,
                "alt" => MenuModifier::Alt,
                "shift" => MenuModifier::Shift,
                _ => return Err(fail(Reason::UnknownVariant)),
            });
        }
        Ok(MenuShortcut { key, mods })
    }

    /// Decodes `scroll_list`: an identity and exactly one of `index` (with optional
    /// alignment), `offset` or `end: true`, each bounded by the core constructors.
    fn scroll_list(&self, object: Object<'_>) -> Result<Op, DecodeError> {
        scan_list! { scroll_list { op, id, index, view_position, view_offset, offset, end } }

        // Exactly one target key; the view keys refine only an index target.
        const TARGETS: Presence = scroll_list::index
            .union(scroll_list::offset)
            .union(scroll_list::end);
        const VIEW: Presence = scroll_list::view_position.union(scroll_list::view_offset);
        let (object, present) = self.scan_object(object, &scroll_list::keys(self.keys))?;
        let target_id = id(self.get(&object, &self.keys.id).field("id")?).field("id")?;
        let targets = present.intersection(TARGETS);
        if targets.count() != 1 || (targets != scroll_list::index && present.has(VIEW)) {
            return Err(fail(Reason::VariantCount));
        }
        let target = if targets == scroll_list::index {
            let row = list_integer(self.get(&object, &self.keys.index)?).field("index")?;
            let position = if present.has(scroll_list::view_position) {
                number(self.get(&object, &self.keys.view_position)?).field("view_position")?
            } else {
                0.0
            };
            let offset = if present.has(scroll_list::view_offset) {
                number(self.get(&object, &self.keys.view_offset)?).field("view_offset")?
            } else {
                0.0
            };
            let target = tansy_core::IndexTarget::new(row, position, offset)
                .map_err(|error| fail(error.into()));
            let field = match &target {
                Err(DecodeError {
                    reason: Reason::Scroll(tansy_core::ScrollError::Row),
                    ..
                }) => "index",
                Err(DecodeError {
                    reason: Reason::Scroll(tansy_core::ScrollError::ViewPosition),
                    ..
                }) => "view_position",
                _ => "view_offset",
            };
            tansy_core::ScrollTarget::Index(target.field(field)?)
        } else if targets == scroll_list::offset {
            tansy_core::ScrollTarget::Offset(
                tansy_core::ScrollOffset::new(
                    number(self.get(&object, &self.keys.offset)?).field("offset")?,
                )
                .map_err(|error| fail(error.into()))
                .field("offset")?,
            )
        } else {
            if !boolean(self.get(&object, &self.keys.end)?).field("end")? {
                return Err(fail(Reason::VariantCount)).field("end");
            }
            tansy_core::ScrollTarget::End
        };
        Ok(Op::ScrollList(tansy_core::ListScroll {
            id: target_id,
            target,
        }))
    }

    /// Decodes `list_rows` with required identity, revision, count and mounted runs,
    /// plus optional splices; rejects unknown fields and unbounded collections.
    fn list_rows(&self, object: Object<'_>) -> Result<Op, DecodeError> {
        scan_list! { list_rows { op, id, revision, count, mounted, splices } }

        let (object, present) = self.scan_object(object, &list_rows::keys(self.keys))?;
        let target = id(self.get(&object, &self.keys.id)?).field("id")?;
        let revision = integer(self.get(&object, &self.keys.revision)?).field("revision")?;
        let count = list_integer(self.get(&object, &self.keys.count)?).field("count")?;
        if count > tansy_core::MAX_LIST_COUNT {
            return Err(fail(Reason::Range(ValueError::ListRows))).field("count");
        }
        let (array, length) = self
            .array(
                self.get(&object, &self.keys.mounted)?,
                tansy_core::MAX_LIST_RUNS,
            )
            .field("mounted")?;
        let mut mounted = Vec::with_capacity(length);
        for index in 0..length {
            let index = u32::try_from(index).map_err(|_| fail(Reason::Integer))?;
            let run = self.fields(
                array.get(index).map_err(engine)?,
                &[&self.keys.start, &self.keys.count],
            )?;
            let start = list_integer(self.get(&run, &self.keys.start)?).field("start")?;
            let count = list_integer(self.get(&run, &self.keys.count)?).field("count")?;
            if count == 0 {
                return Err(fail(Reason::Range(ValueError::ListRows)));
            }
            mounted.push(tansy_core::ListRun { start, count });
        }
        let mut splices = Vec::new();
        if present.has(list_rows::splices) {
            let (array, length) = self
                .array(
                    self.get(&object, &self.keys.splices)?,
                    tansy_core::MAX_LIST_SPLICES,
                )
                .field("splices")?;
            if length == 0 {
                return Err(fail(Reason::Range(ValueError::ListRows))).field("splices");
            }
            splices.reserve(length);
            for index in 0..length {
                let index = u32::try_from(index).map_err(|_| fail(Reason::Integer))?;
                let splice = self.fields(
                    array.get(index).map_err(engine)?,
                    &[&self.keys.at, &self.keys.remove, &self.keys.insert],
                )?;
                splices.push(tansy_core::ListSplice {
                    at: list_integer(self.get(&splice, &self.keys.at)?).field("at")?,
                    remove: list_integer(self.get(&splice, &self.keys.remove)?).field("remove")?,
                    insert: list_integer(self.get(&splice, &self.keys.insert)?).field("insert")?,
                });
            }
        }
        tansy_core::ListRowsRequest::new(
            target,
            revision,
            count,
            mounted.into_boxed_slice(),
            splices.into_boxed_slice(),
        )
        .map(|request| Op::ListRows(Box::new(request)))
        .map_err(|error| fail(error.into()))
    }

    fn selection_config(
        &self,
        value: Value<'_>,
    ) -> Result<tansy_core::SelectionConfig, DecodeError> {
        scan_list! { selection_config { mode, allow_empty, highlight } }

        let (object, present) = self.scan(value, &selection_config::keys(self.keys))?;
        let mode = match text(self.get(&object, &self.keys.mode)?, 32)?.as_str() {
            "single" => tansy_core::SelectionMode::Single,
            "multiple" => tansy_core::SelectionMode::Multiple,
            _ => return Err(fail(Reason::UnknownVariant)),
        };
        let allow_empty = if present.has(selection_config::allow_empty) {
            boolean(self.get(&object, &self.keys.allow_empty)?)?
        } else {
            true
        };
        let highlight = if present.has(selection_config::highlight) {
            match text(self.get(&object, &self.keys.highlight)?, 32)?.as_str() {
                "native" => tansy_core::SelectionHighlight::Native,
                "none" => tansy_core::SelectionHighlight::None,
                _ => return Err(fail(Reason::UnknownVariant)),
            }
        } else {
            tansy_core::SelectionHighlight::Native
        };
        Ok(tansy_core::SelectionConfig {
            mode,
            allow_empty,
            highlight,
        })
    }

    fn list_selection(&self, object: Object<'_>) -> Result<Op, DecodeError> {
        scan_list! { list_selection { op, id, expected_revision, ranges, anchor, cursor } }

        let (object, present) = self.scan_object(object, &list_selection::keys(self.keys))?;
        let target = id(self.get(&object, &self.keys.id)?).field("id")?;
        let revision =
            integer(self.get(&object, &self.keys.expected_revision)?).field("expected_revision")?;
        let (array, length) = self
            .array(
                self.get(&object, &self.keys.ranges)?,
                tansy_core::MAX_SELECTION_RANGES,
            )
            .field("ranges")?;
        let mut ranges = Vec::with_capacity(length);
        let mut previous_end = None;
        for index in 0..length {
            let index = u32::try_from(index).map_err(|_| fail(Reason::Integer))?;
            let range = self.fields(
                array.get(index).map_err(engine)?,
                &[&self.keys.start, &self.keys.count],
            )?;
            let start = list_integer(self.get(&range, &self.keys.start)?)?;
            let count = list_integer(self.get(&range, &self.keys.count)?)?;
            if count == 0 || previous_end.is_some_and(|end| u64::from(start) <= end) {
                return Err(fail(Reason::Range(ValueError::ListSelection)));
            }
            previous_end = Some(u64::from(start) + u64::from(count));
            ranges.push(tansy_core::SelectionRange { start, count });
        }
        let anchor = if present.has(list_selection::anchor) {
            Some(list_integer(self.get(&object, &self.keys.anchor)?)?)
        } else {
            None
        };
        let cursor = if present.has(list_selection::cursor) {
            Some(list_integer(self.get(&object, &self.keys.cursor)?)?)
        } else {
            None
        };
        tansy_core::ListSelectionRequest::new(
            target,
            revision,
            ranges.into_boxed_slice(),
            anchor,
            cursor,
        )
        .map(|request| Op::SetListSelection(Box::new(request)))
        .map_err(|error| fail(error.into()))
    }

    fn split_pane_request(&self, object: Object<'_>) -> Result<Op, DecodeError> {
        scan_list! { split_pane_request { op, id, size, collapsed } }

        let (object, present) = self.scan_object(object, &split_pane_request::keys(self.keys))?;
        if present.lacks(split_pane_request::id) {
            return Err(fail(Reason::MissingField)).field("id");
        }
        let target = id(self.get(&object, &self.keys.id)?).field("id")?;
        let size = if present.has(split_pane_request::size) {
            Some(nonnegative(self.get(&object, &self.keys.size)?).field("size")?)
        } else {
            None
        };
        let collapsed = if present.has(split_pane_request::collapsed) {
            Some(boolean(self.get(&object, &self.keys.collapsed)?).field("collapsed")?)
        } else {
            None
        };
        tansy_core::SplitPaneRequest::new(target, size, collapsed)
            .map(Op::SetSplitPane)
            .map_err(|error| fail(error.into()))
    }

    fn split(&self, value: Value<'_>) -> Result<tansy_core::Split, DecodeError> {
        scan_list! {
            split {
                direction,
                thickness,
                divider_color,
                split_change,
                drag,
                divider_inset,
            }
        }

        let (object, present) = self.scan(value, &split::keys(self.keys))?;
        let mut split = tansy_core::Split::default();
        if present.has(split::direction) {
            split.direction =
                direction(self.get(&object, &self.keys.direction)?).field("direction")?;
        }
        if present.has(split::thickness) {
            split.thickness =
                split_thickness(self.get(&object, &self.keys.thickness)?).field("thickness")?;
        }
        if present.has(split::divider_color) {
            split.divider_color = self
                .color(self.get(&object, &self.keys.divider_color)?)
                .field("divider_color")?;
        }
        if present.has(split::split_change) {
            split.split_change =
                boolean(self.get(&object, &self.keys.split_change)?).field("split_change")?;
        }
        if present.has(split::drag) {
            split.drag = divider_drag(self.get(&object, &self.keys.drag)?).field("drag")?;
        }
        if present.has(split::divider_inset) {
            split.divider_inset =
                nonnegative(self.get(&object, &self.keys.divider_inset)?).field("divider_inset")?;
        }
        Ok(split)
    }

    fn split_pane(&self, value: Value<'_>) -> Result<tansy_core::SplitPane, DecodeError> {
        scan_list! {
            split_pane {
                min,
                max,
                priority,
                collapsible,
                default_size,
                default_collapsed,
            }
        }

        let (object, present) = self.scan(value, &split_pane::keys(self.keys))?;
        let mut pane = tansy_core::SplitPane::default();
        if present.has(split_pane::min) {
            pane.min = nonnegative(self.get(&object, &self.keys.min)?).field("min")?;
        }
        if present.has(split_pane::max) {
            pane.max = Some(nonnegative(self.get(&object, &self.keys.max)?).field("max")?);
        }
        if present.has(split_pane::priority) {
            pane.priority =
                split_priority(self.get(&object, &self.keys.priority)?).field("priority")?;
        }
        if present.has(split_pane::collapsible) {
            pane.collapsible =
                boolean(self.get(&object, &self.keys.collapsible)?).field("collapsible")?;
        }
        if present.has(split_pane::default_size) {
            pane.default_size = Some(
                nonnegative(self.get(&object, &self.keys.default_size)?).field("default_size")?,
            );
        }
        if present.has(split_pane::default_collapsed) {
            pane.default_collapsed = boolean(self.get(&object, &self.keys.default_collapsed)?)
                .field("default_collapsed")?;
        }
        Ok(pane)
    }

    fn slider_value(&mut self, object: Object<'_>) -> Result<Op, DecodeError> {
        scan_list! { slider_value { op, id, expected_revision, value } }

        let (object, present) = self.scan_object(object, &slider_value::keys(self.keys))?;
        for (key, name) in [
            (slider_value::id, "id"),
            (slider_value::expected_revision, "expected_revision"),
            (slider_value::value, "value"),
        ] {
            if present.lacks(key) {
                return Err(fail(Reason::MissingField)).field(name);
            }
        }
        let target = id(self.get(&object, &self.keys.id)?).field("id")?;
        let revision =
            integer(self.get(&object, &self.keys.expected_revision)?).field("expected_revision")?;
        let value = slider_number(self.get(&object, &self.keys.value)?).field("value")?;
        tansy_core::SliderValueRequest::new(target, revision, value)
            .map(|request| Op::SetSliderValue(Box::new(request)))
            .map_err(|error| fail(error.into()))
    }

    fn stepper_value(&mut self, object: Object<'_>) -> Result<Op, DecodeError> {
        scan_list! { stepper_value { op, id, expected_revision, value } }

        let (object, present) = self.scan_object(object, &stepper_value::keys(self.keys))?;
        for (key, name) in [
            (stepper_value::id, "id"),
            (stepper_value::expected_revision, "expected_revision"),
            (stepper_value::value, "value"),
        ] {
            if present.lacks(key) {
                return Err(fail(Reason::MissingField)).field(name);
            }
        }
        let target = id(self.get(&object, &self.keys.id)?).field("id")?;
        let revision =
            integer(self.get(&object, &self.keys.expected_revision)?).field("expected_revision")?;
        let value = slider_number(self.get(&object, &self.keys.value)?).field("value")?;
        tansy_core::StepperValueRequest::new(target, revision, value)
            .map(|request| Op::SetStepperValue(Box::new(request)))
            .map_err(|error| fail(error.into()))
    }

    fn input_state(&mut self, object: Object<'_>) -> Result<Op, DecodeError> {
        scan_list! { input_state { op, id, expected_revision, text, selection } }

        let (object, present) = self.scan_object(object, &input_state::keys(self.keys))?;
        let required = |key: Presence, name: &'static str| {
            if present.lacks(key) {
                Err(fail(Reason::MissingField)).field(name)
            } else {
                Ok(())
            }
        };
        required(input_state::id, "id")?;
        required(input_state::expected_revision, "expected_revision")?;
        let target = id(self.get(&object, &self.keys.id).field("id")?).field("id")?;
        let expected_revision = integer(
            self.get(&object, &self.keys.expected_revision)
                .field("expected_revision")?,
        )
        .field("expected_revision")?;
        let text = if present.has(input_state::text) {
            Some(
                self.raw(self.get(&object, &self.keys.text).field("text")?)
                    .field("text")?,
            )
        } else {
            None
        };
        let selection = if present.has(input_state::selection) {
            Some(
                self.text_selection(self.get(&object, &self.keys.selection).field("selection")?)
                    .field("selection")?,
            )
        } else {
            None
        };
        tansy_core::InputStateRequest::new(target, expected_revision, text, selection)
            .map(Op::SetInputState)
            .map_err(|error| fail(error.into()))
    }

    fn text_selection(&self, value: Value<'_>) -> Result<TextSelection, DecodeError> {
        let object = self.fields(value, &[&self.keys.anchor, &self.keys.head])?;
        let offset = |value| -> Result<Utf16Offset, DecodeError> {
            usize::try_from(integer(value)?)
                .map(Utf16Offset)
                .map_err(|_| fail(Reason::Integer))
        };
        Ok(TextSelection {
            anchor: offset(self.get(&object, &self.keys.anchor).field("anchor")?)
                .field("anchor")?,
            head: offset(self.get(&object, &self.keys.head).field("head")?).field("head")?,
        })
    }

    fn kind(&mut self, value: Value<'_>) -> Result<Kind, DecodeError> {
        scan_list! {
            kind {
                view,
                text,
                raw,
                text_input,
                image,
                activity_indicator,
                slider,
                stepper,
            }
        }

        let (object, present) = self.scan(value, &kind::keys(self.keys))?;
        let kind = match present {
            kind::stepper => self
                .stepper(self.get(&object, &self.keys.stepper)?)
                .map(|stepper| Kind::Stepper(Box::new(stepper)))
                .field("stepper"),
            kind::slider => self
                .slider(self.get(&object, &self.keys.slider)?)
                .map(|slider| Kind::Slider(Box::new(slider)))
                .field("slider"),
            kind::activity_indicator => self
                .indicator(self.get(&object, &self.keys.activity_indicator)?)
                .map(|indicator| Kind::ActivityIndicator(Box::new(indicator)))
                .field("activity_indicator"),
            kind::image => self
                .image(self.get(&object, &self.keys.image)?)
                .map(|image| Kind::Image(Box::new(image)))
                .field("image"),
            kind::view => Ok(Kind::View(
                self.props(
                    self.get(&object, &self.keys.view).field("view")?,
                    Scrollable::Yes,
                )
                .field("view")?,
            )),
            kind::text => Ok(Kind::Text(
                self.props(
                    self.get(&object, &self.keys.text).field("text")?,
                    Scrollable::No,
                )
                .field("text")?,
            )),
            kind::text_input => self
                .input(
                    self.get(&object, &self.keys.text_input)
                        .field("text_input")?,
                )
                .map(|input| Kind::TextInput(Box::new(input)))
                .field("text_input"),
            kind::raw => Ok(Kind::Raw(
                self.raw(self.get(&object, &self.keys.raw).field("raw")?)
                    .field("raw")?,
            )),
            _ => Err(fail(Reason::VariantCount)),
        }?;
        let props = match &kind {
            Kind::View(props) | Kind::Text(props) => props,
            Kind::Image(props) => &props.props,
            Kind::Slider(props) => &props.props,
            Kind::Stepper(props) => &props.props,
            Kind::ActivityIndicator(props) => &props.props,
            Kind::TextInput(_) | Kind::Raw(_) => return Ok(kind),
        };
        if props
            .accessibility
            .as_ref()
            .and_then(|declaration| declaration.role)
            == Some(AccessibilityRole::SearchBox)
        {
            return Err(fail(Reason::Type("searchbox role requires TextInput")));
        }
        Ok(kind)
    }

    /// Decodes View or Text props. Text's shape has no `scroll` key, so a Text that
    /// names one fails as an unknown field.
    fn props(&mut self, value: Value<'_>, scrollable: Scrollable) -> Result<Props, DecodeError> {
        let view_keys = view::keys(self.keys);
        let text_keys = text::keys(self.keys);
        // The keys both shapes carry, each at its own place in each shape's list.
        let (allowed, accessibility, context_menu, inactive, selected): (
            &[_],
            Presence,
            Presence,
            Presence,
            Presence,
        ) = match scrollable {
            Scrollable::Yes => (
                &view_keys,
                view::accessibility,
                view::context_menu,
                view::inactive_style,
                view::selected_style,
            ),
            Scrollable::No => (
                &text_keys,
                text::accessibility,
                text::context_menu,
                text::inactive_style,
                text::selected_style,
            ),
        };
        let (object, present) = self.scan(value, allowed)?;
        let mut props = self.common_props(&object, present, scrollable, false)?;
        props.accessibility = self.declaration(&object, present, accessibility)?;
        if matches!(scrollable, Scrollable::No) && present.has(text::selectable) {
            props.selectable = boolean(
                self.get(&object, &self.keys.selectable)
                    .field("selectable")?,
            )
            .field("selectable")?;
        }
        if matches!(scrollable, Scrollable::No) {
            if present.has(text::number_of_lines) {
                props.number_of_lines = Some(
                    number_of_lines(self.get(&object, &self.keys.number_of_lines)?)
                        .field("number_of_lines")?,
                );
            }
            if present.has(text::ellipsize_mode) {
                props.ellipsize_mode =
                    ellipsize_mode(self.get(&object, &self.keys.ellipsize_mode)?)
                        .field("ellipsize_mode")?;
            }
        }
        if present.has(context_menu) {
            props.context_menu = boolean(
                self.get(&object, &self.keys.context_menu)
                    .field("context_menu")?,
            )
            .field("context_menu")?;
        }
        if matches!(scrollable, Scrollable::Yes) && present.has(view::layer) {
            props.layer = Some(Box::new(
                self.layer(self.get(&object, &self.keys.layer).field("layer")?)
                    .field("layer")?,
            ));
        }
        if matches!(scrollable, Scrollable::Yes) && present.has(view::focus_group) {
            props.focus_group = Some(
                self.focus_group(
                    self.get(&object, &self.keys.focus_group)
                        .field("focus_group")?,
                )
                .field("focus_group")?,
            );
        }
        if matches!(scrollable, Scrollable::Yes) && present.has(view::drop) {
            props.drop = Some(
                self.drop(self.get(&object, &self.keys.drop).field("drop")?)
                    .field("drop")?,
            );
        }
        if matches!(scrollable, Scrollable::Yes) && present.has(view::drop_style) {
            props.drop_style = self
                .overlay(
                    self.get(&object, &self.keys.drop_style)
                        .field("drop_style")?,
                )
                .field("drop_style")?;
        }
        if present.has(selected) {
            props.selected_style = self
                .overlay(self.get(&object, &self.keys.selected_style)?)
                .field("selected_style")?;
        }
        self.inactive_style(&object, present, inactive, &mut props)?;
        if matches!(scrollable, Scrollable::Yes) && present.has(view::window_drag) {
            props.window_drag =
                true_only(self.get(&object, &self.keys.window_drag)?).field("window_drag")?;
        }
        if matches!(scrollable, Scrollable::Yes) {
            self.view_declarations(&object, present, &mut props)?;
        }
        Ok(props)
    }

    /// Decodes the rare View declarations: `split` through `table_cell`, `chevron` and
    /// `focus_entry`.
    fn view_declarations(
        &self,
        object: &Object<'_>,
        present: Presence,
        props: &mut Props,
    ) -> Result<(), DecodeError> {
        if present.has(view::split) {
            props.split = Some(
                self.split(self.get(object, &self.keys.split)?)
                    .field("split")?,
            );
        }
        if present.has(view::split_pane) {
            props.split_pane = Some(
                self.split_pane(self.get(object, &self.keys.split_pane)?)
                    .field("split_pane")?,
            );
        }
        if present.has(view::outline_row) {
            props.outline_row = Some(
                self.outline_row(self.get(object, &self.keys.outline_row)?)
                    .field("outline_row")?,
            );
        }
        if present.has(view::table) {
            props.table = Some(
                self.table(self.get(object, &self.keys.table)?)
                    .field("table")?,
            );
        }
        if present.has(view::table_cell) {
            props.table_cell = Some(
                self.table_cell(self.get(object, &self.keys.table_cell)?)
                    .field("table_cell")?,
            );
        }
        if present.has(view::chevron) {
            props.chevron = Some(
                self.chevron(self.get(object, &self.keys.chevron)?)
                    .field("chevron")?,
            );
        }
        if present.has(view::focus_entry) {
            props.focus_entry =
                Some(focus_entry(self.get(object, &self.keys.focus_entry)?).field("focus_entry")?);
        }
        Ok(())
    }

    fn table(&self, value: Value<'_>) -> Result<tansy_core::Table, DecodeError> {
        scan_list! { table { alternating } }

        let (object, present) = self.scan(value, &table::keys(self.keys))?;
        let mut table = tansy_core::Table::default();
        if present.has(table::alternating) {
            table.alternating =
                boolean(self.get(&object, &self.keys.alternating)?).field("alternating")?;
        }
        Ok(table)
    }

    fn table_cell(&self, value: Value<'_>) -> Result<tansy_core::TableCell, DecodeError> {
        let object = self.fields(value, &[&self.keys.column])?;
        let column = list_integer(self.get(&object, &self.keys.column)?).field("column")?;
        tansy_core::TableCell::new(column)
            .map_err(|error| fail(error.into()))
            .field("column")
    }

    /// A `{direction?, color}` object: `color` is required, `direction` defaults to
    /// `down`.
    fn chevron(&self, value: Value<'_>) -> Result<tansy_core::Chevron, DecodeError> {
        scan_list! { chevron { direction, color } }

        let (object, present) = self.scan(value, &chevron::keys(self.keys))?;
        if present.lacks(chevron::color) {
            return Err(fail(Reason::MissingField)).field("color");
        }
        let direction = if present.has(chevron::direction) {
            chevron_direction(self.get(&object, &self.keys.direction)?).field("direction")?
        } else {
            tansy_core::ChevronDirection::Down
        };
        let color = self
            .color(self.get(&object, &self.keys.color)?)
            .field("color")?;
        Ok(tansy_core::Chevron { direction, color })
    }

    fn outline_row(&self, value: Value<'_>) -> Result<tansy_core::OutlineRow, DecodeError> {
        let object = self.fields(
            value,
            &[&self.keys.level, &self.keys.expandable, &self.keys.expanded],
        )?;
        let level = list_integer(self.get(&object, &self.keys.level)?).field("level")?;
        let expandable = boolean(self.get(&object, &self.keys.expandable)?).field("expandable")?;
        let expanded = boolean(self.get(&object, &self.keys.expanded)?).field("expanded")?;
        tansy_core::OutlineRow::new(level, expandable, expanded)
            .map_err(Reason::from)
            .map_err(fail)
    }

    fn drop(&self, value: Value<'_>) -> Result<tansy_core::Drop, DecodeError> {
        let object = self.fields(value, &[&self.keys.files])?;
        if !boolean(self.get(&object, &self.keys.files).field("files")?).field("files")? {
            return Err(fail(Reason::UnknownVariant)).field("files");
        }
        Ok(tansy_core::Drop { files: true })
    }

    fn focus_group(&self, value: Value<'_>) -> Result<FocusGroup, DecodeError> {
        scan_list! { focus_group { orientation, wrap, activation, columns } }

        let (object, present) = self.scan(value, &focus_group::keys(self.keys))?;
        let mut orientation = FocusGroupOrientation::default();
        let mut wrap = true;
        let mut activation = FocusGroupActivation::default();
        if present.has(focus_group::orientation) {
            orientation =
                (|| match text(self.get(&object, &self.keys.orientation)?, 32)?.as_str() {
                    "horizontal" => Ok(FocusGroupOrientation::Horizontal),
                    "vertical" => Ok(FocusGroupOrientation::Vertical),
                    "both" => Ok(FocusGroupOrientation::Both),
                    _ => Err(fail(Reason::UnknownVariant)),
                })()
                .field("orientation")?;
        }
        if present.has(focus_group::wrap) {
            wrap = boolean(self.get(&object, &self.keys.wrap).field("wrap")?).field("wrap")?;
        }
        if present.has(focus_group::activation) {
            activation = (|| match text(self.get(&object, &self.keys.activation)?, 32)?.as_str() {
                "manual" => Ok(FocusGroupActivation::Manual),
                "automatic" => Ok(FocusGroupActivation::Automatic),
                _ => Err(fail(Reason::UnknownVariant)),
            })()
            .field("activation")?;
        }
        let group = FocusGroup::new(orientation, wrap, activation);
        if present.lacks(focus_group::columns) {
            return Ok(group);
        }
        (|| {
            // Out-of-range integers share the range error with 0 and 1025.
            let columns = u16::try_from(integer(self.get(&object, &self.keys.columns)?)?)
                .map_err(|_| fail(tansy_core::FocusGroupError::ColumnsRange.into()))?;
            group
                .with_columns(columns)
                .map_err(|error| fail(error.into()))
        })()
        .field("columns")
    }

    /// Decodes the `accessibility` field, whose presence bit in the props shape's list
    /// is `key`, into its canonical form: an empty declaration is `None`.
    fn declaration(
        &mut self,
        object: &Object<'_>,
        present: Presence,
        key: Presence,
    ) -> Result<Option<Box<Accessibility>>, DecodeError> {
        if present.lacks(key) {
            return Ok(None);
        }
        let declaration = self
            .accessibility(
                self.get(object, &self.keys.accessibility)
                    .field("accessibility")?,
            )
            .field("accessibility")?;
        Ok((!declaration.is_empty()).then(|| Box::new(declaration)))
    }

    fn accessibility(&mut self, value: Value<'_>) -> Result<Accessibility, DecodeError> {
        scan_list! { accessibility { role, label, hint, hidden, state, tooltip, value, live } }

        let (object, present) = self.scan(value, &accessibility::keys(self.keys))?;
        let mut result = Accessibility::default();
        if present.has(accessibility::role) {
            result.role =
                Some(role(self.get(&object, &self.keys.role).field("role")?).field("role")?);
        }
        if present.has(accessibility::label) {
            result.label = self
                .accessibility_text(self.get(&object, &self.keys.label).field("label")?)
                .field("label")?;
        }
        if present.has(accessibility::hint) {
            result.hint = self
                .accessibility_text(self.get(&object, &self.keys.hint).field("hint")?)
                .field("hint")?;
        }
        if present.has(accessibility::hidden) {
            result.hidden =
                boolean(self.get(&object, &self.keys.hidden).field("hidden")?).field("hidden")?;
        }
        if present.has(accessibility::state) {
            result.state = self
                .accessibility_state(self.get(&object, &self.keys.state).field("state")?)
                .field("state")?;
        }
        if present.has(accessibility::tooltip) {
            result.tooltip = self
                .accessibility_text(self.get(&object, &self.keys.tooltip).field("tooltip")?)
                .field("tooltip")?;
        }
        if present.has(accessibility::value) {
            result.value = self
                .accessibility_value(self.get(&object, &self.keys.value).field("value")?)
                .field("value")?;
        }
        if present.has(accessibility::live) {
            result.live = Some(
                match text(self.get(&object, &self.keys.live).field("live")?, 16)
                    .field("live")?
                    .as_str()
                {
                    "polite" => tansy_core::AccessibilityLive::Polite,
                    "assertive" => tansy_core::AccessibilityLive::Assertive,
                    _ => return Err(fail(Reason::UnknownVariant)).field("live"),
                },
            );
        }
        Ok(result)
    }

    /// Decodes the bounded text and complete validated numeric range.
    fn accessibility_value(
        &mut self,
        value: Value<'_>,
    ) -> Result<Option<Box<AccessibilityValue>>, DecodeError> {
        scan_list! { accessibility_value { text, now, min, max } }

        let (object, present) = self.scan(value, &accessibility_value::keys(self.keys))?;
        let text = if present.has(accessibility_value::text) {
            self.accessibility_text(self.get(&object, &self.keys.text).field("text")?)
                .field("text")?
        } else {
            None
        };
        let now = if present.has(accessibility_value::now) {
            Some(number(self.get(&object, &self.keys.now).field("now")?).field("now")?)
        } else {
            None
        };
        let min = if present.has(accessibility_value::min) {
            Some(number(self.get(&object, &self.keys.min).field("min")?).field("min")?)
        } else {
            None
        };
        let max = if present.has(accessibility_value::max) {
            Some(number(self.get(&object, &self.keys.max).field("max")?).field("max")?)
        } else {
            None
        };
        AccessibilityValue::new(text, now, min, max)
            .map_err(|error| fail(Reason::AccessibilityValue(error)))
    }

    fn accessibility_state(&self, value: Value<'_>) -> Result<AccessibilityState, DecodeError> {
        scan_list! { accessibility_state { disabled, selected, checked, expanded, busy } }

        let (object, present) = self.scan(value, &accessibility_state::keys(self.keys))?;
        let mut result = AccessibilityState::default();
        if present.has(accessibility_state::disabled) {
            result.disabled = boolean(self.get(&object, &self.keys.disabled).field("disabled")?)
                .field("disabled")?;
        }
        if present.has(accessibility_state::selected) {
            result.selected = Some(
                boolean(self.get(&object, &self.keys.selected).field("selected")?)
                    .field("selected")?,
            );
        }
        if present.has(accessibility_state::checked) {
            result.checked = Some(
                checked(self.get(&object, &self.keys.checked).field("checked")?)
                    .field("checked")?,
            );
        }
        if present.has(accessibility_state::expanded) {
            result.expanded = Some(
                boolean(self.get(&object, &self.keys.expanded).field("expanded")?)
                    .field("expanded")?,
            );
        }
        if present.has(accessibility_state::busy) {
            result.busy =
                boolean(self.get(&object, &self.keys.busy).field("busy")?).field("busy")?;
        }
        Ok(result)
    }

    /// A label, hint, tooltip or value text: the length is checked against the per-string cap and the
    /// remaining batch text budget before the string is copied out of the engine.
    fn accessibility_text(
        &mut self,
        value: Value<'_>,
    ) -> Result<Option<AccessibilityText>, DecodeError> {
        let limit = MAX_ACCESSIBILITY_TEXT_BYTES.min(self.text_left);
        let string = text(value, limit).map_err(|mut error| {
            if matches!(error.reason, Reason::Budget(_)) {
                error.reason = Reason::Budget(if self.text_left < MAX_ACCESSIBILITY_TEXT_BYTES {
                    Budget::BatchTextBytes
                } else {
                    Budget::StringBytes
                });
            }
            error
        })?;
        self.text_left -= string.len();
        AccessibilityText::new(string).map_err(|error| fail(error.into()))
    }

    /// Decodes the keys every props shape shares. The `common` bits are valid on any
    /// shape declared `: common`; `scroll` and `list` are read with `view`'s bits, which
    /// holds because only `props` passes `Scrollable::Yes`, and it scans the `view`
    /// list. The reads stay here, between `hidden` and `focus_style`, because their
    /// order decides which bad field is reported first.
    fn common_props(
        &mut self,
        object: &Object<'_>,
        present: Presence,
        scrollable: Scrollable,
        focusable: bool,
    ) -> Result<Props, DecodeError> {
        let mut result = Props {
            focusable,
            ..Props::default()
        };
        if present.has(common::style) {
            result.style = self
                .style(self.get(object, &self.keys.style).field("style")?)
                .map(Into::into)
                .field("style")?;
        }
        if present.has(common::hover_style) {
            result.hover_style = self
                .overlay(
                    self.get(object, &self.keys.hover_style)
                        .field("hover_style")?,
                )
                .field("hover_style")?;
        }
        if present.has(common::pressed_style) {
            result.pressed_style = self
                .overlay(
                    self.get(object, &self.keys.pressed_style)
                        .field("pressed_style")?,
                )
                .field("pressed_style")?;
        }
        if present.has(common::press) {
            result.press =
                boolean(self.get(object, &self.keys.press).field("press")?).field("press")?;
        }
        if present.has(common::hidden) {
            result.hidden =
                boolean(self.get(object, &self.keys.hidden).field("hidden")?).field("hidden")?;
        }
        if matches!(scrollable, Scrollable::Yes) && present.has(view::scroll) {
            result.scroll =
                scroll(self.get(object, &self.keys.scroll).field("scroll")?).field("scroll")?;
        }
        if present.has(common::focus_style) {
            result.focus_style = self
                .overlay(
                    self.get(object, &self.keys.focus_style)
                        .field("focus_style")?,
                )
                .field("focus_style")?;
        }
        if present.has(common::focusable) {
            result.focusable = boolean(self.get(object, &self.keys.focusable).field("focusable")?)
                .field("focusable")?;
        }
        if matches!(scrollable, Scrollable::Yes) && present.has(view::list) {
            result.list = Some(
                self.list(self.get(object, &self.keys.list).field("list")?)
                    .field("list")?,
            );
        }
        Ok(result)
    }

    fn image_source(&mut self, value: Value<'_>) -> Result<tansy_core::ImageRequest, DecodeError> {
        scan_list! { image_source { bundle, file, data, dropped } }

        let object = self.fields(value, &[&self.keys.request, &self.keys.value])?;
        let request =
            tansy_core::ImageRequestId::new(integer(self.get(&object, &self.keys.request)?)?)
                .map_err(|error| fail(error.into()))?;
        let (source, present) = self.scan(
            self.get(&object, &self.keys.value)?,
            &image_source::keys(self.keys),
        )?;
        if present == image_source::dropped {
            let raw = integer(self.get(&source, &self.keys.dropped)?)?;
            let handle = u32::try_from(raw)
                .ok()
                .and_then(tansy_core::DroppedFileHandle::new)
                .ok_or_else(|| fail(Reason::Integer))?;
            return Ok(tansy_core::ImageRequest {
                request,
                value: tansy_core::ImageSource::Dropped(handle),
            });
        }
        let (key, cap) = match present {
            image_source::bundle => (&self.keys.bundle, tansy_core::MAX_IMAGE_PATH_BYTES),
            image_source::file => (&self.keys.file, tansy_core::MAX_IMAGE_PATH_BYTES),
            image_source::data => (&self.keys.data, tansy_core::MAX_IMAGE_DATA_BYTES),
            _ => return Err(fail(Reason::VariantCount)),
        };
        let source =
            text(self.get(&source, key)?, cap.min(self.image_left)).map_err(|mut error| {
                if matches!(error.reason, Reason::Budget(_)) {
                    error.reason = Reason::Budget(if self.image_left < cap {
                        Budget::BatchImageBytes
                    } else {
                        Budget::ImageBytes
                    });
                }
                error
            })?;
        self.image_left -= source.len();
        let value = match present {
            image_source::bundle => tansy_core::ImageSource::Bundle(source),
            image_source::file => tansy_core::ImageSource::File(source),
            _ => tansy_core::ImageSource::Data(source),
        };
        Ok(tansy_core::ImageRequest { request, value })
    }

    fn resize_mode(value: Value<'_>) -> Result<tansy_core::ResizeMode, DecodeError> {
        match text(value, 16)?.as_str() {
            "contain" => Ok(tansy_core::ResizeMode::Contain),
            "cover" => Ok(tansy_core::ResizeMode::Cover),
            "stretch" => Ok(tansy_core::ResizeMode::Stretch),
            "center" => Ok(tansy_core::ResizeMode::Center),
            _ => Err(fail(Reason::UnknownVariant)),
        }
    }

    fn slider(&mut self, value: Value<'_>) -> Result<tansy_core::SliderProps, DecodeError> {
        scan_list! {
            slider: common {
                style,
                hover_style,
                pressed_style,
                press,
                hidden,
                focus_style,
                focusable,
                accessibility,
                default_value,
                min,
                max,
                step,
                disabled,
                value_change,
                slide,
                track_color,
                fill_color,
                thumb_color,
                value,
            }
        }

        let (object, present) = self.scan(value, &slider::keys(self.keys))?;
        let mut result = tansy_core::SliderProps {
            props: self.common_props(&object, present, Scrollable::No, true)?,
            ..Default::default()
        };
        if present.has(slider::value) {
            result.value =
                Some(slider_number(self.get(&object, &self.keys.value)?).field("value")?);
        }
        result.props.accessibility = self.declaration(&object, present, slider::accessibility)?;
        if present.has(slider::default_value) {
            result.default_value = Some(
                slider_number(self.get(&object, &self.keys.default_value)?)
                    .field("default_value")?,
            );
        }
        if present.has(slider::min) {
            result.min = slider_number(self.get(&object, &self.keys.min)?).field("min")?;
        }
        if present.has(slider::max) {
            result.max = slider_number(self.get(&object, &self.keys.max)?).field("max")?;
        }
        if present.has(slider::step) {
            result.step = slider_step(self.get(&object, &self.keys.step)?).field("step")?;
        }
        if present.has(slider::disabled) {
            result.disabled = boolean(self.get(&object, &self.keys.disabled)?).field("disabled")?;
        }
        if present.has(slider::value_change) {
            result.value_change =
                boolean(self.get(&object, &self.keys.value_change)?).field("value_change")?;
        }
        if present.has(slider::slide) {
            result.slide = boolean(self.get(&object, &self.keys.slide)?).field("slide")?;
        }
        if present.has(slider::track_color) {
            result.track_color = Some(
                self.color(self.get(&object, &self.keys.track_color)?)
                    .field("track_color")?,
            );
        }
        if present.has(slider::fill_color) {
            result.fill_color = Some(
                self.color(self.get(&object, &self.keys.fill_color)?)
                    .field("fill_color")?,
            );
        }
        if present.has(slider::thumb_color) {
            result.thumb_color = Some(
                self.color(self.get(&object, &self.keys.thumb_color)?)
                    .field("thumb_color")?,
            );
        }
        Ok(result)
    }

    fn stepper(&mut self, value: Value<'_>) -> Result<tansy_core::StepperProps, DecodeError> {
        scan_list! {
            stepper: common {
                style,
                hover_style,
                pressed_style,
                press,
                hidden,
                focus_style,
                focusable,
                accessibility,
                default_value,
                min,
                max,
                step,
                disabled,
                value_change,
                wraps,
                autorepeat,
                value,
                date,
            }
        }

        let (object, present) = self.scan(value, &stepper::keys(self.keys))?;
        if present.has(stepper::press) {
            return Err(fail(Reason::UnknownField)).field("press");
        }
        let mut result = tansy_core::StepperProps {
            props: self.common_props(&object, present, Scrollable::No, true)?,
            ..Default::default()
        };
        if present.has(stepper::date) {
            result.date = Some(
                self.date_mode(self.get(&object, &self.keys.date)?)
                    .field("date")?,
            );
            result.min = -719_162.0;
            result.max = 2_932_896.0;
        }
        if present.has(stepper::value) {
            result.value =
                Some(slider_number(self.get(&object, &self.keys.value)?).field("value")?);
        }
        result.props.accessibility = self.declaration(&object, present, stepper::accessibility)?;
        if present.has(stepper::default_value) {
            result.default_value = Some(
                slider_number(self.get(&object, &self.keys.default_value)?)
                    .field("default_value")?,
            );
        }
        if present.has(stepper::min) {
            result.min = slider_number(self.get(&object, &self.keys.min)?).field("min")?;
        }
        if present.has(stepper::max) {
            result.max = slider_number(self.get(&object, &self.keys.max)?).field("max")?;
        }
        if present.has(stepper::step) {
            result.step = slider_step(self.get(&object, &self.keys.step)?).field("step")?;
            if result.step <= 0.0 {
                return Err(fail(Reason::UnknownVariant)).field("step");
            }
        }
        if present.has(stepper::disabled) {
            result.disabled = boolean(self.get(&object, &self.keys.disabled)?).field("disabled")?;
        }
        if present.has(stepper::value_change) {
            result.value_change =
                boolean(self.get(&object, &self.keys.value_change)?).field("value_change")?;
        }
        if present.has(stepper::wraps) {
            result.wraps = boolean(self.get(&object, &self.keys.wraps)?).field("wraps")?;
        }
        if present.has(stepper::autorepeat) {
            result.autorepeat =
                boolean(self.get(&object, &self.keys.autorepeat)?).field("autorepeat")?;
        }
        Ok(result)
    }

    fn date_mode(&mut self, value: Value<'_>) -> Result<Box<tansy_core::DateMode>, DecodeError> {
        scan_list! { date_mode { arrows } }

        let (object, present) = self.scan(value, &date_mode::keys(self.keys))?;
        Ok(Box::new(tansy_core::DateMode {
            arrows: if present.has(date_mode::arrows) {
                boolean(self.get(&object, &self.keys.arrows)?).field("arrows")?
            } else {
                true
            },
        }))
    }

    fn indicator(
        &mut self,
        value: Value<'_>,
    ) -> Result<tansy_core::ActivityIndicatorProps, DecodeError> {
        scan_list! {
            indicator: common {
                style,
                hover_style,
                pressed_style,
                press,
                hidden,
                focus_style,
                focusable,
                animating,
                accessibility,
            }
        }

        let (object, present) = self.scan(value, &indicator::keys(self.keys))?;
        let mut props = self.common_props(&object, present, Scrollable::No, false)?;
        props.accessibility = self.declaration(&object, present, indicator::accessibility)?;
        Ok(tansy_core::ActivityIndicatorProps {
            props,
            animating: if present.has(indicator::animating) {
                boolean(self.get(&object, &self.keys.animating)?).field("animating")?
            } else {
                true
            },
        })
    }

    fn image(&mut self, value: Value<'_>) -> Result<tansy_core::ImageProps, DecodeError> {
        scan_list! {
            image: common {
                style,
                hover_style,
                pressed_style,
                press,
                hidden,
                focus_style,
                focusable,
                source,
                resize_mode,
                load_start,
                load,
                error,
                accessibility,
                inactive_style,
            }
        }

        let (object, present) = self.scan(value, &image::keys(self.keys))?;
        if present.lacks(image::source) {
            return Err(fail(Reason::MissingField)).field("source");
        }
        let mut props = self.common_props(&object, present, Scrollable::No, false)?;
        props.accessibility = self.declaration(&object, present, image::accessibility)?;
        self.inactive_style(&object, present, image::inactive_style, &mut props)?;
        Ok(tansy_core::ImageProps {
            props,
            source: std::sync::Arc::new(
                self.image_source(self.get(&object, &self.keys.source)?)
                    .field("source")?,
            ),
            resize_mode: if present.has(image::resize_mode) {
                Self::resize_mode(self.get(&object, &self.keys.resize_mode)?)?
            } else {
                tansy_core::ResizeMode::default()
            },
            load_start: present.has(image::load_start)
                && boolean(self.get(&object, &self.keys.load_start)?)?,
            load: present.has(image::load) && boolean(self.get(&object, &self.keys.load)?)?,
            error: present.has(image::error) && boolean(self.get(&object, &self.keys.error)?)?,
        })
    }

    fn input(&mut self, value: Value<'_>) -> Result<tansy_core::TextInputProps, DecodeError> {
        scan_list! {
            input: common {
                style,
                hover_style,
                pressed_style,
                press,
                hidden,
                focus_style,
                focusable,
                default_value,
                placeholder,
                editable,
                max_length_utf16,
                value,
                change_text,
                submit,
                accessibility,
                multiline,
                combobox,
                inactive_style,
            }
        }

        let (object, present) = self.scan(value, &input::keys(self.keys))?;
        let mut props = self.common_props(&object, present, Scrollable::No, true)?;
        props.accessibility = self.declaration(&object, present, input::accessibility)?;
        self.inactive_style(&object, present, input::inactive_style, &mut props)?;
        let mut result = tansy_core::TextInputProps {
            props,
            ..tansy_core::TextInputProps::default()
        };
        if present.has(input::default_value) {
            result.default_value = self
                .raw(
                    self.get(&object, &self.keys.default_value)
                        .field("default_value")?,
                )
                .field("default_value")?;
        }
        if present.has(input::placeholder) {
            result.placeholder = self
                .raw(
                    self.get(&object, &self.keys.placeholder)
                        .field("placeholder")?,
                )
                .field("placeholder")?;
        }
        if present.has(input::editable) {
            result.editable = boolean(self.get(&object, &self.keys.editable).field("editable")?)
                .field("editable")?;
        }
        if present.has(input::max_length_utf16) {
            result.max_length_utf16 = Some(
                usize::try_from(
                    integer(
                        self.get(&object, &self.keys.max_length_utf16)
                            .field("max_length_utf16")?,
                    )
                    .field("max_length_utf16")?,
                )
                .map_err(|_| fail(Reason::Integer))
                .field("max_length_utf16")?,
            );
        }
        if present.has(input::value) {
            result.value = Some(
                self.raw(self.get(&object, &self.keys.value).field("value")?)
                    .field("value")?,
            );
        }
        if present.has(input::change_text) {
            result.change_text = boolean(
                self.get(&object, &self.keys.change_text)
                    .field("change_text")?,
            )
            .field("change_text")?;
        }
        if present.has(input::submit) {
            result.submit =
                boolean(self.get(&object, &self.keys.submit).field("submit")?).field("submit")?;
        }
        if present.has(input::multiline) {
            result.multiline = Some(
                self.multiline(self.get(&object, &self.keys.multiline)?)
                    .field("multiline")?,
            );
        }
        if present.has(input::combobox) {
            result.combobox = Some(
                self.combobox(self.get(&object, &self.keys.combobox)?)
                    .field("combobox")?,
            );
        }
        Ok(result)
    }

    fn combobox(&mut self, value: Value<'_>) -> Result<Box<tansy_core::Combobox>, DecodeError> {
        scan_list! { combobox { list, button } }

        let (object, present) = self.scan(value, &combobox::keys(self.keys))?;
        Ok(Box::new(tansy_core::Combobox {
            list: if present.has(combobox::list) {
                Some(id(self.get(&object, &self.keys.list)?).field("list")?)
            } else {
                None
            },
            button: if present.has(combobox::button) {
                Some(id(self.get(&object, &self.keys.button)?).field("button")?)
            } else {
                None
            },
        }))
    }

    fn multiline(&mut self, value: Value<'_>) -> Result<tansy_core::Multiline, DecodeError> {
        scan_list! { multiline { enter, min_lines, max_lines } }

        let (object, present) = self.scan(value, &multiline::keys(self.keys))?;
        let enter = if present.lacks(multiline::enter) {
            tansy_core::InputEnter::Newline
        } else {
            match text(self.get(&object, &self.keys.enter).field("enter")?, 16)
                .field("enter")?
                .as_str()
            {
                "newline" => tansy_core::InputEnter::Newline,
                "submit" => tansy_core::InputEnter::Submit,
                _ => return Err(fail(Reason::UnknownVariant)),
            }
        };
        let minimum = if present.lacks(multiline::min_lines) {
            1
        } else {
            integer(self.get(&object, &self.keys.min_lines).field("min_lines")?)
                .field("min_lines")?
        };
        let maximum = if present.lacks(multiline::max_lines) {
            None
        } else {
            Some(
                integer(self.get(&object, &self.keys.max_lines).field("max_lines")?)
                    .field("max_lines")?,
            )
        };
        tansy_core::Multiline::new(enter, minimum, maximum)
            .map_err(|error| fail(Reason::Multiline(error)))
    }

    /// Exact variant shapes keep live and serde decoding in agreement.
    fn layer(&self, value: Value<'_>) -> Result<Layer, DecodeError> {
        scan_list! { layer { modal, popover, sheet } }

        let (object, present) = self.scan(value, &layer::keys(self.keys))?;
        match present {
            layer::modal => self
                .modal_layer(self.get(&object, &self.keys.modal)?)
                .map(Layer::Modal)
                .field("modal"),
            layer::popover => self
                .popover_layer(self.get(&object, &self.keys.popover)?)
                .map(Layer::Popover)
                .field("popover"),
            layer::sheet => self
                .sheet_layer(self.get(&object, &self.keys.sheet)?)
                .map(Layer::Sheet)
                .field("sheet"),
            _ => Err(fail(Reason::VariantCount)),
        }
    }

    fn popover_anchor(&self, value: Value<'_>) -> Result<PopoverAnchor, DecodeError> {
        scan_list! { popover_anchor { node, point } }

        let (object, present) = self.scan(value, &popover_anchor::keys(self.keys))?;
        match present {
            popover_anchor::node => id(self.get(&object, &self.keys.node)?)
                .map(PopoverAnchor::Node)
                .field("node"),
            popover_anchor::point => {
                let (point, length) = self
                    .array(self.get(&object, &self.keys.point)?, 2)
                    .field("point")?;
                if length != 2 {
                    return Err(fail(Reason::TupleLength(length)));
                }
                Ok(PopoverAnchor::Point([
                    finite(point.get(0_u32).map_err(engine)?)
                        .index(0)
                        .field("point")?,
                    finite(point.get(1_u32).map_err(engine)?)
                        .index(1)
                        .field("point")?,
                ]))
            }
            _ => Err(fail(Reason::VariantCount)),
        }
    }

    fn popover_layer(&self, value: Value<'_>) -> Result<PopoverLayer, DecodeError> {
        scan_list! {
            popover_layer {
                anchor,
                side,
                align,
                offset,
                match_width,
                navigation,
                initial_focus,
            }
        }

        let (object, present) = self.scan(value, &popover_layer::keys(self.keys))?;
        let anchor = self
            .popover_anchor(self.get(&object, &self.keys.anchor).field("anchor")?)
            .field("anchor")?;
        let mut result = PopoverLayer {
            anchor,
            side: PopoverSide::default(),
            align: PopoverAlign::default(),
            offset: NonNegative::ZERO,
            match_width: false,
            navigation: PopoverNavigation::default(),
            initial_focus: PopoverInitialFocus::default(),
        };
        if present.has(popover_layer::side) {
            result.side =
                popover_side(self.get(&object, &self.keys.side).field("side")?).field("side")?;
        }
        if present.has(popover_layer::align) {
            result.align = popover_align(self.get(&object, &self.keys.align).field("align")?)
                .field("align")?;
        }
        if present.has(popover_layer::offset) {
            result.offset = nonnegative(self.get(&object, &self.keys.offset)?).field("offset")?;
        }
        if present.has(popover_layer::match_width) {
            result.match_width =
                boolean(self.get(&object, &self.keys.match_width)?).field("match_width")?;
        }
        if present.has(popover_layer::navigation) {
            result.navigation = popover_navigation(
                self.get(&object, &self.keys.navigation)
                    .field("navigation")?,
            )
            .field("navigation")?;
        }
        if present.has(popover_layer::initial_focus) {
            result.initial_focus = popover_initial_focus(
                self.get(&object, &self.keys.initial_focus)
                    .field("initial_focus")?,
            )
            .field("initial_focus")?;
        }
        Ok(result)
    }

    fn sheet_layer(&self, value: Value<'_>) -> Result<tansy_core::SheetLayer, DecodeError> {
        scan_list! { sheet_layer { open } }

        let (object, present) = self.scan(value, &sheet_layer::keys(self.keys))?;
        let mut result = tansy_core::SheetLayer::default();
        if present.has(sheet_layer::open) {
            result.open = boolean(self.get(&object, &self.keys.open)?).field("open")?;
        }
        Ok(result)
    }

    fn modal_layer(&self, value: Value<'_>) -> Result<ModalLayer, DecodeError> {
        scan_list! { modal_layer { animation, open } }

        let (object, present) = self.scan(value, &modal_layer::keys(self.keys))?;
        let mut result = ModalLayer::default();
        if present.has(modal_layer::animation) {
            result.animation =
                layer_animation(self.get(&object, &self.keys.animation)?).field("animation")?;
        }
        if present.has(modal_layer::open) {
            result.open = boolean(self.get(&object, &self.keys.open)?).field("open")?;
        }
        Ok(result)
    }

    fn list(&self, value: Value<'_>) -> Result<Box<ListConfig>, DecodeError> {
        scan_list! {
            list {
                axis,
                item_extent,
                overscan,
                estimated_item_extent,
                windowed,
                row_metadata,
                reorder,
                selection,
                outline,
            }
        }

        let (object, present) = self.scan(value, &list::keys(self.keys))?;
        let axis = match text(self.get(&object, &self.keys.axis).field("axis")?, 32)?.as_str() {
            "vertical" => ListAxis::Vertical,
            "horizontal" => ListAxis::Horizontal,
            _ => return Err(fail(Reason::UnknownVariant)),
        };
        let extent = match (
            present.has(list::item_extent),
            present.has(list::estimated_item_extent),
        ) {
            (true, false) => tansy_core::ListExtent::Fixed(
                ItemExtent::new(number(
                    self.get(&object, &self.keys.item_extent)
                        .field("item_extent")?,
                )?)
                .map_err(Reason::from)
                .map_err(fail)
                .field("item_extent")?,
            ),
            (false, true) => tansy_core::ListExtent::Estimated(
                tansy_core::EstimatedItemExtent::new(number(
                    self.get(&object, &self.keys.estimated_item_extent)
                        .field("estimated_item_extent")?,
                )?)
                .map_err(Reason::from)
                .map_err(fail)
                .field("estimated_item_extent")?,
            ),
            _ => return Err(fail(Reason::VariantCount)),
        };
        let overscan = if present.has(list::overscan) {
            Some(
                Overscan::new(number(
                    self.get(&object, &self.keys.overscan).field("overscan")?,
                )?)
                .map_err(Reason::from)
                .map_err(fail)
                .field("overscan")?,
            )
        } else {
            None
        };
        let selection = if present.has(list::selection) {
            Some(
                self.selection_config(self.get(&object, &self.keys.selection)?)
                    .field("selection")?,
            )
        } else {
            None
        };
        Ok(Box::new(ListConfig {
            outline: if present.has(list::outline) {
                if !boolean(self.get(&object, &self.keys.outline)?).field("outline")? {
                    return Err(fail(Reason::UnknownVariant)).field("outline");
                }
                true
            } else {
                false
            },
            selection,
            row_metadata: if present.has(list::row_metadata) {
                self.metadata(self.get(&object, &self.keys.row_metadata)?)
                    .field("row_metadata")?
            } else {
                tansy_core::ListMetadata::default()
            },
            windowed: if present.has(list::windowed) {
                if !boolean(self.get(&object, &self.keys.windowed)?).field("windowed")? {
                    return Err(fail(Reason::UnknownVariant)).field("windowed");
                }
                true
            } else {
                false
            },
            reorder: if present.has(list::reorder) {
                if !boolean(self.get(&object, &self.keys.reorder)?).field("reorder")? {
                    return Err(fail(Reason::UnknownVariant)).field("reorder");
                }
                true
            } else {
                false
            },
            axis,
            extent,
            overscan,
        }))
    }

    fn metadata(&self, value: Value<'_>) -> Result<tansy_core::ListMetadata, DecodeError> {
        scan_list! { metadata { index, kind, sticky } }

        let (array, length) = self.array(value, tansy_core::MAX_LIST_METADATA_ENTRIES)?;
        let remaining = self
            .metadata_left
            .get()
            .checked_sub(length)
            .ok_or_else(|| fail(Reason::Budget(Budget::BatchListMetadataEntries)))?;
        self.metadata_left.set(remaining);
        let mut entries = Vec::with_capacity(length);
        for position in 0..length {
            let decode = || {
                let position_u32 = u32::try_from(position).map_err(|_| fail(Reason::Integer))?;
                let (object, present) = self.scan(
                    array.get(position_u32).map_err(engine)?,
                    &metadata::keys(self.keys),
                )?;
                let index = list_integer(self.get(&object, &self.keys.index)?).field("index")?;
                let kind =
                    match text(self.get(&object, &self.keys.kind).field("kind")?, 32)?.as_str() {
                        "item" => tansy_core::ListRowKind::Item,
                        "header" => tansy_core::ListRowKind::Header,
                        "decoration" => tansy_core::ListRowKind::Decoration,
                        _ => return Err(fail(Reason::UnknownVariant)).field("kind"),
                    };
                let sticky = if present.has(metadata::sticky) {
                    if !boolean(self.get(&object, &self.keys.sticky)?).field("sticky")? {
                        return Err(fail(Reason::UnknownVariant)).field("sticky");
                    }
                    true
                } else {
                    false
                };
                tansy_core::ListRowMetadata::new(index, kind, sticky)
                    .map_err(Reason::from)
                    .map_err(fail)
            };
            entries.push(decode().index(position)?);
        }
        tansy_core::ListMetadata::new(&entries)
            .map_err(Reason::from)
            .map_err(fail)
    }

    /// A state or drop overlay: `style` enforces map-only decoding.
    fn overlay(&self, value: Value<'_>) -> Result<Overlay, DecodeError> {
        self.style(value).map(Overlay::new)
    }

    /// Decodes the inactive-window overlay (v53) when `key`, its presence bit in the
    /// shape's scan list, is set; View, Text, `TextInput` and Image each list the key.
    fn inactive_style(
        &self,
        object: &Object<'_>,
        present: Presence,
        key: Presence,
        props: &mut Props,
    ) -> Result<(), DecodeError> {
        if present.has(key) {
            props.inactive_style = self
                .overlay(self.get(object, &self.keys.inactive_style)?)
                .field("inactive_style")?;
        }
        Ok(())
    }

    fn patch<T>(
        &mut self,
        value: Value<'_>,
        decode: impl FnOnce(&mut Self, Value<'_>) -> Result<T, DecodeError>,
    ) -> Result<Patch<T>, DecodeError> {
        if value.is_string() {
            return match text(value, 32)?.as_str() {
                "keep" => Ok(Patch::Keep),
                "reset" => Ok(Patch::Reset),
                _ => Err(fail(Reason::UnknownVariant)),
            };
        }
        let object = self.fields(value, &[&self.keys.set])?;
        Ok(Patch::Set(
            decode(self, self.get(&object, &self.keys.set).field("set")?).field("set")?,
        ))
    }

    /// The inactive-window overlay patch (v53); absence keeps it.
    fn inactive_style_patch(
        &mut self,
        object: &Object<'_>,
        present: Presence,
    ) -> Result<Patch<Overlay>, DecodeError> {
        if present.lacks(props_patch::inactive_style) {
            return Ok(Patch::Keep);
        }
        self.patch(
            self.get(object, &self.keys.inactive_style)?,
            |decoder, value| decoder.overlay(value),
        )
        .field("inactive_style")
    }

    fn props_patch(&mut self, value: Value<'_>) -> Result<PropsPatch, DecodeError> {
        let (object, present) = self.scan(value, &props_patch::keys(self.keys))?;
        let mut result = self.common_props_patch(&object, present)?;
        if present.has(props_patch::window_drag) {
            result.window_drag = self
                .patch(self.get(&object, &self.keys.window_drag)?, |_, value| {
                    true_only(value)
                })
                .field("window_drag")?;
        }
        let stepper = tansy_core::StepperPatch {
            date: if present.has(props_patch::date) {
                self.patch(self.get(&object, &self.keys.date)?, Decoder::date_mode)
                    .field("date")?
            } else {
                Patch::Keep
            },
            wraps: if present.has(props_patch::wraps) {
                self.patch(self.get(&object, &self.keys.wraps)?, |_, value| {
                    boolean(value)
                })
                .field("wraps")?
            } else {
                Patch::Keep
            },
            autorepeat: if present.has(props_patch::autorepeat) {
                self.patch(self.get(&object, &self.keys.autorepeat)?, |_, value| {
                    boolean(value)
                })
                .field("autorepeat")?
            } else {
                Patch::Keep
            },
        };
        self.slider_patch(&object, present, &mut result)?;
        if !stepper.is_keep() {
            result.slider.get_or_insert_with(Box::default).stepper = Some(Box::new(stepper));
        }
        result.image = self.image_patch(&object, present)?;
        result.layer = self.layer_patch(&object, present)?;
        if present.has(props_patch::focus_group) {
            result.focus_group = self
                .patch(
                    self.get(&object, &self.keys.focus_group)
                        .field("focus_group")?,
                    |decoder, value| decoder.focus_group(value),
                )
                .field("focus_group")?;
        }
        if present.has(props_patch::drop) {
            result.drop = self
                .patch(
                    self.get(&object, &self.keys.drop).field("drop")?,
                    |decoder, value| decoder.drop(value),
                )
                .field("drop")?;
        }
        if present.has(props_patch::drop_style) {
            result.drop_style = self
                .patch(
                    self.get(&object, &self.keys.drop_style)
                        .field("drop_style")?,
                    |decoder, value| decoder.overlay(value),
                )
                .field("drop_style")?;
        }
        if present.has(props_patch::selected_style) {
            result.selected_style = self
                .patch(
                    self.get(&object, &self.keys.selected_style)?,
                    |decoder, value| decoder.overlay(value),
                )
                .field("selected_style")?;
        }
        if present.has(props_patch::number_of_lines) {
            result.number_of_lines = self
                .patch(
                    self.get(&object, &self.keys.number_of_lines)?,
                    |_, value| number_of_lines(value),
                )
                .field("number_of_lines")?;
        }
        if present.has(props_patch::ellipsize_mode) {
            result.ellipsize_mode = self
                .patch(self.get(&object, &self.keys.ellipsize_mode)?, |_, value| {
                    ellipsize_mode(value)
                })
                .field("ellipsize_mode")?;
        }
        self.view_declarations_patch(&object, present, &mut result)?;
        result.context_menu = self.context_menu_patch(&object, present)?;
        if present.has(props_patch::selectable) {
            result.selectable = self
                .patch(
                    self.get(&object, &self.keys.selectable)
                        .field("selectable")?,
                    |_, value| boolean(value),
                )
                .field("selectable")?;
        }
        Ok(result)
    }

    /// Decodes the rare View declaration patches: `split` through `outline_row`,
    /// `table`, `table_cell`, `chevron` and `focus_entry`.
    fn view_declarations_patch(
        &mut self,
        object: &Object<'_>,
        present: Presence,
        result: &mut PropsPatch,
    ) -> Result<(), DecodeError> {
        if present.has(props_patch::split) {
            result.split = self
                .patch(self.get(object, &self.keys.split)?, |decoder, value| {
                    decoder.split(value)
                })
                .field("split")?;
        }
        if present.has(props_patch::split_pane) {
            result.split_pane = self
                .patch(
                    self.get(object, &self.keys.split_pane)?,
                    |decoder, value| decoder.split_pane(value),
                )
                .field("split_pane")?;
        }
        if present.has(props_patch::outline_row) {
            result.outline_row = self
                .patch(
                    self.get(object, &self.keys.outline_row)?,
                    |decoder, value| decoder.outline_row(value),
                )
                .field("outline_row")?;
        }
        if present.has(props_patch::table) {
            result.table = self
                .patch(self.get(object, &self.keys.table)?, |decoder, value| {
                    decoder.table(value)
                })
                .field("table")?;
        }
        if present.has(props_patch::table_cell) {
            result.table_cell = self
                .patch(
                    self.get(object, &self.keys.table_cell)?,
                    |decoder, value| decoder.table_cell(value),
                )
                .field("table_cell")?;
        }
        if present.has(props_patch::chevron) {
            result.chevron = self
                .patch(self.get(object, &self.keys.chevron)?, |decoder, value| {
                    decoder.chevron(value)
                })
                .field("chevron")?;
        }
        if present.has(props_patch::focus_entry) {
            result.focus_entry = self
                .patch(self.get(object, &self.keys.focus_entry)?, |_, value| {
                    focus_entry(value)
                })
                .field("focus_entry")?;
        }
        Ok(())
    }

    /// The `context_menu` patch; absence keeps it.
    fn context_menu_patch(
        &mut self,
        object: &Object<'_>,
        present: Presence,
    ) -> Result<Patch<bool>, DecodeError> {
        if present.lacks(props_patch::context_menu) {
            return Ok(Patch::Keep);
        }
        self.patch(
            self.get(object, &self.keys.context_menu)
                .field("context_menu")?,
            |_, value| boolean(value),
        )
        .field("context_menu")
    }

    /// The `layer` patch. Explicit "keep" means no change and allocates nothing, as the
    /// serde wire normalises it.
    fn layer_patch(
        &mut self,
        object: &Object<'_>,
        present: Presence,
    ) -> Result<Option<Box<Patch<Layer>>>, DecodeError> {
        if present.lacks(props_patch::layer) {
            return Ok(None);
        }
        let update = self
            .patch(
                self.get(object, &self.keys.layer).field("layer")?,
                |decoder, value| decoder.layer(value),
            )
            .field("layer")?;
        Ok((update != Patch::Keep).then(|| Box::new(update)))
    }

    fn common_props_patch(
        &mut self,
        object: &Object<'_>,
        present: Presence,
    ) -> Result<PropsPatch, DecodeError> {
        let mut result = PropsPatch::default();
        if present.has(props_patch::style) {
            result.style = self
                .patch(
                    self.get(object, &self.keys.style).field("style")?,
                    |decoder, value| decoder.style(value).map(Into::into),
                )
                .field("style")?;
        }
        if present.has(props_patch::hover_style) {
            result.hover_style = self
                .patch(
                    self.get(object, &self.keys.hover_style)
                        .field("hover_style")?,
                    |decoder, value| decoder.overlay(value),
                )
                .field("hover_style")?;
        }
        if present.has(props_patch::pressed_style) {
            result.pressed_style = self
                .patch(
                    self.get(object, &self.keys.pressed_style)
                        .field("pressed_style")?,
                    |decoder, value| decoder.overlay(value),
                )
                .field("pressed_style")?;
        }
        if present.has(props_patch::press) {
            result.press = self
                .patch(
                    self.get(object, &self.keys.press).field("press")?,
                    |_, value| boolean(value),
                )
                .field("press")?;
        }
        if present.has(props_patch::hidden) {
            result.hidden = self
                .patch(
                    self.get(object, &self.keys.hidden).field("hidden")?,
                    |_, value| boolean(value),
                )
                .field("hidden")?;
        }
        if present.has(props_patch::list) {
            let update = self
                .patch(
                    self.get(object, &self.keys.list).field("list")?,
                    |decoder, value| decoder.list(value),
                )
                .field("list")?;
            result.list = match update {
                Patch::Keep => None,
                Patch::Reset => Some(Box::new(Patch::Reset)),
                Patch::Set(config) => Some(Box::new(Patch::Set(*config))),
            };
        }
        if present.has(props_patch::scroll) {
            result.scroll = self
                .patch(
                    self.get(object, &self.keys.scroll).field("scroll")?,
                    |_, value| scroll(value),
                )
                .field("scroll")?;
        }
        if present.has(props_patch::focus_style) {
            result.focus_style = self
                .patch(
                    self.get(object, &self.keys.focus_style)
                        .field("focus_style")?,
                    |decoder, value| decoder.overlay(value),
                )
                .field("focus_style")?;
        }
        if present.has(props_patch::focusable) {
            result.focusable = self
                .patch(
                    self.get(object, &self.keys.focusable).field("focusable")?,
                    |_, value| boolean(value),
                )
                .field("focusable")?;
        }
        if present.has(props_patch::accessibility) {
            let update = self
                .patch(
                    self.get(object, &self.keys.accessibility)
                        .field("accessibility")?,
                    Decoder::accessibility,
                )
                .field("accessibility")?;
            // Explicit "keep" means no change; normalise as the serde wire does.
            result.accessibility = (update != Patch::Keep).then(|| Box::new(update));
        }
        if present.has(props_patch::animating) {
            result.animating = self
                .patch(self.get(object, &self.keys.animating)?, |_, value| {
                    boolean(value)
                })
                .field("animating")?;
        }
        result.inactive_style = self.inactive_style_patch(object, present)?;
        Ok(result)
    }

    fn slider_patch(
        &mut self,
        object: &Object<'_>,
        present: Presence,
        result: &mut PropsPatch,
    ) -> Result<(), DecodeError> {
        let mut slider = tansy_core::SliderPatch::default();
        let mut input_default = Patch::Keep;
        let input_present = present.without(props_patch::default_value.union(props_patch::value));
        let input_value = self.slider_value_patch(object, present, &mut slider)?;
        self.slider_default_patch(object, present, &mut slider, &mut input_default)?;
        if present.has(props_patch::min) {
            slider.min = self
                .patch(self.get(object, &self.keys.min)?, |_, value| {
                    slider_number(value)
                })
                .field("min")?;
        }
        if present.has(props_patch::max) {
            slider.max = self
                .patch(self.get(object, &self.keys.max)?, |_, value| {
                    slider_number(value)
                })
                .field("max")?;
        }
        if present.has(props_patch::step) {
            slider.step = self
                .patch(self.get(object, &self.keys.step)?, |_, value| {
                    slider_step(value)
                })
                .field("step")?;
        }
        if present.has(props_patch::disabled) {
            slider.disabled = self
                .patch(self.get(object, &self.keys.disabled)?, |_, value| {
                    boolean(value)
                })
                .field("disabled")?;
        }
        if present.has(props_patch::value_change) {
            slider.value_change = self
                .patch(self.get(object, &self.keys.value_change)?, |_, value| {
                    boolean(value)
                })
                .field("value_change")?;
        }
        if present.has(props_patch::slide) {
            slider.slide = self
                .patch(self.get(object, &self.keys.slide)?, |_, value| {
                    boolean(value)
                })
                .field("slide")?;
        }
        if present.has(props_patch::track_color) {
            slider.track_color = self
                .patch(
                    self.get(object, &self.keys.track_color)?,
                    |decoder, value| decoder.color(value),
                )
                .field("track_color")?;
        }
        if present.has(props_patch::fill_color) {
            slider.fill_color = self
                .patch(
                    self.get(object, &self.keys.fill_color)?,
                    |decoder, value| decoder.color(value),
                )
                .field("fill_color")?;
        }
        if present.has(props_patch::thumb_color) {
            slider.thumb_color = self
                .patch(
                    self.get(object, &self.keys.thumb_color)?,
                    |decoder, value| decoder.color(value),
                )
                .field("thumb_color")?;
        }
        result.slider = (!slider.is_keep()).then(|| Box::new(slider));
        result.input = self.input_patch(object, input_present)?;
        if input_value != Patch::Keep {
            result
                .input
                .get_or_insert_with(|| Box::new(TextInputPatch::default()))
                .value = input_value;
        }
        if input_default != Patch::Keep {
            result
                .input
                .get_or_insert_with(|| Box::new(TextInputPatch::default()))
                .default_value = input_default;
        }
        Ok(())
    }

    fn slider_value_patch(
        &mut self,
        object: &Object<'_>,
        present: Presence,
        slider: &mut tansy_core::SliderPatch,
    ) -> Result<Patch<String>, DecodeError> {
        let mut input_value = Patch::Keep;
        if present.has(props_patch::value) {
            let update = self
                .patch(self.get(object, &self.keys.value)?, |decoder, value| {
                    if value.is_number() {
                        Ok(SliderDefault::Number(slider_number(value)?))
                    } else {
                        decoder.raw(value).map(SliderDefault::Text)
                    }
                })
                .field("value")?;
            match update {
                Patch::Keep => {}
                Patch::Reset => input_value = Patch::Reset,
                Patch::Set(SliderDefault::Number(number)) => slider.value = Patch::Set(number),
                Patch::Set(SliderDefault::Text(text)) => input_value = Patch::Set(text),
            }
        }
        Ok(input_value)
    }

    fn slider_default_patch(
        &mut self,
        object: &Object<'_>,
        present: Presence,
        slider: &mut tansy_core::SliderPatch,
        input_default: &mut Patch<String>,
    ) -> Result<(), DecodeError> {
        if present.has(props_patch::default_value) {
            let value = self
                .get(object, &self.keys.default_value)
                .field("default_value")?;
            let update = self
                .patch(value, |decoder, value| {
                    if value.is_number() {
                        Ok(SliderDefault::Number(slider_number(value)?))
                    } else {
                        decoder.raw(value).map(SliderDefault::Text)
                    }
                })
                .field("default_value")?;
            match update {
                Patch::Keep => {}
                Patch::Reset => *input_default = Patch::Reset,
                Patch::Set(SliderDefault::Number(number)) => {
                    slider.default_value = Patch::Set(number);
                }
                Patch::Set(SliderDefault::Text(text)) => *input_default = Patch::Set(text),
            }
        }
        Ok(())
    }

    fn image_patch(
        &mut self,
        object: &Object<'_>,
        present: Presence,
    ) -> Result<Option<Box<tansy_core::ImagePatch>>, DecodeError> {
        let mut image = tansy_core::ImagePatch::default();
        if present.has(props_patch::source) {
            image.source = self.patch(self.get(object, &self.keys.source)?, |decoder, value| {
                decoder.image_source(value)
            })?;
        }
        if present.has(props_patch::resize_mode) {
            image.resize_mode = self
                .patch(self.get(object, &self.keys.resize_mode)?, |_, value| {
                    Self::resize_mode(value)
                })?;
        }
        if present.has(props_patch::load_start) {
            image.load_start = self
                .patch(self.get(object, &self.keys.load_start)?, |_, value| {
                    boolean(value)
                })?;
        }
        if present.has(props_patch::load) {
            image.load = self.patch(self.get(object, &self.keys.load)?, |_, value| {
                boolean(value)
            })?;
        }
        if present.has(props_patch::error) {
            image.error = self.patch(self.get(object, &self.keys.error)?, |_, value| {
                boolean(value)
            })?;
        }
        Ok((!image.is_keep()).then(|| Box::new(image)))
    }

    /// Decodes the flat input-only fields of a props patch into the boxed group, or
    /// `None` when none of them changes anything. Allocates only when one is present.
    fn input_patch(
        &mut self,
        object: &Object<'_>,
        present: Presence,
    ) -> Result<Option<Box<TextInputPatch>>, DecodeError> {
        const INPUT_KEYS: Presence = props_patch::default_value
            .union(props_patch::placeholder)
            .union(props_patch::editable)
            .union(props_patch::max_length_utf16)
            .union(props_patch::value)
            .union(props_patch::change_text)
            .union(props_patch::submit)
            .union(props_patch::multiline)
            .union(props_patch::combobox);
        if present.lacks(INPUT_KEYS) {
            return Ok(None);
        }
        let mut result = TextInputPatch::default();
        if present.has(props_patch::default_value) {
            result.default_value = self
                .patch(
                    self.get(object, &self.keys.default_value)
                        .field("default_value")?,
                    Decoder::raw,
                )
                .field("default_value")?;
        }
        if present.has(props_patch::placeholder) {
            result.placeholder = self
                .patch(
                    self.get(object, &self.keys.placeholder)
                        .field("placeholder")?,
                    Decoder::raw,
                )
                .field("placeholder")?;
        }
        if present.has(props_patch::editable) {
            result.editable = self
                .patch(
                    self.get(object, &self.keys.editable).field("editable")?,
                    |_, value| boolean(value),
                )
                .field("editable")?;
        }
        if present.has(props_patch::max_length_utf16) {
            result.max_length_utf16 = self
                .patch(
                    self.get(object, &self.keys.max_length_utf16)
                        .field("max_length_utf16")?,
                    |_, value| usize::try_from(integer(value)?).map_err(|_| fail(Reason::Integer)),
                )
                .field("max_length_utf16")?;
        }
        if present.has(props_patch::value) {
            result.value = self
                .patch(
                    self.get(object, &self.keys.value).field("value")?,
                    Decoder::raw,
                )
                .field("value")?;
        }
        if present.has(props_patch::change_text) {
            result.change_text = self
                .patch(
                    self.get(object, &self.keys.change_text)
                        .field("change_text")?,
                    |_, value| boolean(value),
                )
                .field("change_text")?;
        }
        if present.has(props_patch::submit) {
            result.submit = self
                .patch(
                    self.get(object, &self.keys.submit).field("submit")?,
                    |_, value| boolean(value),
                )
                .field("submit")?;
        }
        if present.has(props_patch::multiline) {
            result.multiline = self
                .patch(self.get(object, &self.keys.multiline)?, Decoder::multiline)
                .field("multiline")?;
        }
        if present.has(props_patch::combobox) {
            result.combobox = self
                .patch(self.get(object, &self.keys.combobox)?, Decoder::combobox)
                .field("combobox")?;
        }
        // Explicit "keep" fields mean no change; normalise as the serde wire does.
        Ok((!result.is_keep()).then(|| Box::new(result)))
    }

    fn length(&self, value: Value<'_>) -> Result<Length, DecodeError> {
        scan_list! { length { points, percent } }

        if value.is_string() {
            return if text(value, 32)? == "auto" {
                Ok(Length::Auto)
            } else {
                Err(fail(Reason::UnknownVariant))
            };
        }
        let (object, present) = self.scan(value, &length::keys(self.keys))?;
        match present {
            length::points => Ok(Length::Points(
                nonnegative(self.get(&object, &self.keys.points).field("points")?)
                    .field("points")?,
            )),
            length::percent => Ok(Length::Percent(
                nonnegative(self.get(&object, &self.keys.percent).field("percent")?)
                    .field("percent")?,
            )),
            _ => Err(fail(Reason::VariantCount)),
        }
    }

    fn signed_length(&self, value: Value<'_>) -> Result<SignedLength, DecodeError> {
        scan_list! { signed_length { points, percent } }

        if value.is_string() {
            return if text(value, 32)? == "auto" {
                Ok(SignedLength::Auto)
            } else {
                Err(fail(Reason::UnknownVariant))
            };
        }
        let (object, present) = self.scan(value, &signed_length::keys(self.keys))?;
        match present {
            signed_length::points => Ok(SignedLength::Points(
                finite(self.get(&object, &self.keys.points).field("points")?).field("points")?,
            )),
            signed_length::percent => Ok(SignedLength::Percent(
                finite(self.get(&object, &self.keys.percent).field("percent")?).field("percent")?,
            )),
            _ => Err(fail(Reason::VariantCount)),
        }
    }

    fn tuple<T>(
        &self,
        value: Value<'_>,
        decode: impl Fn(Value<'_>) -> Result<T, DecodeError>,
    ) -> Result<[T; 4], DecodeError> {
        let (object, length) = self.array(value, 4)?;
        if length != 4 {
            return Err(fail(Reason::TupleLength(length)));
        }
        let item = |index: u32| decode(object.get(index).map_err(engine)?).index(index as usize);
        Ok([item(0)?, item(1)?, item(2)?, item(3)?])
    }

    fn color(&self, value: Value<'_>) -> Result<Color, DecodeError> {
        self.tuple(value, |value| {
            u8::try_from(integer(value)?).map_err(|_| fail(Reason::Integer))
        })
        .map(Color::from)
    }

    fn padding(&self, value: Value<'_>) -> Result<Edges<NonNegative>, DecodeError> {
        self.tuple(value, nonnegative).map(Edges::from)
    }

    fn margin(&self, value: Value<'_>) -> Result<Edges, DecodeError> {
        self.tuple(value, finite).map(Edges::from)
    }

    fn inset(&self, value: Value<'_>) -> Result<Edges<SignedLength>, DecodeError> {
        self.tuple(value, |edge| self.signed_length(edge))
            .map(Edges::from)
    }

    // Keep the complete fixed schema together, read in scan-list order.
    #[allow(clippy::too_many_lines)]
    fn style(&self, value: Value<'_>) -> Result<Style, DecodeError> {
        scan_list! {
            style {
                direction,
                justify,
                align,
                gap,
                padding,
                margin,
                width,
                height,
                min_width,
                min_height,
                max_width,
                max_height,
                basis,
                grow,
                shrink,
                border_width,
                border_radius,
                font_size,
                line_height,
                background,
                border_color,
                color,
                opacity,
                font_weight,
                text_align,
                overflow,
                cursor,
                transition_duration,
                transition_easing,
                position,
                inset,
            }
        }

        let (object, present) = self.scan(value, &style::keys(self.keys))?;
        let mut result = Style::default();
        if present.has(style::direction) {
            result.direction = Some(
                direction(self.get(&object, &self.keys.direction).field("direction")?)
                    .field("direction")?,
            );
        }
        if present.has(style::justify) {
            result.justify = Some(
                justify(self.get(&object, &self.keys.justify).field("justify")?)
                    .field("justify")?,
            );
        }
        if present.has(style::align) {
            result.align =
                Some(align(self.get(&object, &self.keys.align).field("align")?).field("align")?);
        }
        if present.has(style::gap) {
            result.gap =
                Some(nonnegative(self.get(&object, &self.keys.gap).field("gap")?).field("gap")?);
        }
        if present.has(style::padding) {
            result.padding = Some(
                self.padding(self.get(&object, &self.keys.padding).field("padding")?)
                    .field("padding")?,
            );
        }
        if present.has(style::margin) {
            result.margin = Some(
                self.margin(self.get(&object, &self.keys.margin).field("margin")?)
                    .field("margin")?,
            );
        }
        if present.has(style::width) {
            result.width = Some(
                self.length(self.get(&object, &self.keys.width).field("width")?)
                    .field("width")?,
            );
        }
        if present.has(style::height) {
            result.height = Some(
                self.length(self.get(&object, &self.keys.height).field("height")?)
                    .field("height")?,
            );
        }
        if present.has(style::min_width) {
            result.min_width = Some(
                self.length(self.get(&object, &self.keys.min_width).field("min_width")?)
                    .field("min_width")?,
            );
        }
        if present.has(style::min_height) {
            result.min_height = Some(
                self.length(
                    self.get(&object, &self.keys.min_height)
                        .field("min_height")?,
                )
                .field("min_height")?,
            );
        }
        if present.has(style::max_width) {
            result.max_width = Some(
                self.length(self.get(&object, &self.keys.max_width).field("max_width")?)
                    .field("max_width")?,
            );
        }
        if present.has(style::max_height) {
            result.max_height = Some(
                self.length(
                    self.get(&object, &self.keys.max_height)
                        .field("max_height")?,
                )
                .field("max_height")?,
            );
        }
        if present.has(style::basis) {
            result.basis = Some(
                self.length(self.get(&object, &self.keys.basis).field("basis")?)
                    .field("basis")?,
            );
        }
        if present.has(style::grow) {
            result.grow =
                Some(nonnegative(self.get(&object, &self.keys.grow).field("grow")?).field("grow")?);
        }
        if present.has(style::shrink) {
            result.shrink = Some(
                nonnegative(self.get(&object, &self.keys.shrink).field("shrink")?)
                    .field("shrink")?,
            );
        }
        if present.has(style::border_width) {
            result.border_width = Some(
                nonnegative(
                    self.get(&object, &self.keys.border_width)
                        .field("border_width")?,
                )
                .field("border_width")?,
            );
        }
        if present.has(style::border_radius) {
            result.border_radius = Some(
                nonnegative(
                    self.get(&object, &self.keys.border_radius)
                        .field("border_radius")?,
                )
                .field("border_radius")?,
            );
        }
        if present.has(style::font_size) {
            result.font_size = Some(
                nonnegative(self.get(&object, &self.keys.font_size).field("font_size")?)
                    .field("font_size")?,
            );
        }
        if present.has(style::line_height) {
            result.line_height = Some(
                nonnegative(
                    self.get(&object, &self.keys.line_height)
                        .field("line_height")?,
                )
                .field("line_height")?,
            );
        }
        if present.has(style::background) {
            result.background = Some(
                self.color(
                    self.get(&object, &self.keys.background)
                        .field("background")?,
                )
                .field("background")?,
            );
        }
        if present.has(style::border_color) {
            result.border_color = Some(
                self.color(
                    self.get(&object, &self.keys.border_color)
                        .field("border_color")?,
                )
                .field("border_color")?,
            );
        }
        if present.has(style::color) {
            result.color = Some(
                self.color(self.get(&object, &self.keys.color).field("color")?)
                    .field("color")?,
            );
        }
        if present.has(style::opacity) {
            result.opacity = Some(
                opacity(self.get(&object, &self.keys.opacity).field("opacity")?)
                    .field("opacity")?,
            );
        }
        if present.has(style::font_weight) {
            result.font_weight = Some(
                font_weight(
                    self.get(&object, &self.keys.font_weight)
                        .field("font_weight")?,
                )
                .field("font_weight")?,
            );
        }
        if present.has(style::text_align) {
            result.text_align = Some(
                text_align(
                    self.get(&object, &self.keys.text_align)
                        .field("text_align")?,
                )
                .field("text_align")?,
            );
        }
        if present.has(style::overflow) {
            result.overflow = Some(
                overflow(self.get(&object, &self.keys.overflow).field("overflow")?)
                    .field("overflow")?,
            );
        }
        if present.has(style::cursor) {
            result.cursor = Some(
                cursor(self.get(&object, &self.keys.cursor).field("cursor")?).field("cursor")?,
            );
        }
        if present.has(style::transition_duration) {
            result.transition_duration = Some(
                transition_duration(
                    self.get(&object, &self.keys.transition_duration)
                        .field("transition_duration")?,
                )
                .field("transition_duration")?,
            );
        }
        if present.has(style::transition_easing) {
            result.transition_easing = Some(
                transition_easing(
                    self.get(&object, &self.keys.transition_easing)
                        .field("transition_easing")?,
                )
                .field("transition_easing")?,
            );
        }
        if present.has(style::position) {
            result.position = Some(
                position(self.get(&object, &self.keys.position).field("position")?)
                    .field("position")?,
            );
        }
        if present.has(style::inset) {
            result.inset = Some(
                self.inset(self.get(&object, &self.keys.inset).field("inset")?)
                    .field("inset")?,
            );
        }
        Ok(result)
    }
}

fn transition_duration(value: Value<'_>) -> Result<TransitionDuration, DecodeError> {
    TransitionDuration::new(number(value)?).map_err(|error| fail(Reason::Range(error)))
}

fn transition_easing(value: Value<'_>) -> Result<TransitionEasing, DecodeError> {
    match text(value, 32)?.as_str() {
        "linear" => Ok(TransitionEasing::Linear),
        "ease_in" => Ok(TransitionEasing::EaseIn),
        "ease_out" => Ok(TransitionEasing::EaseOut),
        "ease_in_out" => Ok(TransitionEasing::EaseInOut),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn split_thickness(value: Value<'_>) -> Result<tansy_core::SplitThickness, DecodeError> {
    tansy_core::SplitThickness::new(number(value)?).map_err(|error| fail(error.into()))
}

fn split_priority(value: Value<'_>) -> Result<tansy_core::SplitPriority, DecodeError> {
    let value = u16::try_from(integer(value)?).map_err(|_| fail(Reason::Integer))?;
    tansy_core::SplitPriority::new(value).map_err(|error| fail(error.into()))
}

fn divider_drag(value: Value<'_>) -> Result<tansy_core::DividerDrag, DecodeError> {
    match text(value, 32)?.as_str() {
        "adjacent" => Ok(tansy_core::DividerDrag::Adjacent),
        "last" => Ok(tansy_core::DividerDrag::Last),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn chevron_direction(value: Value<'_>) -> Result<tansy_core::ChevronDirection, DecodeError> {
    match text(value, 32)?.as_str() {
        "down" => Ok(tansy_core::ChevronDirection::Down),
        "up_down" => Ok(tansy_core::ChevronDirection::UpDown),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn direction(value: Value<'_>) -> Result<Direction, DecodeError> {
    match text(value, 32)?.as_str() {
        "row" => Ok(Direction::Row),
        "column" => Ok(Direction::Column),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn justify(value: Value<'_>) -> Result<Justify, DecodeError> {
    match text(value, 32)?.as_str() {
        "start" => Ok(Justify::Start),
        "center" => Ok(Justify::Center),
        "end" => Ok(Justify::End),
        "space_between" => Ok(Justify::SpaceBetween),
        "space_around" => Ok(Justify::SpaceAround),
        "space_evenly" => Ok(Justify::SpaceEvenly),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn align(value: Value<'_>) -> Result<Align, DecodeError> {
    match text(value, 32)?.as_str() {
        "start" => Ok(Align::Start),
        "center" => Ok(Align::Center),
        "end" => Ok(Align::End),
        "stretch" => Ok(Align::Stretch),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn font_weight(value: Value<'_>) -> Result<FontWeight, DecodeError> {
    match text(value, 32)?.as_str() {
        "normal" => Ok(FontWeight::Normal),
        "medium" => Ok(FontWeight::Medium),
        "semibold" => Ok(FontWeight::Semibold),
        "bold" => Ok(FontWeight::Bold),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn position(value: Value<'_>) -> Result<Position, DecodeError> {
    match text(value, 32)?.as_str() {
        "relative" => Ok(Position::Relative),
        "absolute" => Ok(Position::Absolute),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn overflow(value: Value<'_>) -> Result<Overflow, DecodeError> {
    match text(value, 32)?.as_str() {
        "visible" => Ok(Overflow::Visible),
        "hidden" => Ok(Overflow::Hidden),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn cursor(value: Value<'_>) -> Result<Cursor, DecodeError> {
    match text(value, 32)?.as_str() {
        "default" => Ok(Cursor::Default),
        "pointer" => Ok(Cursor::Pointer),
        "text" => Ok(Cursor::Text),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn scroll(value: Value<'_>) -> Result<Scroll, DecodeError> {
    match text(value, 32)?.as_str() {
        "none" => Ok(Scroll::None),
        "vertical" => Ok(Scroll::Vertical),
        "horizontal" => Ok(Scroll::Horizontal),
        "both" => Ok(Scroll::Both),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn layer_animation(value: Value<'_>) -> Result<LayerAnimation, DecodeError> {
    match text(value, 32)?.as_str() {
        "none" => Ok(LayerAnimation::None),
        "fade" => Ok(LayerAnimation::Fade),
        "slide" => Ok(LayerAnimation::Slide),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn popover_side(value: Value<'_>) -> Result<PopoverSide, DecodeError> {
    match text(value, 32)?.as_str() {
        "top" => Ok(PopoverSide::Top),
        "bottom" => Ok(PopoverSide::Bottom),
        "left" => Ok(PopoverSide::Left),
        "right" => Ok(PopoverSide::Right),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn popover_align(value: Value<'_>) -> Result<PopoverAlign, DecodeError> {
    match text(value, 32)?.as_str() {
        "start" => Ok(PopoverAlign::Start),
        "center" => Ok(PopoverAlign::Center),
        "end" => Ok(PopoverAlign::End),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn popover_navigation(value: Value<'_>) -> Result<PopoverNavigation, DecodeError> {
    match text(value, 32)?.as_str() {
        "menu" => Ok(PopoverNavigation::Menu),
        "tab" => Ok(PopoverNavigation::Tab),
        "none" => Ok(PopoverNavigation::None),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn popover_initial_focus(value: Value<'_>) -> Result<PopoverInitialFocus, DecodeError> {
    match text(value, 32)?.as_str() {
        "first" => Ok(PopoverInitialFocus::First),
        "checked" => Ok(PopoverInitialFocus::Checked),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn role(value: Value<'_>) -> Result<AccessibilityRole, DecodeError> {
    match text(value, 32)?.as_str() {
        "none" => Ok(AccessibilityRole::None),
        "button" => Ok(AccessibilityRole::Button),
        "link" => Ok(AccessibilityRole::Link),
        "text" => Ok(AccessibilityRole::Text),
        "header" => Ok(AccessibilityRole::Header),
        "image" => Ok(AccessibilityRole::Image),
        "checkbox" => Ok(AccessibilityRole::CheckBox),
        "switch" => Ok(AccessibilityRole::Switch),
        "radio" => Ok(AccessibilityRole::Radio),
        "radiogroup" => Ok(AccessibilityRole::RadioGroup),
        "tab" => Ok(AccessibilityRole::Tab),
        "tablist" => Ok(AccessibilityRole::TabList),
        "tabpanel" => Ok(AccessibilityRole::TabPanel),
        "list" => Ok(AccessibilityRole::List),
        "menu" => Ok(AccessibilityRole::Menu),
        "menuitem" => Ok(AccessibilityRole::MenuItem),
        "menuitemcheckbox" => Ok(AccessibilityRole::MenuItemCheckBox),
        "menuitemradio" => Ok(AccessibilityRole::MenuItemRadio),
        "toolbar" => Ok(AccessibilityRole::Toolbar),
        "alert" => Ok(AccessibilityRole::Alert),
        "textbox" => Ok(AccessibilityRole::TextBox),
        "searchbox" => Ok(AccessibilityRole::SearchBox),
        "dialog" => Ok(AccessibilityRole::Dialog),
        "alertdialog" => Ok(AccessibilityRole::AlertDialog),
        "combobox" => Ok(AccessibilityRole::ComboBox),
        "progressbar" => Ok(AccessibilityRole::ProgressBar),
        "grid" => Ok(AccessibilityRole::Grid),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn checked(value: Value<'_>) -> Result<Checked, DecodeError> {
    if let Some(value) = value.as_bool() {
        return Ok(if value { Checked::True } else { Checked::False });
    }
    if !value.is_string() {
        return Err(fail(Reason::Type("boolean or \"mixed\"")));
    }
    match text(value, 32)?.as_str() {
        "mixed" => Ok(Checked::Mixed),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn text_align(value: Value<'_>) -> Result<TextAlign, DecodeError> {
    match text(value, 32)?.as_str() {
        "start" => Ok(TextAlign::Start),
        "center" => Ok(TextAlign::Center),
        "end" => Ok(TextAlign::End),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

pub(crate) fn acknowledgement(
    value: Value<'_>,
    keys: &Keys,
) -> Result<Acknowledgement, DecodeError> {
    let decoder = Decoder {
        keys,
        text_left: 0,
        image_left: 0,
        metadata_left: std::cell::Cell::new(0),
    };
    let object = decoder
        .fields(value, &[&keys.version])
        .field("acknowledge")?;
    Ok(Acknowledgement {
        version: version(decoder.get(&object, &keys.version)?)
            .field("version")
            .field("acknowledge")?,
    })
}

pub(crate) fn batch(value: Value<'_>, keys: &Keys) -> Result<Batch, DecodeError> {
    let mut decoder = Decoder {
        keys,
        text_left: MAX_BATCH_TEXT_BYTES,
        image_left: tansy_core::MAX_BATCH_IMAGE_BYTES,
        metadata_left: std::cell::Cell::new(tansy_core::MAX_BATCH_LIST_METADATA_ENTRIES),
    };
    let object = decoder.fields(value, &[&keys.version, &keys.ops])?;
    let version = version(decoder.get(&object, &keys.version)?).field("version")?;
    let (array, length) = decoder
        .array(decoder.get(&object, &keys.ops)?, MAX_OPS)
        .field("ops")?;
    let mut ops = Vec::with_capacity(length);
    for index in 0..length {
        let index_u32 = u32::try_from(index).map_err(|_| fail(Reason::Integer))?;
        ops.push(
            decoder
                .op(array.get(index_u32).map_err(engine)?)
                .index(index)
                .field("ops")?,
        );
    }
    Ok(Batch { version, ops })
}

enum SliderDefault {
    Text(String),
    Number(f64),
}

fn slider_number(value: Value<'_>) -> Result<f64, DecodeError> {
    tansy_core::slider::validate_number(number(value)?).map_err(|error| fail(error.into()))
}

fn slider_step(value: Value<'_>) -> Result<f64, DecodeError> {
    let value = slider_number(value)?;
    if value < 0.0 {
        return Err(fail(
            tansy_core::ValueError::BelowMinimum {
                value,
                minimum: 0.0,
            }
            .into(),
        ));
    }
    Ok(value)
}

fn list_integer(value: Value<'_>) -> Result<u32, DecodeError> {
    u32::try_from(integer(value)?).map_err(|_| fail(Reason::Integer))
}

// Retain engine strings during preflight: every length is bounded before any
// display payload is copied into Rust-owned strings.
fn alert_string<'js>(
    value: Value<'js>,
    limit: usize,
    total: &mut usize,
) -> Result<rquickjs::String<'js>, DecodeError> {
    let string = value
        .into_string()
        .ok_or_else(|| fail(Reason::Type("string")))?;
    let length = string.clone().to_cstring().map_err(engine)?.len();
    if length > limit || length > tansy_core::MAX_ALERT_PAYLOAD_BYTES - *total {
        return Err(fail(Reason::Budget(Budget::StringBytes)));
    }
    *total += length;
    Ok(string)
}

fn alert_copy(string: &rquickjs::String<'_>, label: bool) -> Result<String, DecodeError> {
    // Checked UTF-8 conversion rejects QuickJS's encoded lone surrogates.
    let text = string.to_string().map_err(engine)?;
    if text.contains('\0') {
        return Err(fail(Reason::Alert(tansy_core::AlertValidationError::Nul)));
    }
    if label && (text.is_empty() || text.contains(['\r', '\n'])) {
        return Err(fail(Reason::Alert(tansy_core::AlertValidationError::Label)));
    }
    Ok(text)
}

struct AlertButtonInput<'js> {
    text: rquickjs::String<'js>,
    style: tansy_core::AlertButtonStyle,
}

/// Decodes only bounded owned data; never emits a request or mutates the tree.
pub(crate) fn alert(
    value: Value<'_>,
    keys: &Keys,
    request_id: tansy_core::AlertRequestId,
) -> Result<tansy_core::AlertRequest, DecodeError> {
    scan_list! { alert { root, title, buttons, level, message } }

    const REQUIRED: Presence = alert::root
        .union(alert::title)
        .union(alert::buttons)
        .union(alert::level);
    let decoder = Decoder {
        keys,
        text_left: 0,
        image_left: 0,
        metadata_left: std::cell::Cell::new(0),
    };
    let (object, present) = decoder.alert_object(value, &alert::keys(keys))?;
    if !present.has_all(REQUIRED) {
        return Err(fail(Reason::MissingField));
    }
    let root = id(decoder.get(&object, &keys.root)?).field("root")?;
    let level = match text(decoder.get(&object, &keys.level)?, 32)?.as_str() {
        "info" => tansy_core::AlertLevel::Info,
        "warning" => tansy_core::AlertLevel::Warning,
        "critical" => tansy_core::AlertLevel::Critical,
        _ => return Err(fail(Reason::UnknownVariant)).field("level"),
    };
    let mut total = 0;
    let title = alert_string(
        decoder.get(&object, &keys.title)?,
        tansy_core::MAX_ALERT_TITLE_BYTES,
        &mut total,
    )
    .field("title")?;
    let message = if present.has(alert::message) {
        Some(
            alert_string(
                decoder.get(&object, &keys.message)?,
                tansy_core::MAX_ALERT_MESSAGE_BYTES,
                &mut total,
            )
            .field("message")?,
        )
    } else {
        None
    };
    let inputs = decoder
        .alert_buttons(decoder.get(&object, &keys.buttons)?, &mut total)
        .field("buttons")?;
    // All input reads and aggregate bounds precede native display-string copying.
    let title = alert_copy(&title, false).field("title")?;
    let message = message
        .as_ref()
        .map(|message| alert_copy(message, false))
        .transpose()
        .field("message")?
        .filter(|message| !message.is_empty());
    if title.is_empty() && message.is_none() {
        return Err(fail(Reason::Alert(
            tansy_core::AlertValidationError::EmptyContent,
        )));
    }
    let buttons = inputs
        .iter()
        .map(|input| {
            Ok(tansy_core::AlertButton {
                text: alert_copy(&input.text, true)?,
                style: input.style,
            })
        })
        .collect::<Result<_, DecodeError>>()?;
    Ok(tansy_core::AlertRequest {
        id: request_id,
        root,
        title,
        message,
        buttons,
        level,
    })
}

impl Decoder<'_> {
    fn alert_buttons<'js>(
        &self,
        buttons_value: Value<'js>,
        total: &mut usize,
    ) -> Result<Vec<AlertButtonInput<'js>>, DecodeError> {
        scan_list! { alert_button { text, style } }

        let keys = self.keys;

        let is_array: bool = keys
            .array_is_array
            .clone()
            .restore(buttons_value.ctx())
            .map_err(engine)?
            .call((buttons_value.clone(),))
            .map_err(engine)?;
        if !is_array {
            return Err(fail(Reason::Type("array"))).field("buttons");
        }
        let buttons = buttons_value
            .into_object()
            .ok_or_else(|| fail(Reason::Type("array")))?;
        let length = usize::try_from(integer(self.get(&buttons, &keys.length)?)?)
            .map_err(|_| fail(Reason::Integer))?;
        if length == 0 || length > tansy_core::MAX_ALERT_BUTTONS {
            return Err(fail(Reason::Alert(
                tansy_core::AlertValidationError::ButtonCount,
            )));
        }
        let mut inputs = Vec::with_capacity(length);
        let mut cancel = false;
        for index in 0..length {
            let index_u32 = u32::try_from(index).map_err(|_| fail(Reason::Integer))?;
            let (button, fields) = self
                .alert_object(
                    buttons.get(index_u32).map_err(engine)?,
                    &alert_button::keys(keys),
                )
                .index(index)
                .field("buttons")?;
            if fields.lacks(alert_button::text) {
                return Err(fail(Reason::MissingField));
            }
            let style = if fields.lacks(alert_button::style) {
                tansy_core::AlertButtonStyle::Default
            } else {
                match text(self.get(&button, &keys.style)?, 32)?.as_str() {
                    "default" => tansy_core::AlertButtonStyle::Default,
                    "cancel" if !cancel => {
                        cancel = true;
                        tansy_core::AlertButtonStyle::Cancel
                    }
                    "cancel" => {
                        return Err(fail(Reason::Alert(
                            tansy_core::AlertValidationError::CancelCount,
                        )));
                    }
                    "destructive" => {
                        return Err(fail(Reason::Alert(
                            tansy_core::AlertValidationError::Destructive,
                        )));
                    }
                    _ => return Err(fail(Reason::UnknownVariant)),
                }
            };
            inputs.push(AlertButtonInput {
                text: alert_string(
                    self.get(&button, &keys.text)?,
                    tansy_core::MAX_ALERT_LABEL_BYTES,
                    total,
                )
                .index(index)
                .field("buttons")?,
                style,
            });
        }

        Ok(inputs)
    }

    fn alert_object<'js>(
        &self,
        value: Value<'js>,
        allowed: &[&Persistent<Atom<'static>>],
    ) -> Result<(Object<'js>, Presence), DecodeError> {
        let is_array: bool = self
            .keys
            .array_is_array
            .clone()
            .restore(value.ctx())
            .map_err(engine)?
            .call((value.clone(),))
            .map_err(engine)?;
        if is_array {
            return Err(fail(Reason::Type("object")));
        }
        self.scan(value, allowed)
    }
}

fn menu_label(value: Value<'_>, bytes: &mut usize) -> Result<String, DecodeError> {
    let label = text(value, 256usize.min(65_536usize.saturating_sub(*bytes)))?;
    *bytes += label.len();
    Ok(label)
}

fn number_of_lines(value: Value<'_>) -> Result<std::num::NonZeroU16, DecodeError> {
    let value = u16::try_from(integer(value)?).map_err(|_| fail(Reason::Integer))?;
    std::num::NonZeroU16::new(value).ok_or_else(|| fail(Reason::Integer))
}

fn ellipsize_mode(value: Value<'_>) -> Result<tansy_core::EllipsizeMode, DecodeError> {
    use tansy_core::EllipsizeMode;
    match text(value, 32)?.as_str() {
        "tail" => Ok(EllipsizeMode::Tail),
        "middle" => Ok(EllipsizeMode::Middle),
        "head" => Ok(EllipsizeMode::Head),
        "clip" => Ok(EllipsizeMode::Clip),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn true_only(value: Value<'_>) -> Result<bool, DecodeError> {
    if boolean(value)? {
        Ok(true)
    } else {
        Err(fail(Reason::UnknownVariant))
    }
}

#[cfg(test)]
mod scroll_tests {
    #[test]
    fn scroll_numbers_preserve_bounds_and_error_paths() -> Result<(), Box<dyn std::error::Error>> {
        use super::{Keys, batch};
        use tansy_core::Op;
        let runtime = rquickjs::Runtime::new()?;
        let context = rquickjs::Context::full(&runtime)?;
        context.with(|ctx| -> Result<(), Box<dyn std::error::Error>> {
            let keys = Keys::new(&ctx)?;
            for target in [
                "index:-0,view_position:-0,view_offset:-0",
                "offset:-0",
                "offset:2**50",
                "index:2**24-1,view_position:1,view_offset:-(2**24)",
                "end:true",
            ] {
                let source = format!(
                    "({{version:{},ops:[{{op:'scroll_list',id:65536,{target}}}]}})",
                    tansy_core::PROTOCOL_VERSION
                );
                let decoded = batch(ctx.eval(source)?, &keys)?;
                assert!(matches!(decoded.ops.first(), Some(Op::ScrollList(_))));
            }
            for value in ["NaN", "Infinity", "-Infinity", "undefined", "null"] {
                for (target, field) in [
                    (format!("index:{value}"), "index"),
                    (format!("index:0,view_position:{value}"), "view_position"),
                    (format!("index:0,view_offset:{value}"), "view_offset"),
                    (format!("offset:{value}"), "offset"),
                ] {
                    let source = format!(
                        "({{version:{},ops:[{{op:'scroll_list',id:65536,{target}}}]}})",
                        tansy_core::PROTOCOL_VERSION
                    );
                    let decoded = batch(ctx.eval(source)?, &keys);
                    assert!(decoded.is_err(), "{target}");
                    if let Err(error) = decoded {
                        assert!(
                            error.to_string().contains(&format!("ops[0].{field}")),
                            "{error}"
                        );
                    }
                }
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod menu_tests {
    #[test]
    fn menu_live_bounds_and_hostile_values() -> Result<(), Box<dyn std::error::Error>> {
        use super::{Keys, batch};
        let runtime = rquickjs::Runtime::new()?;
        let context = rquickjs::Context::full(&runtime)?;
        context.with(|ctx| -> Result<(), Box<dyn std::error::Error>> {
            let keys = Keys::new(&ctx)?;
            for (menu, accepted) in [
                ("null", true),
                ("{app_items:[],menus:[]}", true),
                ("{app_items:[{item:17,label:'New',shortcut:{key:'n',mods:['cmd']}}],menus:[{standard:'edit'}]}", true),
                ("{app_items:Array.from({length:1000},(_,item)=>({item,label:'x'})),menus:[]}", true),
                ("{app_items:Array.from({length:1001},(_,item)=>({item,label:'x'})),menus:[]}", false),
                ("{app_items:Array.from({length:10000},(_,item)=>({item,label:'x'})),menus:[]}", false),
                ("{app_items:[],menus:Array.from({length:16},()=>({standard:'edit'}))}", true),
                ("{app_items:[],menus:Array.from({length:17},()=>({standard:'edit'}))}", false),
                ("{app_items:[{item:1,label:'x'.repeat(256)}],menus:[]}", true),
                ("{app_items:[{item:1,label:'x'.repeat(257)}],menus:[]}", false),
                ("{app_items:[{item:1,label:'x'.repeat(1000000)}],menus:[]}", false),
                ("{app_items:[{item:1,label:'x',shortcut:{key:'q',mods:['cmd']}}],menus:[]}", false),
                ("{app_items:[{item:1,label:'x'},{item:1,label:'y'}],menus:[]}", false),
                ("{app_items:[{item:1,label:'x',checked:undefined}],menus:[]}", false),
                ("{app_items:[{role:'stale'}],menus:[]}", false),
                ("{app_items:[{item:9007199254740992,label:'x'}],menus:[]}", false),
                ("(()=>{let item={item:1,label:'x'};for(let depth=0;depth<50;depth++)item={label:'sub',items:[item]};return {app_items:[item],menus:[]}})()", false),
                ("(()=>{let item={label:'cycle',items:[]};item.items.push(item);return {app_items:[item],menus:[]}})()", false),
            ] {
                let source = format!("({{version:{},ops:[{{op:'menu_bar',root:0,menu:{menu}}}]}})", tansy_core::PROTOCOL_VERSION);
                assert_eq!(batch(ctx.eval(source)?, &keys).is_ok(), accepted, "{menu}");
            }
            Ok(())
        })
    }
}
