use dekto_core::{
    Accessibility, AccessibilityRole, AccessibilityState, AccessibilityText, AccessibilityValue,
    Acknowledgement, Batch, Checked, Color, Finite, FocusGroup, FocusGroupActivation,
    FocusGroupOrientation, ItemExtent, Kind, Layer, Length, ListAxis, ListConfig,
    MAX_ACCESSIBILITY_TEXT_BYTES, MAX_BATCH_TEXT_BYTES, MAX_OPS, MAX_TEXT_BYTES, ModalLayer,
    NodeId, NonNegative, Op, Overlay, Overscan, Patch, PopoverAlign, PopoverAnchor,
    PopoverInitialFocus, PopoverLayer, PopoverNavigation, PopoverSide, Props, PropsPatch, Scroll,
    SignedLength, TextInputPatch, TextSelection, ValueError, editing::Utf16Offset,
};
use rquickjs::{Atom, Ctx, Object, Persistent, Value};

// Paths the host bench resolves too: it includes this file with `#[path]`.
#[path = "decode/style_values.rs"]
mod style_values;

use style_values::direction;

#[path = "decode/layer_values.rs"]
mod layer_values;

use layer_values::{
    layer_animation, popover_align, popover_initial_focus, popover_navigation, popover_side,
};

#[path = "decode/split_values.rs"]
mod split_values;

use split_values::{divider_drag, split_priority, split_thickness};

#[path = "decode/accessibility_values.rs"]
mod accessibility_values;

use accessibility_values::role;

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

    /// How many keys are present.
    const fn count(self) -> u32 {
        self.0.count_ones()
    }
}

/// Declares the scan list of one object shape: a module holding its keys in scan order
/// (`keys`, the slice `scan` takes), one `Presence` constant per key, named after it,
/// whose bit is the key's place in the list, and in its `field` module one `Field`
/// per key, under the same name, that pairs the bit with the key's atom and its name.
/// All come from the one list, so inserting a key cannot re-map another key's bit and
/// no `Field` can pair one key's bit with another key's atom or name. A repeated key
/// is a duplicate definition and a list wider than the mask fails const evaluation, so
/// no two keys share a bit. `name: prefix { .. }` also checks at compile time that the
/// list begins with every key of `prefix` in the same order, so code shared between
/// shapes may test the prefix's bits on this list's presence.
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

            /// Each key as a `Field`, for the readers on `Scanned` and `patch_field`.
            pub(super) mod field {
                use super::super::{Field, Keys};

                $(
                    #[allow(
                        non_upper_case_globals,
                        reason = "a field is named after its wire key"
                    )]
                    #[allow(dead_code, reason = "not every key is read through its field")]
                    pub(in super::super) const $key: Field = Field {
                        bit: super::$key,
                        atom: |keys: &Keys| &keys.$key,
                        name: stringify!($key),
                    };
                )+
            }

            /// The interned keys, in scan order, for `scan`.
            #[allow(dead_code, reason = "a list that only serves as a prefix is never scanned")]
            pub(super) fn keys(keys: &Keys) -> [&Persistent<Atom<'static>>; NAMES.len()] {
                [$(&keys.$key),+]
            }
        }
    };
}

/// One key of one scan list, as `scan_list!` declares it in the list's `field` module:
/// its presence bit in that list, its interned atom and its name in an error path.
/// All three come from the key's one spelling in the list, so a read through a `Field`
/// cannot test one key's bit, read another key or report a third.
#[derive(Clone, Copy)]
struct Field {
    bit: Presence,
    atom: fn(&Keys) -> &Persistent<Atom<'static>>,
    name: &'static str,
}

/// An object scanned against one list, with the keys of that list it carries. It
/// holds the interned keys rather than the decoder, so a decode closure may borrow the
/// decoder mutably while it reads.
struct Scanned<'keys, 'js> {
    keys: &'keys Keys,
    object: Object<'js>,
    present: Presence,
}

impl<'js> Scanned<'_, 'js> {
    /// Decodes `field` whether or not the object carries it; an absent key reads as
    /// `undefined`. A read that throws already names the key, and `decode`'s error is
    /// placed under it.
    #[inline]
    fn required<T>(
        &self,
        field: Field,
        decode: impl FnOnce(Value<'js>) -> Result<T, DecodeError>,
    ) -> Result<T, DecodeError> {
        decode(self.value(field)?).field(field.name)
    }

    /// `None` without reading when the object lacks `field`; otherwise `required`. It
    /// never writes a default, so a caller keeps whatever its target held.
    ///
    /// Most keys of a shape are absent, so the absent path must cost nothing. Left to
    /// the inliner, the large generic bodies stayed out of line and each absent key
    /// cost a call, which made decoding a View about 10% slower in `benches/host.rs`.
    /// For the same reason a caller stores into an existing field only on `Some`:
    /// storing each absent key's `None` cost a View about 4%.
    #[expect(
        clippy::inline_always,
        reason = "keeps the absent-key test at each call site"
    )]
    #[inline(always)]
    fn optional<T>(
        &self,
        field: Field,
        decode: impl FnOnce(Value<'js>) -> Result<T, DecodeError>,
    ) -> Result<Option<T>, DecodeError> {
        if self.present.lacks(field.bit) {
            return Ok(None);
        }
        self.required(field, decode).map(Some)
    }

    /// Fails with a missing-field error at `field` when the object lacks it.
    fn require(&self, field: Field) -> Result<(), DecodeError> {
        if self.present.lacks(field.bit) {
            return Err(fail(Reason::MissingField)).field(field.name);
        }
        Ok(())
    }

    /// Reads `field`; a read that throws is placed under the key.
    #[inline]
    fn value(&self, field: Field) -> Result<Value<'js>, DecodeError> {
        read(&self.object, (field.atom)(self.keys)).map_err(|error| unread(error, field.name))
    }
}

/// Reads `key` of `object` through the engine.
#[inline]
fn read<'js>(
    object: &Object<'js>,
    key: &Persistent<Atom<'static>>,
) -> rquickjs::Result<Value<'js>> {
    key.clone()
        .restore(object.ctx())
        .and_then(|atom| object.get(atom))
}

/// The error of a read that threw, at the key it read.
#[cold]
fn unread(error: rquickjs::Error, name: &'static str) -> DecodeError {
    let mut error = engine(error);
    error.path.push(Segment::Field(name));
    error
}

// Declared after `scan_list!`, which the style and declaration decoders use.
#[path = "decode/style_object.rs"]
mod style_object;

#[path = "decode/view_declarations.rs"]
mod view_declarations;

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
    Menu(#[from] dekto_core::MenuBarError),
    #[error(transparent)]
    Alert(#[from] dekto_core::AlertValidationError),
    #[error(transparent)]
    Scroll(#[from] dekto_core::ScrollError),
    #[error("expected {0}")]
    Type(&'static str),
    #[error(transparent)]
    Multiline(#[from] dekto_core::MultilineError),
    #[error(transparent)]
    FocusGroup(#[from] dekto_core::FocusGroupError),
    #[error("expected nonnegative safe integer")]
    Integer,
    #[error(transparent)]
    Range(#[from] ValueError),
    #[error(transparent)]
    AccessibilityValue(#[from] dekto_core::AccessibilityValueError),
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
    #[error("expected {0} tuple entries, got {1}")]
    TupleLength(&'static str, usize),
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
        if !self.path.is_empty() {
            formatter.write_str(": ")?;
        }
        write!(formatter, "{}", self.reason)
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

            /// The wire name of an interned key, for an error path. Compares every key,
            /// and runs no engine code: an exception may be pending.
            #[cold]
            fn name(&self, key: &Persistent<Atom<'static>>) -> &'static str {
                $(
                    if self.$name == *key {
                        return stringify!($name);
                    }
                )+
                unreachable!("decoders read interned keys only")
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
    toolbar,
    bar,
    space,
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
    flex_wrap,
    align_content,
    align_self,
    aspect_ratio,
    gap,
    row_gap,
    column_gap,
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
    border_style,
    font_size,
    line_height,
    background,
    border_color,
    color,
    inactive_color,
    opacity,
    font_weight,
    font_family,
    font_style,
    font_numeric_spacing,
    text_align,
    text_decoration_line,
    text_decoration_color,
    overflow,
    transition_duration,
    transition_easing,
    cursor,
    shadow,
    offset_x,
    offset_y,
    blur,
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
        toolbar,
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

// Every key a props patch may carry; 56 keys, so the mask is wider than 32 bits.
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
        toolbar,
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

#[expect(clippy::needless_pass_by_value, reason = "decoders compose by value")]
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
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the checked safe-integer range makes both casts exact"
    )]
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

#[expect(clippy::needless_pass_by_value, reason = "decoders compose by value")]
fn boolean(value: Value<'_>) -> Result<bool, DecodeError> {
    value.as_bool().ok_or_else(|| fail(Reason::Type("boolean")))
}

#[expect(clippy::needless_pass_by_value, reason = "decoders compose by value")]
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

/// An unknown field's name for its error, cut on a scalar boundary to at most 32 bytes
/// with `…` marking the cut: every key is named, and a hostile one cannot grow the message.
#[cold]
fn unknown_name(atom: &Atom<'_>) -> Result<String, DecodeError> {
    let whole = atom
        .to_js_string()
        .map_err(engine)?
        .to_string()
        .map_err(engine)?;
    let mut name = String::new();
    for scalar in whole.chars() {
        if name.len() + scalar.len_utf8() > 32 {
            name.push('…');
            break;
        }
        name.push(scalar);
    }
    Ok(name)
}

impl<'keys> Decoder<'keys> {
    /// `scan`, keeping the result for reads through `Field`s. The result borrows the
    /// interned keys, not the decoder.
    fn scanned<'js>(
        &self,
        value: Value<'js>,
        allowed: &[&Persistent<Atom<'static>>],
    ) -> Result<Scanned<'keys, 'js>, DecodeError> {
        self.scanned_object(object(value)?, allowed)
    }

    /// `scan_object`, keeping the result for reads through `Field`s.
    fn scanned_object<'js>(
        &self,
        object: Object<'js>,
        allowed: &[&Persistent<Atom<'static>>],
    ) -> Result<Scanned<'keys, 'js>, DecodeError> {
        let (object, present) = self.scan_object(object, allowed)?;
        Ok(Scanned {
            keys: self.keys,
            object,
            present,
        })
    }
}

impl Decoder<'_> {
    /// Reads `key` of `object`. A read that throws already names the key, so callers name
    /// the key only of what they decode from the value.
    fn get<'js>(
        &self,
        object: &Object<'js>,
        key: &Persistent<Atom<'static>>,
    ) -> Result<Value<'js>, DecodeError> {
        read(object, key).map_err(|error| unread(error, self.keys.name(key)))
    }

    /// Reads one element of `array`, below its checked length. Like `get`, a read that
    /// throws already names the element.
    #[expect(clippy::unused_self, reason = "stateless, uniform with schema readers")]
    fn element<'js>(&self, array: &Object<'js>, index: usize) -> Result<Value<'js>, DecodeError> {
        u32::try_from(index)
            .map_err(|_| fail(Reason::Integer))
            .and_then(|position| array.get(position).map_err(engine))
            .index(index)
    }

    fn scan<'js>(
        &self,
        value: Value<'js>,
        allowed: &[&Persistent<Atom<'static>>],
    ) -> Result<(Object<'js>, Presence), DecodeError> {
        self.scan_object(object(value)?, allowed)
    }

    #[expect(clippy::unused_self, reason = "stateless, uniform with schema readers")]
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
                let mut error = fail(Reason::UnknownField);
                error.path.push(Segment::Key(unknown_name(&atom)?));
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

    fn array_length(&self, array: &Object<'_>) -> Result<usize, DecodeError> {
        integer(self.get(array, &self.keys.length)?)
            .and_then(|length| usize::try_from(length).map_err(|_| fail(Reason::Integer)))
            .field("length")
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
        let length = self.array_length(&object)?;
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
        let tag_value = self.get(&object, &self.keys.op)?;
        if !tag_value.is_string() {
            return Err(fail(Reason::Type("string"))).field("op");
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
                    id: id(self.get(&object, &self.keys.id)?).field("id")?,
                    kind: self
                        .kind(self.get(&object, &self.keys.kind)?)
                        .field("kind")?,
                })
            }
            tag if tag == self.keys.patch => {
                let object =
                    self.fields_object(object, &[&self.keys.op, &self.keys.id, &self.keys.props])?;
                Ok(Op::Patch {
                    id: id(self.get(&object, &self.keys.id)?).field("id")?,
                    props: self
                        .props_patch(self.get(&object, &self.keys.props)?)
                        .field("props")?,
                })
            }
            tag if tag == self.keys.text => {
                let object =
                    self.fields_object(object, &[&self.keys.op, &self.keys.id, &self.keys.text])?;
                Ok(Op::Text {
                    id: id(self.get(&object, &self.keys.id)?).field("id")?,
                    text: self
                        .raw(self.get(&object, &self.keys.text)?)
                        .field("text")?,
                })
            }
            tag if tag == self.keys.append => {
                let object = self.fields_object(
                    object,
                    &[&self.keys.op, &self.keys.parent, &self.keys.child],
                )?;
                Ok(Op::Append {
                    parent: id(self.get(&object, &self.keys.parent)?).field("parent")?,
                    child: id(self.get(&object, &self.keys.child)?).field("child")?,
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
                    parent: id(self.get(&object, &self.keys.parent)?).field("parent")?,
                    child: id(self.get(&object, &self.keys.child)?).field("child")?,
                    before: id(self.get(&object, &self.keys.before)?).field("before")?,
                })
            }
            tag if tag == self.keys.remove => {
                let object = self.fields_object(
                    object,
                    &[&self.keys.op, &self.keys.parent, &self.keys.child],
                )?;
                Ok(Op::Remove {
                    parent: id(self.get(&object, &self.keys.parent)?).field("parent")?,
                    child: id(self.get(&object, &self.keys.child)?).field("child")?,
                })
            }
            tag if tag == self.keys.destroy => {
                let object = self.fields_object(object, &[&self.keys.op, &self.keys.id])?;
                Ok(Op::Destroy {
                    id: id(self.get(&object, &self.keys.id)?).field("id")?,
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
            root: id(self.get(&object, &self.keys.root)?).field("root")?,
            title: {
                let title = self.get(&object, &self.keys.title)?;
                if title.is_null() {
                    None
                } else {
                    Some(text(title, dekto_core::MAX_WINDOW_TITLE_BYTES).field("title")?)
                }
            },
            edited: boolean(self.get(&object, &self.keys.edited)?).field("edited")?,
        })
    }

    fn menu_bar(&self, object: Object<'_>) -> Result<Op, DecodeError> {
        let object =
            self.fields_object(object, &[&self.keys.op, &self.keys.root, &self.keys.menu])?;
        let root = id(self.get(&object, &self.keys.root)?).field("root")?;
        let menu = self.get(&object, &self.keys.menu)?;
        let menu = if menu.is_null() {
            None
        } else {
            Some(Box::new(self.menus(menu).field("menu")?))
        };
        Ok(Op::MenuBar { root, menu })
    }

    fn menus(&self, value: Value<'_>) -> Result<dekto_core::MenuBar, DecodeError> {
        let menu = self.fields(value, &[&self.keys.app_items, &self.keys.menus])?;
        let mut count = 0;
        let mut label_bytes = 0;
        let app_items = self
            .menu_items(
                self.get(&menu, &self.keys.app_items)?,
                1,
                &mut count,
                &mut label_bytes,
            )
            .field("app_items")?;
        let (menus, length) = self
            .array(self.get(&menu, &self.keys.menus)?, dekto_core::MAX_MENUS)
            .field("menus")?;
        let mut decoded = Vec::with_capacity(length);
        for index in 0..length {
            decoded.push(
                self.element(&menus, index)
                    .and_then(|value| self.menu(value, &mut count, &mut label_bytes).index(index))
                    .field("menus")?,
            );
        }
        let menu = dekto_core::MenuBar {
            app_items,
            menus: decoded,
        };
        menu.validate().map_err(|error| fail(Reason::Menu(error)))?;
        Ok(menu)
    }

    fn menu(
        &self,
        value: Value<'_>,
        count: &mut usize,
        label_bytes: &mut usize,
    ) -> Result<dekto_core::Menu, DecodeError> {
        scan_list! { menu_bar { standard, label, items } }

        let (object, present) = self.scan(value, &menu_bar::keys(self.keys))?;
        if present == menu_bar::standard {
            Ok(dekto_core::Menu::Standard {
                standard: standard_menu(self.get(&object, &self.keys.standard)?)
                    .field("standard")?,
            })
        } else if present == menu_bar::label.union(menu_bar::items) {
            Ok(dekto_core::Menu::Custom {
                label: menu_label(self.get(&object, &self.keys.label)?, label_bytes)
                    .field("label")?,
                items: self
                    .menu_items(self.get(&object, &self.keys.items)?, 1, count, label_bytes)
                    .field("items")?,
            })
        } else {
            Err(fail(Reason::VariantCount))
        }
    }

    fn menu_items(
        &self,
        value: Value<'_>,
        depth: usize,
        count: &mut usize,
        label_bytes: &mut usize,
    ) -> Result<Vec<dekto_core::MenuItem>, DecodeError> {
        use dekto_core::{MAX_MENU_DEPTH, MAX_MENU_ITEMS, MenuBarError};

        if depth > MAX_MENU_DEPTH {
            return Err(fail(Reason::Menu(MenuBarError::Depth)));
        }
        let (array, length) = self.array(value, MAX_MENU_ITEMS.saturating_sub(*count))?;
        *count += length;
        let mut items = Vec::with_capacity(length);
        for index in 0..length {
            let value = self.element(&array, index)?;
            items.push(
                self.menu_item(value, depth, count, label_bytes)
                    .index(index)?,
            );
        }
        Ok(items)
    }

    fn menu_item(
        &self,
        value: Value<'_>,
        depth: usize,
        count: &mut usize,
        label_bytes: &mut usize,
    ) -> Result<dekto_core::MenuItem, DecodeError> {
        use dekto_core::MenuItem;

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
        let object = self.scanned(value, &menu_items::keys(self.keys))?;
        let present = object.present;
        if present == menu_items::role {
            Ok(MenuItem::Role {
                role: object.required(menu_items::field::role, menu_role)?,
            })
        } else if present == menu_items::separator {
            object.required(menu_items::field::separator, true_only)?;
            Ok(MenuItem::Separator {
                separator: dekto_core::MenuSeparator,
            })
        } else if present == menu_items::label.union(menu_items::items) {
            Ok(MenuItem::Submenu {
                label: object.required(menu_items::field::label, |value| {
                    menu_label(value, label_bytes)
                })?,
                items: object.required(menu_items::field::items, |value| {
                    self.menu_items(value, depth + 1, count, label_bytes)
                })?,
            })
        } else if present.has_all(COMMAND_REQUIRED) && present.only(COMMAND) {
            Ok(MenuItem::Command {
                item: object.required(menu_items::field::item, menu_item_token)?,
                label: object.required(menu_items::field::label, |value| {
                    menu_label(value, label_bytes)
                })?,
                shortcut: object.optional(menu_items::field::shortcut, |value| {
                    self.menu_shortcut(value)
                })?,
                checked: object
                    .optional(menu_items::field::checked, boolean)?
                    .unwrap_or(false),
                disabled: object
                    .optional(menu_items::field::disabled, boolean)?
                    .unwrap_or(false),
            })
        } else {
            Err(fail(Reason::VariantCount))
        }
    }

    fn menu_shortcut(&self, value: Value<'_>) -> Result<dekto_core::MenuShortcut, DecodeError> {
        let object = self.fields(value, &[&self.keys.key, &self.keys.mods])?;
        let key = text(self.get(&object, &self.keys.key)?, 16).field("key")?;
        let (array, length) = self
            .array(self.get(&object, &self.keys.mods)?, 4)
            .field("mods")?;
        let mut mods = Vec::with_capacity(length);
        for index in 0..length {
            mods.push(
                self.element(&array, index)
                    .and_then(|value| menu_modifier(value).index(index))
                    .field("mods")?,
            );
        }
        Ok(dekto_core::MenuShortcut { key, mods })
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
        let object = self.scanned_object(object, &scroll_list::keys(self.keys))?;
        let present = object.present;
        let target_id = object.required(scroll_list::field::id, id)?;
        let targets = present.intersection(TARGETS);
        if targets.count() != 1 || (targets != scroll_list::index && present.has(VIEW)) {
            return Err(fail(Reason::VariantCount));
        }
        let target = if targets == scroll_list::index {
            let row = object.required(scroll_list::field::index, list_integer)?;
            let position = object
                .optional(scroll_list::field::view_position, number)?
                .unwrap_or(0.0);
            let offset = object
                .optional(scroll_list::field::view_offset, number)?
                .unwrap_or(0.0);
            let target = dekto_core::IndexTarget::new(row, position, offset)
                .map_err(|error| fail(error.into()));
            let field = match &target {
                Err(DecodeError {
                    reason: Reason::Scroll(dekto_core::ScrollError::Row),
                    ..
                }) => "index",
                Err(DecodeError {
                    reason: Reason::Scroll(dekto_core::ScrollError::ViewPosition),
                    ..
                }) => "view_position",
                _ => "view_offset",
            };
            dekto_core::ScrollTarget::Index(target.field(field)?)
        } else if targets == scroll_list::offset {
            dekto_core::ScrollTarget::Offset(object.required(
                scroll_list::field::offset,
                |value| {
                    dekto_core::ScrollOffset::new(number(value)?)
                        .map_err(|error| fail(error.into()))
                },
            )?)
        } else {
            object.required(scroll_list::field::end, |value| {
                if boolean(value)? {
                    Ok(())
                } else {
                    Err(fail(Reason::VariantCount))
                }
            })?;
            dekto_core::ScrollTarget::End
        };
        Ok(Op::ScrollList(dekto_core::ListScroll {
            id: target_id,
            target,
        }))
    }

    /// Decodes `list_rows` with required identity, revision, count and mounted runs,
    /// plus optional splices; rejects unknown fields and unbounded collections.
    fn list_rows(&self, object: Object<'_>) -> Result<Op, DecodeError> {
        scan_list! { list_rows { op, id, revision, count, mounted, splices } }

        let object = self.scanned_object(object, &list_rows::keys(self.keys))?;
        let target = object.required(list_rows::field::id, id)?;
        let revision = object.required(list_rows::field::revision, integer)?;
        let count = object.required(list_rows::field::count, |value| {
            let count = list_integer(value)?;
            if count > dekto_core::MAX_LIST_COUNT {
                return Err(fail(Reason::Range(ValueError::ListRows)));
            }
            Ok(count)
        })?;
        let mounted = object.required(list_rows::field::mounted, |value| {
            let (array, length) = self.array(value, dekto_core::MAX_LIST_RUNS)?;
            let mut mounted = Vec::with_capacity(length);
            for index in 0..length {
                mounted.push(
                    self.element(&array, index)
                        .and_then(|value| self.list_run(value).index(index))?,
                );
            }
            Ok(mounted)
        })?;
        let splices = object
            .optional(list_rows::field::splices, |value| {
                let (array, length) = self.array(value, dekto_core::MAX_LIST_SPLICES)?;
                if length == 0 {
                    return Err(fail(Reason::Range(ValueError::ListRows)));
                }
                let mut splices = Vec::with_capacity(length);
                for index in 0..length {
                    splices.push(
                        self.element(&array, index)
                            .and_then(|value| self.list_splice(value).index(index))?,
                    );
                }
                Ok(splices)
            })?
            .unwrap_or_default();
        dekto_core::ListRowsRequest::new(
            target,
            revision,
            count,
            mounted.into_boxed_slice(),
            splices.into_boxed_slice(),
        )
        .map(|request| Op::ListRows(Box::new(request)))
        .map_err(|error| fail(error.into()))
    }

    fn list_run(&self, value: Value<'_>) -> Result<dekto_core::ListRun, DecodeError> {
        let run = self.fields(value, &[&self.keys.start, &self.keys.count])?;
        let start = list_integer(self.get(&run, &self.keys.start)?).field("start")?;
        let count = list_integer(self.get(&run, &self.keys.count)?).field("count")?;
        if count == 0 {
            return Err(fail(Reason::Range(ValueError::ListRows))).field("count");
        }
        Ok(dekto_core::ListRun { start, count })
    }

    fn list_splice(&self, value: Value<'_>) -> Result<dekto_core::ListSplice, DecodeError> {
        let splice = self.fields(
            value,
            &[&self.keys.at, &self.keys.remove, &self.keys.insert],
        )?;
        Ok(dekto_core::ListSplice {
            at: list_integer(self.get(&splice, &self.keys.at)?).field("at")?,
            remove: list_integer(self.get(&splice, &self.keys.remove)?).field("remove")?,
            insert: list_integer(self.get(&splice, &self.keys.insert)?).field("insert")?,
        })
    }

    fn selection_config(
        &self,
        value: Value<'_>,
    ) -> Result<dekto_core::SelectionConfig, DecodeError> {
        scan_list! { selection_config { mode, allow_empty, highlight } }

        let object = self.scanned(value, &selection_config::keys(self.keys))?;
        let mode = object.required(selection_config::field::mode, selection_mode)?;
        let allow_empty = object
            .optional(selection_config::field::allow_empty, boolean)?
            .unwrap_or(true);
        let highlight = object
            .optional(selection_config::field::highlight, selection_highlight)?
            .unwrap_or(dekto_core::SelectionHighlight::Native);
        Ok(dekto_core::SelectionConfig {
            mode,
            allow_empty,
            highlight,
        })
    }

    fn list_selection(&self, object: Object<'_>) -> Result<Op, DecodeError> {
        scan_list! { list_selection { op, id, expected_revision, ranges, anchor, cursor } }

        let object = self.scanned_object(object, &list_selection::keys(self.keys))?;
        let target = object.required(list_selection::field::id, id)?;
        let revision = object.required(list_selection::field::expected_revision, integer)?;
        let ranges = object.required(list_selection::field::ranges, |value| {
            let (array, length) = self.array(value, dekto_core::MAX_SELECTION_RANGES)?;
            let mut ranges = Vec::with_capacity(length);
            let mut previous_end = None;
            for index in 0..length {
                let range = self
                    .element(&array, index)
                    .and_then(|value| self.selection_range(value, previous_end).index(index))?;
                previous_end = Some(u64::from(range.start) + u64::from(range.count));
                ranges.push(range);
            }
            Ok(ranges)
        })?;
        let anchor = object.optional(list_selection::field::anchor, list_integer)?;
        let cursor = object.optional(list_selection::field::cursor, list_integer)?;
        dekto_core::ListSelectionRequest::new(
            target,
            revision,
            ranges.into_boxed_slice(),
            anchor,
            cursor,
        )
        .map(|request| Op::SetListSelection(Box::new(request)))
        .map_err(|error| fail(error.into()))
    }

    /// Decodes a range that must leave a gap after `previous_end`, the end of the range
    /// before it.
    fn selection_range(
        &self,
        value: Value<'_>,
        previous_end: Option<u64>,
    ) -> Result<dekto_core::SelectionRange, DecodeError> {
        let range = self.fields(value, &[&self.keys.start, &self.keys.count])?;
        let start = list_integer(self.get(&range, &self.keys.start)?).field("start")?;
        let count = list_integer(self.get(&range, &self.keys.count)?).field("count")?;
        if count == 0 || previous_end.is_some_and(|end| u64::from(start) <= end) {
            return Err(fail(Reason::Range(ValueError::ListSelection)));
        }
        Ok(dekto_core::SelectionRange { start, count })
    }

    fn split_pane_request(&self, object: Object<'_>) -> Result<Op, DecodeError> {
        scan_list! { split_pane_request { op, id, size, collapsed } }

        let object = self.scanned_object(object, &split_pane_request::keys(self.keys))?;
        object.require(split_pane_request::field::id)?;
        let target = object.required(split_pane_request::field::id, id)?;
        let size = object.optional(split_pane_request::field::size, nonnegative)?;
        let collapsed = object.optional(split_pane_request::field::collapsed, boolean)?;
        dekto_core::SplitPaneRequest::new(target, size, collapsed)
            .map(Op::SetSplitPane)
            .map_err(|error| fail(error.into()))
    }

    fn split(&self, value: Value<'_>) -> Result<dekto_core::Split, DecodeError> {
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

        let object = self.scanned(value, &split::keys(self.keys))?;
        let mut split = dekto_core::Split::default();
        if let Some(direction) = object.optional(split::field::direction, direction)? {
            split.direction = direction;
        }
        if let Some(thickness) = object.optional(split::field::thickness, split_thickness)? {
            split.thickness = thickness;
        }
        if let Some(color) =
            object.optional(split::field::divider_color, |value| self.color(value))?
        {
            split.divider_color = color;
        }
        if let Some(split_change) = object.optional(split::field::split_change, boolean)? {
            split.split_change = split_change;
        }
        if let Some(drag) = object.optional(split::field::drag, divider_drag)? {
            split.drag = drag;
        }
        if let Some(inset) = object.optional(split::field::divider_inset, nonnegative)? {
            split.divider_inset = inset;
        }
        Ok(split)
    }

    fn split_pane(&self, value: Value<'_>) -> Result<dekto_core::SplitPane, DecodeError> {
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

        let object = self.scanned(value, &split_pane::keys(self.keys))?;
        let mut pane = dekto_core::SplitPane::default();
        if let Some(min) = object.optional(split_pane::field::min, nonnegative)? {
            pane.min = min;
        }
        if let Some(max) = object.optional(split_pane::field::max, nonnegative)? {
            pane.max = Some(max);
        }
        if let Some(priority) = object.optional(split_pane::field::priority, split_priority)? {
            pane.priority = priority;
        }
        if let Some(collapsible) = object.optional(split_pane::field::collapsible, boolean)? {
            pane.collapsible = collapsible;
        }
        if let Some(size) = object.optional(split_pane::field::default_size, nonnegative)? {
            pane.default_size = Some(size);
        }
        if let Some(collapsed) = object.optional(split_pane::field::default_collapsed, boolean)? {
            pane.default_collapsed = collapsed;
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
        dekto_core::SliderValueRequest::new(target, revision, value)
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
        dekto_core::StepperValueRequest::new(target, revision, value)
            .map(|request| Op::SetStepperValue(Box::new(request)))
            .map_err(|error| fail(error.into()))
    }

    fn input_state(&mut self, object: Object<'_>) -> Result<Op, DecodeError> {
        scan_list! { input_state { op, id, expected_revision, text, selection } }

        let object = self.scanned_object(object, &input_state::keys(self.keys))?;
        let present = object.present;
        let required = |key: Presence, name: &'static str| {
            if present.lacks(key) {
                Err(fail(Reason::MissingField)).field(name)
            } else {
                Ok(())
            }
        };
        required(input_state::id, "id")?;
        required(input_state::expected_revision, "expected_revision")?;
        let target = object.required(input_state::field::id, id)?;
        let expected_revision = object.required(input_state::field::expected_revision, integer)?;
        let text = object.optional(input_state::field::text, |value| self.raw(value))?;
        let selection = object.optional(input_state::field::selection, |value| {
            self.text_selection(value)
        })?;
        dekto_core::InputStateRequest::new(target, expected_revision, text, selection)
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
            anchor: offset(self.get(&object, &self.keys.anchor)?).field("anchor")?,
            head: offset(self.get(&object, &self.keys.head)?).field("head")?,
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
                self.props(self.get(&object, &self.keys.view)?, Scrollable::Yes)
                    .field("view")?,
            )),
            kind::text => Ok(Kind::Text(
                self.props(self.get(&object, &self.keys.text)?, Scrollable::No)
                    .field("text")?,
            )),
            kind::text_input => self
                .input(self.get(&object, &self.keys.text_input)?)
                .map(|input| Kind::TextInput(Box::new(input)))
                .field("text_input"),
            kind::raw => Ok(Kind::Raw(
                self.raw(self.get(&object, &self.keys.raw)?).field("raw")?,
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
            Field,
            Field,
            Field,
            Field,
        ) = match scrollable {
            Scrollable::Yes => (
                &view_keys,
                view::field::accessibility,
                view::field::context_menu,
                view::field::inactive_style,
                view::field::selected_style,
            ),
            Scrollable::No => (
                &text_keys,
                text::field::accessibility,
                text::field::context_menu,
                text::field::inactive_style,
                text::field::selected_style,
            ),
        };
        let object = self.scanned(value, allowed)?;
        let mut props = self.common_props(&object, scrollable, false)?;
        props.accessibility = self.declaration(&object, accessibility)?;
        if matches!(scrollable, Scrollable::No) {
            if let Some(selectable) = object.optional(text::field::selectable, boolean)? {
                props.selectable = selectable;
            }
            if let Some(lines) = object.optional(text::field::number_of_lines, number_of_lines)? {
                props.number_of_lines = Some(lines);
            }
            if let Some(mode) = object.optional(text::field::ellipsize_mode, ellipsize_mode)? {
                props.ellipsize_mode = mode;
            }
        }
        if let Some(context_menu) = object.optional(context_menu, boolean)? {
            props.context_menu = context_menu;
        }
        if matches!(scrollable, Scrollable::Yes) {
            if let Some(layer) =
                object.optional(view::field::layer, |value| self.layer(value).map(Box::new))?
            {
                props.layer = Some(layer);
            }
            if let Some(group) =
                object.optional(view::field::focus_group, |value| self.focus_group(value))?
            {
                props.focus_group = Some(group);
            }
            if let Some(drop) = object.optional(view::field::drop, |value| self.drop(value))? {
                props.drop = Some(drop);
            }
            if let Some(style) =
                object.optional(view::field::drop_style, |value| self.overlay(value))?
            {
                props.drop_style = style;
            }
        }
        if let Some(style) = object.optional(selected, |value| self.overlay(value))? {
            props.selected_style = style;
        }
        self.inactive_style(&object, inactive, &mut props)?;
        if matches!(scrollable, Scrollable::Yes) {
            if let Some(window_drag) = object.optional(view::field::window_drag, true_only)? {
                props.window_drag = window_drag;
            }
            self.view_declarations(&object, &mut props)?;
        }
        Ok(props)
    }

    fn outline_row(&self, value: Value<'_>) -> Result<dekto_core::OutlineRow, DecodeError> {
        let object = self.fields(
            value,
            &[&self.keys.level, &self.keys.expandable, &self.keys.expanded],
        )?;
        let level = list_integer(self.get(&object, &self.keys.level)?).field("level")?;
        let expandable = boolean(self.get(&object, &self.keys.expandable)?).field("expandable")?;
        let expanded = boolean(self.get(&object, &self.keys.expanded)?).field("expanded")?;
        dekto_core::OutlineRow::new(level, expandable, expanded)
            .map_err(Reason::from)
            .map_err(fail)
    }

    fn drop(&self, value: Value<'_>) -> Result<dekto_core::Drop, DecodeError> {
        let object = self.fields(value, &[&self.keys.files])?;
        if !boolean(self.get(&object, &self.keys.files)?).field("files")? {
            return Err(fail(Reason::UnknownVariant)).field("files");
        }
        Ok(dekto_core::Drop { files: true })
    }

    fn focus_group(&self, value: Value<'_>) -> Result<FocusGroup, DecodeError> {
        scan_list! { focus_group { orientation, wrap, activation, columns } }

        let object = self.scanned(value, &focus_group::keys(self.keys))?;
        let orientation = object
            .optional(focus_group::field::orientation, focus_group_orientation)?
            .unwrap_or_default();
        let wrap = object
            .optional(focus_group::field::wrap, boolean)?
            .unwrap_or(true);
        let activation = object
            .optional(focus_group::field::activation, focus_group_activation)?
            .unwrap_or_default();
        let group = FocusGroup::new(orientation, wrap, activation);
        Ok(object
            .optional(focus_group::field::columns, |value| {
                focus_group_columns(group, value)
            })?
            .unwrap_or(group))
    }

    /// Decodes the `accessibility` field, `field` in the props shape's list, into its
    /// canonical form: an empty declaration is `None`.
    fn declaration(
        &mut self,
        object: &Scanned<'_, '_>,
        field: Field,
    ) -> Result<Option<Box<Accessibility>>, DecodeError> {
        let Some(declaration) = object.optional(field, |value| self.accessibility(value))? else {
            return Ok(None);
        };
        Ok((!declaration.is_empty()).then(|| Box::new(declaration)))
    }

    fn accessibility(&mut self, value: Value<'_>) -> Result<Accessibility, DecodeError> {
        scan_list! { accessibility { role, label, hint, hidden, state, tooltip, value, live } }

        let object = self.scanned(value, &accessibility::keys(self.keys))?;
        let mut result = Accessibility::default();
        if let Some(role) = object.optional(accessibility::field::role, role)? {
            result.role = Some(role);
        }
        if let Some(label) = object.optional(accessibility::field::label, |value| {
            self.accessibility_text(value)
        })? {
            result.label = label;
        }
        if let Some(hint) = object.optional(accessibility::field::hint, |value| {
            self.accessibility_text(value)
        })? {
            result.hint = hint;
        }
        if let Some(hidden) = object.optional(accessibility::field::hidden, boolean)? {
            result.hidden = hidden;
        }
        if let Some(state) = object.optional(accessibility::field::state, |value| {
            self.accessibility_state(value)
        })? {
            result.state = state;
        }
        if let Some(tooltip) = object.optional(accessibility::field::tooltip, |value| {
            self.accessibility_text(value)
        })? {
            result.tooltip = tooltip;
        }
        if let Some(value) = object.optional(accessibility::field::value, |value| {
            self.accessibility_value(value)
        })? {
            result.value = value;
        }
        if let Some(live) = object.optional(accessibility::field::live, |value| {
            match text(value, 16)?.as_str() {
                "polite" => Ok(dekto_core::AccessibilityLive::Polite),
                "assertive" => Ok(dekto_core::AccessibilityLive::Assertive),
                _ => Err(fail(Reason::UnknownVariant)),
            }
        })? {
            result.live = Some(live);
        }
        Ok(result)
    }

    /// Decodes the bounded text and complete validated numeric range.
    fn accessibility_value(
        &mut self,
        value: Value<'_>,
    ) -> Result<Option<Box<AccessibilityValue>>, DecodeError> {
        scan_list! { accessibility_value { text, now, min, max } }

        let object = self.scanned(value, &accessibility_value::keys(self.keys))?;
        let text = object
            .optional(accessibility_value::field::text, |value| {
                self.accessibility_text(value)
            })?
            .flatten();
        let now = object.optional(accessibility_value::field::now, number)?;
        let min = object.optional(accessibility_value::field::min, number)?;
        let max = object.optional(accessibility_value::field::max, number)?;
        AccessibilityValue::new(text, now, min, max)
            .map_err(|error| fail(Reason::AccessibilityValue(error)))
    }

    fn accessibility_state(&self, value: Value<'_>) -> Result<AccessibilityState, DecodeError> {
        scan_list! { accessibility_state { disabled, selected, checked, expanded, busy } }

        let object = self.scanned(value, &accessibility_state::keys(self.keys))?;
        let mut result = AccessibilityState::default();
        if let Some(disabled) = object.optional(accessibility_state::field::disabled, boolean)? {
            result.disabled = disabled;
        }
        if let Some(selected) = object.optional(accessibility_state::field::selected, boolean)? {
            result.selected = Some(selected);
        }
        if let Some(checked) = object.optional(accessibility_state::field::checked, checked)? {
            result.checked = Some(checked);
        }
        if let Some(expanded) = object.optional(accessibility_state::field::expanded, boolean)? {
            result.expanded = Some(expanded);
        }
        if let Some(busy) = object.optional(accessibility_state::field::busy, boolean)? {
            result.busy = busy;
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

    /// Decodes the keys every props shape shares. The `common` fields are valid on any
    /// shape declared `: common`; `scroll` and `list` are read with `view`'s fields,
    /// which holds because only `props` passes `Scrollable::Yes`, and it scans the
    /// `view` list. The reads stay here, between `hidden` and `focus_style`, because
    /// their order decides which bad field is reported first.
    fn common_props(
        &mut self,
        object: &Scanned<'_, '_>,
        scrollable: Scrollable,
        focusable: bool,
    ) -> Result<Props, DecodeError> {
        let mut result = Props {
            focusable,
            ..Props::default()
        };
        if let Some(style) = object.optional(common::field::style, |value| {
            self.style(value).map(Into::into)
        })? {
            result.style = style;
        }
        if let Some(style) =
            object.optional(common::field::hover_style, |value| self.overlay(value))?
        {
            result.hover_style = style;
        }
        if let Some(style) =
            object.optional(common::field::pressed_style, |value| self.overlay(value))?
        {
            result.pressed_style = style;
        }
        if let Some(press) = object.optional(common::field::press, boolean)? {
            result.press = press;
        }
        if let Some(hidden) = object.optional(common::field::hidden, boolean)? {
            result.hidden = hidden;
        }
        if matches!(scrollable, Scrollable::Yes)
            && let Some(scroll) = object.optional(view::field::scroll, scroll)?
        {
            result.scroll = scroll;
        }
        if let Some(style) =
            object.optional(common::field::focus_style, |value| self.overlay(value))?
        {
            result.focus_style = style;
        }
        if let Some(focusable) = object.optional(common::field::focusable, boolean)? {
            result.focusable = focusable;
        }
        if matches!(scrollable, Scrollable::Yes)
            && let Some(list) = object.optional(view::field::list, |value| self.list(value))?
        {
            result.list = Some(list);
        }
        Ok(result)
    }

    fn image_source(&mut self, value: Value<'_>) -> Result<dekto_core::ImageRequest, DecodeError> {
        let object = self.fields(value, &[&self.keys.request, &self.keys.value])?;
        Ok(dekto_core::ImageRequest {
            request: image_request_id(self.get(&object, &self.keys.request)?).field("request")?,
            value: self
                .image_value(self.get(&object, &self.keys.value)?)
                .field("value")?,
        })
    }

    fn image_value(&mut self, value: Value<'_>) -> Result<dekto_core::ImageSource, DecodeError> {
        scan_list! { image_source { bundle, file, data, dropped } }

        use dekto_core::{ImageSource, MAX_IMAGE_DATA_BYTES, MAX_IMAGE_PATH_BYTES};

        let (source, present) = self.scan(value, &image_source::keys(self.keys))?;
        match present {
            image_source::dropped => dropped_file(self.get(&source, &self.keys.dropped)?)
                .map(ImageSource::Dropped)
                .field("dropped"),
            image_source::bundle => self
                .image_text(self.get(&source, &self.keys.bundle)?, MAX_IMAGE_PATH_BYTES)
                .map(ImageSource::Bundle)
                .field("bundle"),
            image_source::file => self
                .image_text(self.get(&source, &self.keys.file)?, MAX_IMAGE_PATH_BYTES)
                .map(ImageSource::File)
                .field("file"),
            image_source::data => self
                .image_text(self.get(&source, &self.keys.data)?, MAX_IMAGE_DATA_BYTES)
                .map(ImageSource::Data)
                .field("data"),
            _ => Err(fail(Reason::VariantCount)),
        }
    }

    /// A path or data URL: the length is checked against `cap` and the remaining batch
    /// image budget before the string is copied out of the engine.
    fn image_text(&mut self, value: Value<'_>, cap: usize) -> Result<String, DecodeError> {
        let source = text(value, cap.min(self.image_left)).map_err(|mut error| {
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
        Ok(source)
    }

    fn resize_mode(value: Value<'_>) -> Result<dekto_core::ResizeMode, DecodeError> {
        match text(value, 16)?.as_str() {
            "contain" => Ok(dekto_core::ResizeMode::Contain),
            "cover" => Ok(dekto_core::ResizeMode::Cover),
            "stretch" => Ok(dekto_core::ResizeMode::Stretch),
            "center" => Ok(dekto_core::ResizeMode::Center),
            _ => Err(fail(Reason::UnknownVariant)),
        }
    }

    fn slider(&mut self, value: Value<'_>) -> Result<dekto_core::SliderProps, DecodeError> {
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

        let object = self.scanned(value, &slider::keys(self.keys))?;
        let mut result = dekto_core::SliderProps {
            props: self.common_props(&object, Scrollable::No, true)?,
            ..Default::default()
        };
        if let Some(number) = object.optional(slider::field::value, slider_number)? {
            result.value = Some(number);
        }
        result.props.accessibility = self.declaration(&object, slider::field::accessibility)?;
        if let Some(number) = object.optional(slider::field::default_value, slider_number)? {
            result.default_value = Some(number);
        }
        if let Some(min) = object.optional(slider::field::min, slider_number)? {
            result.min = min;
        }
        if let Some(max) = object.optional(slider::field::max, slider_number)? {
            result.max = max;
        }
        if let Some(step) = object.optional(slider::field::step, slider_step)? {
            result.step = step;
        }
        if let Some(disabled) = object.optional(slider::field::disabled, boolean)? {
            result.disabled = disabled;
        }
        if let Some(value_change) = object.optional(slider::field::value_change, boolean)? {
            result.value_change = value_change;
        }
        if let Some(slide) = object.optional(slider::field::slide, boolean)? {
            result.slide = slide;
        }
        if let Some(color) =
            object.optional(slider::field::track_color, |value| self.color(value))?
        {
            result.track_color = Some(color);
        }
        if let Some(color) =
            object.optional(slider::field::fill_color, |value| self.color(value))?
        {
            result.fill_color = Some(color);
        }
        if let Some(color) =
            object.optional(slider::field::thumb_color, |value| self.color(value))?
        {
            result.thumb_color = Some(color);
        }
        Ok(result)
    }

    fn stepper(&mut self, value: Value<'_>) -> Result<dekto_core::StepperProps, DecodeError> {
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

        let object = self.scanned(value, &stepper::keys(self.keys))?;
        if object.present.has(stepper::press) {
            return Err(fail(Reason::UnknownField)).field("press");
        }
        let mut result = dekto_core::StepperProps {
            props: self.common_props(&object, Scrollable::No, true)?,
            ..Default::default()
        };
        if let Some(date) = object.optional(stepper::field::date, |value| self.date_mode(value))? {
            result.date = Some(date);
            result.min = -719_162.0;
            result.max = 2_932_896.0;
        }
        if let Some(number) = object.optional(stepper::field::value, slider_number)? {
            result.value = Some(number);
        }
        result.props.accessibility = self.declaration(&object, stepper::field::accessibility)?;
        if let Some(number) = object.optional(stepper::field::default_value, slider_number)? {
            result.default_value = Some(number);
        }
        if let Some(min) = object.optional(stepper::field::min, slider_number)? {
            result.min = min;
        }
        if let Some(max) = object.optional(stepper::field::max, slider_number)? {
            result.max = max;
        }
        if let Some(step) = object.optional(stepper::field::step, |value| {
            let step = slider_step(value)?;
            if step <= 0.0 {
                return Err(fail(Reason::UnknownVariant));
            }
            Ok(step)
        })? {
            result.step = step;
        }
        if let Some(disabled) = object.optional(stepper::field::disabled, boolean)? {
            result.disabled = disabled;
        }
        if let Some(value_change) = object.optional(stepper::field::value_change, boolean)? {
            result.value_change = value_change;
        }
        if let Some(wraps) = object.optional(stepper::field::wraps, boolean)? {
            result.wraps = wraps;
        }
        if let Some(autorepeat) = object.optional(stepper::field::autorepeat, boolean)? {
            result.autorepeat = autorepeat;
        }
        Ok(result)
    }

    fn date_mode(&mut self, value: Value<'_>) -> Result<Box<dekto_core::DateMode>, DecodeError> {
        scan_list! { date_mode { arrows } }

        let object = self.scanned(value, &date_mode::keys(self.keys))?;
        Ok(Box::new(dekto_core::DateMode {
            arrows: object
                .optional(date_mode::field::arrows, boolean)?
                .unwrap_or(true),
        }))
    }

    fn indicator(
        &mut self,
        value: Value<'_>,
    ) -> Result<dekto_core::ActivityIndicatorProps, DecodeError> {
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

        let object = self.scanned(value, &indicator::keys(self.keys))?;
        let mut props = self.common_props(&object, Scrollable::No, false)?;
        props.accessibility = self.declaration(&object, indicator::field::accessibility)?;
        Ok(dekto_core::ActivityIndicatorProps {
            props,
            animating: object
                .optional(indicator::field::animating, boolean)?
                .unwrap_or(true),
        })
    }

    fn image(&mut self, value: Value<'_>) -> Result<dekto_core::ImageProps, DecodeError> {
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

        let object = self.scanned(value, &image::keys(self.keys))?;
        object.require(image::field::source)?;
        let mut props = self.common_props(&object, Scrollable::No, false)?;
        props.accessibility = self.declaration(&object, image::field::accessibility)?;
        self.inactive_style(&object, image::field::inactive_style, &mut props)?;
        Ok(dekto_core::ImageProps {
            props,
            source: std::sync::Arc::new(
                object.required(image::field::source, |value| self.image_source(value))?,
            ),
            resize_mode: object
                .optional(image::field::resize_mode, Self::resize_mode)?
                .unwrap_or_default(),
            load_start: object
                .optional(image::field::load_start, boolean)?
                .unwrap_or(false),
            load: object
                .optional(image::field::load, boolean)?
                .unwrap_or(false),
            error: object
                .optional(image::field::error, boolean)?
                .unwrap_or(false),
        })
    }

    fn input(&mut self, value: Value<'_>) -> Result<dekto_core::TextInputProps, DecodeError> {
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

        let object = self.scanned(value, &input::keys(self.keys))?;
        let mut props = self.common_props(&object, Scrollable::No, true)?;
        props.accessibility = self.declaration(&object, input::field::accessibility)?;
        self.inactive_style(&object, input::field::inactive_style, &mut props)?;
        let mut result = dekto_core::TextInputProps {
            props,
            ..dekto_core::TextInputProps::default()
        };
        if let Some(text) = object.optional(input::field::default_value, |value| self.raw(value))? {
            result.default_value = text;
        }
        if let Some(text) = object.optional(input::field::placeholder, |value| self.raw(value))? {
            result.placeholder = text;
        }
        if let Some(editable) = object.optional(input::field::editable, boolean)? {
            result.editable = editable;
        }
        if let Some(length) = object.optional(input::field::max_length_utf16, |value| {
            usize::try_from(integer(value)?).map_err(|_| fail(Reason::Integer))
        })? {
            result.max_length_utf16 = Some(length);
        }
        if let Some(text) = object.optional(input::field::value, |value| self.raw(value))? {
            result.value = Some(text);
        }
        if let Some(change_text) = object.optional(input::field::change_text, boolean)? {
            result.change_text = change_text;
        }
        if let Some(submit) = object.optional(input::field::submit, boolean)? {
            result.submit = submit;
        }
        if let Some(multiline) =
            object.optional(input::field::multiline, |value| self.multiline(value))?
        {
            result.multiline = Some(multiline);
        }
        if let Some(combobox) =
            object.optional(input::field::combobox, |value| self.combobox(value))?
        {
            result.combobox = Some(combobox);
        }
        Ok(result)
    }

    fn combobox(&mut self, value: Value<'_>) -> Result<Box<dekto_core::Combobox>, DecodeError> {
        scan_list! { combobox { list, button } }

        let object = self.scanned(value, &combobox::keys(self.keys))?;
        Ok(Box::new(dekto_core::Combobox {
            list: object.optional(combobox::field::list, id)?,
            button: object.optional(combobox::field::button, id)?,
        }))
    }

    fn multiline(&mut self, value: Value<'_>) -> Result<dekto_core::Multiline, DecodeError> {
        scan_list! { multiline { enter, min_lines, max_lines } }

        let object = self.scanned(value, &multiline::keys(self.keys))?;
        let enter = object
            .optional(multiline::field::enter, input_enter)?
            .unwrap_or(dekto_core::InputEnter::Newline);
        let minimum = object
            .optional(multiline::field::min_lines, integer)?
            .unwrap_or(1);
        let maximum = object.optional(multiline::field::max_lines, integer)?;
        dekto_core::Multiline::new(enter, minimum, maximum)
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
            popover_anchor::point => self
                .popover_point(self.get(&object, &self.keys.point)?)
                .map(PopoverAnchor::Point)
                .field("point"),
            _ => Err(fail(Reason::VariantCount)),
        }
    }

    fn popover_point(&self, value: Value<'_>) -> Result<[Finite; 2], DecodeError> {
        let (point, length) = self.array(value, 2)?;
        if length != 2 {
            return Err(fail(Reason::TupleLength("two", length)));
        }
        let item = |index| finite(self.element(&point, index)?).index(index);
        Ok([item(0)?, item(1)?])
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

        let object = self.scanned(value, &popover_layer::keys(self.keys))?;
        let anchor = object.required(popover_layer::field::anchor, |value| {
            self.popover_anchor(value)
        })?;
        let mut result = PopoverLayer {
            anchor,
            side: PopoverSide::default(),
            align: PopoverAlign::default(),
            offset: NonNegative::ZERO,
            match_width: false,
            navigation: PopoverNavigation::default(),
            initial_focus: PopoverInitialFocus::default(),
        };
        if let Some(side) = object.optional(popover_layer::field::side, popover_side)? {
            result.side = side;
        }
        if let Some(align) = object.optional(popover_layer::field::align, popover_align)? {
            result.align = align;
        }
        if let Some(offset) = object.optional(popover_layer::field::offset, nonnegative)? {
            result.offset = offset;
        }
        if let Some(match_width) = object.optional(popover_layer::field::match_width, boolean)? {
            result.match_width = match_width;
        }
        if let Some(navigation) =
            object.optional(popover_layer::field::navigation, popover_navigation)?
        {
            result.navigation = navigation;
        }
        if let Some(focus) =
            object.optional(popover_layer::field::initial_focus, popover_initial_focus)?
        {
            result.initial_focus = focus;
        }
        Ok(result)
    }

    fn sheet_layer(&self, value: Value<'_>) -> Result<dekto_core::SheetLayer, DecodeError> {
        scan_list! { sheet_layer { open } }

        let object = self.scanned(value, &sheet_layer::keys(self.keys))?;
        let mut result = dekto_core::SheetLayer::default();
        if let Some(open) = object.optional(sheet_layer::field::open, boolean)? {
            result.open = open;
        }
        Ok(result)
    }

    fn modal_layer(&self, value: Value<'_>) -> Result<ModalLayer, DecodeError> {
        scan_list! { modal_layer { animation, open } }

        let object = self.scanned(value, &modal_layer::keys(self.keys))?;
        let mut result = ModalLayer::default();
        if let Some(animation) = object.optional(modal_layer::field::animation, layer_animation)? {
            result.animation = animation;
        }
        if let Some(open) = object.optional(modal_layer::field::open, boolean)? {
            result.open = open;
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

        let object = self.scanned(value, &list::keys(self.keys))?;
        let present = object.present;
        let axis = object.required(list::field::axis, list_axis)?;
        let extent = match (
            present.has(list::item_extent),
            present.has(list::estimated_item_extent),
        ) {
            (true, false) => dekto_core::ListExtent::Fixed(
                object.required(list::field::item_extent, item_extent)?,
            ),
            (false, true) => dekto_core::ListExtent::Estimated(
                object.required(list::field::estimated_item_extent, estimated_item_extent)?,
            ),
            _ => return Err(fail(Reason::VariantCount)),
        };
        let overscan = object.optional(list::field::overscan, overscan)?;
        let selection =
            object.optional(list::field::selection, |value| self.selection_config(value))?;
        Ok(Box::new(ListConfig {
            outline: object
                .optional(list::field::outline, true_only)?
                .unwrap_or(false),
            selection,
            row_metadata: object
                .optional(list::field::row_metadata, |value| self.metadata(value))?
                .unwrap_or_default(),
            windowed: object
                .optional(list::field::windowed, true_only)?
                .unwrap_or(false),
            reorder: object
                .optional(list::field::reorder, true_only)?
                .unwrap_or(false),
            axis,
            extent,
            overscan,
        }))
    }

    fn metadata(&self, value: Value<'_>) -> Result<dekto_core::ListMetadata, DecodeError> {
        scan_list! { metadata { index, kind, sticky } }

        let (array, length) = self.array(value, dekto_core::MAX_LIST_METADATA_ENTRIES)?;
        let remaining = self
            .metadata_left
            .get()
            .checked_sub(length)
            .ok_or_else(|| fail(Reason::Budget(Budget::BatchListMetadataEntries)))?;
        self.metadata_left.set(remaining);
        let mut entries = Vec::with_capacity(length);
        for position in 0..length {
            let value = self.element(&array, position)?;
            let decode = || {
                let object = self.scanned(value, &metadata::keys(self.keys))?;
                let index = object.required(metadata::field::index, list_integer)?;
                let kind = object.required(metadata::field::kind, list_row_kind)?;
                let sticky = object
                    .optional(metadata::field::sticky, true_only)?
                    .unwrap_or(false);
                dekto_core::ListRowMetadata::new(index, kind, sticky)
                    .map_err(Reason::from)
                    .map_err(fail)
            };
            entries.push(decode().index(position)?);
        }
        dekto_core::ListMetadata::new(&entries)
            .map_err(Reason::from)
            .map_err(fail)
    }

    /// A state or drop overlay: `style` enforces map-only decoding.
    fn overlay(&self, value: Value<'_>) -> Result<Overlay, DecodeError> {
        self.style(value).map(Overlay::new)
    }

    /// Decodes the inactive-window overlay (v53) when the object carries `field`, the key
    /// in the shape's scan list; View, Text, `TextInput` and Image each list the key.
    fn inactive_style(
        &self,
        object: &Scanned<'_, '_>,
        field: Field,
        props: &mut Props,
    ) -> Result<(), DecodeError> {
        if let Some(style) = object.optional(field, |value| self.overlay(value))? {
            props.inactive_style = style;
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
            decode(self, self.get(&object, &self.keys.set)?).field("set")?,
        ))
    }

    /// `None` without reading when the object lacks `field`; otherwise the `"keep"`,
    /// `"reset"` or `{set}` patch at `field`, with `decode` reading the set value. Like
    /// `Scanned::optional` it writes no default and is inlined always, so an absent key
    /// costs neither a call nor a store.
    #[expect(
        clippy::inline_always,
        reason = "keeps the absent-key test at each call site"
    )]
    #[inline(always)]
    fn patch_field<T>(
        &mut self,
        object: &Scanned<'_, '_>,
        field: Field,
        decode: impl FnOnce(&mut Self, Value<'_>) -> Result<T, DecodeError>,
    ) -> Result<Option<Patch<T>>, DecodeError> {
        if object.present.lacks(field.bit) {
            return Ok(None);
        }
        self.patch(object.value(field)?, decode)
            .field(field.name)
            .map(Some)
    }

    fn props_patch(&mut self, value: Value<'_>) -> Result<PropsPatch, DecodeError> {
        let object = self.scanned(value, &props_patch::keys(self.keys))?;
        let mut result = self.common_props_patch(&object)?;
        if let Some(patch) =
            self.patch_field(&object, props_patch::field::window_drag, |_, value| {
                true_only(value)
            })?
        {
            result.window_drag = patch;
        }
        let stepper = dekto_core::StepperPatch {
            date: self
                .patch_field(&object, props_patch::field::date, Decoder::date_mode)?
                .unwrap_or_default(),
            wraps: self
                .patch_field(&object, props_patch::field::wraps, |_, value| {
                    boolean(value)
                })?
                .unwrap_or_default(),
            autorepeat: self
                .patch_field(&object, props_patch::field::autorepeat, |_, value| {
                    boolean(value)
                })?
                .unwrap_or_default(),
        };
        self.slider_patch(&object, &mut result)?;
        if !stepper.is_keep() {
            result.slider.get_or_insert_with(Box::default).stepper = Some(Box::new(stepper));
        }
        result.image = self.image_patch(&object)?;
        result.layer = self.layer_patch(&object)?;
        if let Some(patch) = self.patch_field(
            &object,
            props_patch::field::focus_group,
            |decoder, value| decoder.focus_group(value),
        )? {
            result.focus_group = patch;
        }
        if let Some(patch) =
            self.patch_field(&object, props_patch::field::drop, |decoder, value| {
                decoder.drop(value)
            })?
        {
            result.drop = patch;
        }
        if let Some(patch) =
            self.patch_field(&object, props_patch::field::drop_style, |decoder, value| {
                decoder.overlay(value)
            })?
        {
            result.drop_style = patch;
        }
        if let Some(patch) = self.patch_field(
            &object,
            props_patch::field::selected_style,
            |decoder, value| decoder.overlay(value),
        )? {
            result.selected_style = patch;
        }
        if let Some(patch) =
            self.patch_field(&object, props_patch::field::number_of_lines, |_, value| {
                number_of_lines(value)
            })?
        {
            result.number_of_lines = patch;
        }
        if let Some(patch) =
            self.patch_field(&object, props_patch::field::ellipsize_mode, |_, value| {
                ellipsize_mode(value)
            })?
        {
            result.ellipsize_mode = patch;
        }
        self.view_declarations_patch(&object, &mut result)?;
        if let Some(patch) =
            self.patch_field(&object, props_patch::field::context_menu, |_, value| {
                boolean(value)
            })?
        {
            result.context_menu = patch;
        }
        if let Some(patch) =
            self.patch_field(&object, props_patch::field::selectable, |_, value| {
                boolean(value)
            })?
        {
            result.selectable = patch;
        }
        Ok(result)
    }

    /// The `layer` patch. Explicit "keep" means no change and allocates nothing, as the
    /// serde wire normalises it.
    fn layer_patch(
        &mut self,
        object: &Scanned<'_, '_>,
    ) -> Result<Option<Box<Patch<Layer>>>, DecodeError> {
        let update = self.patch_field(object, props_patch::field::layer, |decoder, value| {
            decoder.layer(value)
        })?;
        Ok(update.filter(|update| *update != Patch::Keep).map(Box::new))
    }

    fn common_props_patch(&mut self, object: &Scanned<'_, '_>) -> Result<PropsPatch, DecodeError> {
        let mut result = PropsPatch::default();
        if let Some(patch) =
            self.patch_field(object, props_patch::field::style, |decoder, value| {
                decoder.style(value).map(Into::into)
            })?
        {
            result.style = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::hover_style, |decoder, value| {
                decoder.overlay(value)
            })?
        {
            result.hover_style = patch;
        }
        if let Some(patch) = self.patch_field(
            object,
            props_patch::field::pressed_style,
            |decoder, value| decoder.overlay(value),
        )? {
            result.pressed_style = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::press, |_, value| boolean(value))?
        {
            result.press = patch;
        }
        if let Some(patch) = self.patch_field(object, props_patch::field::hidden, |_, value| {
            boolean(value)
        })? {
            result.hidden = patch;
        }
        if let Some(update) =
            self.patch_field(object, props_patch::field::list, |decoder, value| {
                decoder.list(value)
            })?
        {
            result.list = match update {
                Patch::Keep => None,
                Patch::Reset => Some(Box::new(Patch::Reset)),
                Patch::Set(config) => Some(Box::new(Patch::Set(*config))),
            };
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::scroll, |_, value| scroll(value))?
        {
            result.scroll = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::focus_style, |decoder, value| {
                decoder.overlay(value)
            })?
        {
            result.focus_style = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::focusable, |_, value| {
                boolean(value)
            })?
        {
            result.focusable = patch;
        }
        if let Some(update) = self.patch_field(
            object,
            props_patch::field::accessibility,
            Decoder::accessibility,
        )? {
            // Explicit "keep" means no change; normalise as the serde wire does.
            result.accessibility = (update != Patch::Keep).then(|| Box::new(update));
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::animating, |_, value| {
                boolean(value)
            })?
        {
            result.animating = patch;
        }
        if let Some(patch) = self.patch_field(
            object,
            props_patch::field::inactive_style,
            |decoder, value| decoder.overlay(value),
        )? {
            result.inactive_style = patch;
        }
        Ok(result)
    }

    fn slider_patch(
        &mut self,
        object: &Scanned<'_, '_>,
        result: &mut PropsPatch,
    ) -> Result<(), DecodeError> {
        let mut slider = dekto_core::SliderPatch::default();
        let mut input_default = Patch::Keep;
        let input_value = self.slider_value_patch(object, &mut slider)?;
        self.slider_default_patch(object, &mut slider, &mut input_default)?;
        if let Some(patch) = self.patch_field(object, props_patch::field::min, |_, value| {
            slider_number(value)
        })? {
            slider.min = patch;
        }
        if let Some(patch) = self.patch_field(object, props_patch::field::max, |_, value| {
            slider_number(value)
        })? {
            slider.max = patch;
        }
        if let Some(patch) = self.patch_field(object, props_patch::field::step, |_, value| {
            slider_step(value)
        })? {
            slider.step = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::disabled, |_, value| {
                boolean(value)
            })?
        {
            slider.disabled = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::value_change, |_, value| {
                boolean(value)
            })?
        {
            slider.value_change = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::slide, |_, value| boolean(value))?
        {
            slider.slide = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::track_color, |decoder, value| {
                decoder.color(value)
            })?
        {
            slider.track_color = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::fill_color, |decoder, value| {
                decoder.color(value)
            })?
        {
            slider.fill_color = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::thumb_color, |decoder, value| {
                decoder.color(value)
            })?
        {
            slider.thumb_color = patch;
        }
        result.slider = (!slider.is_keep()).then(|| Box::new(slider));
        result.input = self.input_patch(object)?;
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
        object: &Scanned<'_, '_>,
        slider: &mut dekto_core::SliderPatch,
    ) -> Result<Patch<String>, DecodeError> {
        let mut input_value = Patch::Keep;
        if let Some(update) =
            self.patch_field(object, props_patch::field::value, |decoder, value| {
                if value.is_number() {
                    Ok(SliderDefault::Number(slider_number(value)?))
                } else {
                    decoder.raw(value).map(SliderDefault::Text)
                }
            })?
        {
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
        object: &Scanned<'_, '_>,
        slider: &mut dekto_core::SliderPatch,
        input_default: &mut Patch<String>,
    ) -> Result<(), DecodeError> {
        if let Some(update) = self.patch_field(
            object,
            props_patch::field::default_value,
            |decoder, value| {
                if value.is_number() {
                    Ok(SliderDefault::Number(slider_number(value)?))
                } else {
                    decoder.raw(value).map(SliderDefault::Text)
                }
            },
        )? {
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
        object: &Scanned<'_, '_>,
    ) -> Result<Option<Box<dekto_core::ImagePatch>>, DecodeError> {
        let image = dekto_core::ImagePatch {
            source: self
                .patch_field(object, props_patch::field::source, |decoder, value| {
                    decoder.image_source(value)
                })?
                .unwrap_or_default(),
            resize_mode: self
                .patch_field(object, props_patch::field::resize_mode, |_, value| {
                    Self::resize_mode(value)
                })?
                .unwrap_or_default(),
            load_start: self
                .patch_field(object, props_patch::field::load_start, |_, value| {
                    boolean(value)
                })?
                .unwrap_or_default(),
            load: self
                .patch_field(object, props_patch::field::load, |_, value| boolean(value))?
                .unwrap_or_default(),
            error: self
                .patch_field(object, props_patch::field::error, |_, value| boolean(value))?
                .unwrap_or_default(),
        };
        Ok((!image.is_keep()).then(|| Box::new(image)))
    }

    /// Decodes the flat input-only fields of a props patch into the boxed group, or
    /// `None` when none of them changes anything. Allocates only when one is present.
    /// `default_value` and `value` are not read here: a number in either patches a
    /// slider and a string an input, so `slider_patch` reads both and fills them in.
    fn input_patch(
        &mut self,
        object: &Scanned<'_, '_>,
    ) -> Result<Option<Box<TextInputPatch>>, DecodeError> {
        const INPUT_KEYS: Presence = props_patch::placeholder
            .union(props_patch::editable)
            .union(props_patch::max_length_utf16)
            .union(props_patch::change_text)
            .union(props_patch::submit)
            .union(props_patch::multiline)
            .union(props_patch::combobox);
        if object.present.lacks(INPUT_KEYS) {
            return Ok(None);
        }
        let result = TextInputPatch {
            placeholder: self
                .patch_field(object, props_patch::field::placeholder, Decoder::raw)?
                .unwrap_or_default(),
            editable: self
                .patch_field(object, props_patch::field::editable, |_, value| {
                    boolean(value)
                })?
                .unwrap_or_default(),
            max_length_utf16: self
                .patch_field(object, props_patch::field::max_length_utf16, |_, value| {
                    usize::try_from(integer(value)?).map_err(|_| fail(Reason::Integer))
                })?
                .unwrap_or_default(),
            change_text: self
                .patch_field(object, props_patch::field::change_text, |_, value| {
                    boolean(value)
                })?
                .unwrap_or_default(),
            submit: self
                .patch_field(object, props_patch::field::submit, |_, value| {
                    boolean(value)
                })?
                .unwrap_or_default(),
            multiline: self
                .patch_field(object, props_patch::field::multiline, Decoder::multiline)?
                .unwrap_or_default(),
            combobox: self
                .patch_field(object, props_patch::field::combobox, Decoder::combobox)?
                .unwrap_or_default(),
            ..TextInputPatch::default()
        };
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
                nonnegative(self.get(&object, &self.keys.points)?).field("points")?,
            )),
            length::percent => Ok(Length::Percent(
                nonnegative(self.get(&object, &self.keys.percent)?).field("percent")?,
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
                finite(self.get(&object, &self.keys.points)?).field("points")?,
            )),
            signed_length::percent => Ok(SignedLength::Percent(
                finite(self.get(&object, &self.keys.percent)?).field("percent")?,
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
            return Err(fail(Reason::TupleLength("four", length)));
        }
        let item = |index| decode(self.element(&object, index)?).index(index);
        Ok([item(0)?, item(1)?, item(2)?, item(3)?])
    }

    fn color(&self, value: Value<'_>) -> Result<Color, DecodeError> {
        self.tuple(value, |value| {
            u8::try_from(integer(value)?).map_err(|_| fail(Reason::Integer))
        })
        .map(Color::from)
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

fn focus_group_orientation(value: Value<'_>) -> Result<FocusGroupOrientation, DecodeError> {
    match text(value, 32)?.as_str() {
        "horizontal" => Ok(FocusGroupOrientation::Horizontal),
        "vertical" => Ok(FocusGroupOrientation::Vertical),
        "both" => Ok(FocusGroupOrientation::Both),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn focus_group_activation(value: Value<'_>) -> Result<FocusGroupActivation, DecodeError> {
    match text(value, 32)?.as_str() {
        "manual" => Ok(FocusGroupActivation::Manual),
        "automatic" => Ok(FocusGroupActivation::Automatic),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn focus_group_columns(group: FocusGroup, value: Value<'_>) -> Result<FocusGroup, DecodeError> {
    // Out-of-range integers share the range error with 0 and 1025.
    let columns = u16::try_from(integer(value)?)
        .map_err(|_| fail(dekto_core::FocusGroupError::ColumnsRange.into()))?;
    group
        .with_columns(columns)
        .map_err(|error| fail(error.into()))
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

fn input_enter(value: Value<'_>) -> Result<dekto_core::InputEnter, DecodeError> {
    match text(value, 16)?.as_str() {
        "newline" => Ok(dekto_core::InputEnter::Newline),
        "submit" => Ok(dekto_core::InputEnter::Submit),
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
    let stated = decoder.get(&object, &keys.version).field("acknowledge")?;
    Ok(Acknowledgement {
        version: version(stated).field("version").field("acknowledge")?,
    })
}

pub(crate) fn batch(value: Value<'_>, keys: &Keys) -> Result<Batch, DecodeError> {
    let mut decoder = Decoder {
        keys,
        text_left: MAX_BATCH_TEXT_BYTES,
        image_left: dekto_core::MAX_BATCH_IMAGE_BYTES,
        metadata_left: std::cell::Cell::new(dekto_core::MAX_BATCH_LIST_METADATA_ENTRIES),
    };
    let object = decoder.fields(value, &[&keys.version, &keys.ops])?;
    let version = version(decoder.get(&object, &keys.version)?).field("version")?;
    let (array, length) = decoder
        .array(decoder.get(&object, &keys.ops)?, MAX_OPS)
        .field("ops")?;
    let mut ops = Vec::with_capacity(length);
    for index in 0..length {
        let value = decoder.element(&array, index).field("ops")?;
        ops.push(decoder.op(value).index(index).field("ops")?);
    }
    Ok(Batch { version, ops })
}

enum SliderDefault {
    Text(String),
    Number(f64),
}

fn image_request_id(value: Value<'_>) -> Result<dekto_core::ImageRequestId, DecodeError> {
    dekto_core::ImageRequestId::new(integer(value)?).map_err(|error| fail(error.into()))
}

fn dropped_file(value: Value<'_>) -> Result<dekto_core::DroppedFileHandle, DecodeError> {
    u32::try_from(integer(value)?)
        .ok()
        .and_then(dekto_core::DroppedFileHandle::new)
        .ok_or_else(|| fail(Reason::Integer))
}

fn slider_number(value: Value<'_>) -> Result<f64, DecodeError> {
    dekto_core::slider::validate_number(number(value)?).map_err(|error| fail(error.into()))
}

fn slider_step(value: Value<'_>) -> Result<f64, DecodeError> {
    let value = slider_number(value)?;
    if value < 0.0 {
        return Err(fail(
            dekto_core::ValueError::BelowMinimum {
                value,
                minimum: 0.0,
            }
            .into(),
        ));
    }
    Ok(value)
}

fn selection_mode(value: Value<'_>) -> Result<dekto_core::SelectionMode, DecodeError> {
    match text(value, 32)?.as_str() {
        "single" => Ok(dekto_core::SelectionMode::Single),
        "multiple" => Ok(dekto_core::SelectionMode::Multiple),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn selection_highlight(value: Value<'_>) -> Result<dekto_core::SelectionHighlight, DecodeError> {
    match text(value, 32)?.as_str() {
        "native" => Ok(dekto_core::SelectionHighlight::Native),
        "none" => Ok(dekto_core::SelectionHighlight::None),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn list_axis(value: Value<'_>) -> Result<ListAxis, DecodeError> {
    match text(value, 32)?.as_str() {
        "vertical" => Ok(ListAxis::Vertical),
        "horizontal" => Ok(ListAxis::Horizontal),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn item_extent(value: Value<'_>) -> Result<ItemExtent, DecodeError> {
    ItemExtent::new(number(value)?).map_err(|error| fail(error.into()))
}

fn estimated_item_extent(value: Value<'_>) -> Result<dekto_core::EstimatedItemExtent, DecodeError> {
    dekto_core::EstimatedItemExtent::new(number(value)?).map_err(|error| fail(error.into()))
}

fn overscan(value: Value<'_>) -> Result<Overscan, DecodeError> {
    Overscan::new(number(value)?).map_err(|error| fail(error.into()))
}

fn list_row_kind(value: Value<'_>) -> Result<dekto_core::ListRowKind, DecodeError> {
    match text(value, 32)?.as_str() {
        "item" => Ok(dekto_core::ListRowKind::Item),
        "header" => Ok(dekto_core::ListRowKind::Header),
        "decoration" => Ok(dekto_core::ListRowKind::Decoration),
        _ => Err(fail(Reason::UnknownVariant)),
    }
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
    if length > limit || length > dekto_core::MAX_ALERT_PAYLOAD_BYTES - *total {
        return Err(fail(Reason::Budget(Budget::StringBytes)));
    }
    *total += length;
    Ok(string)
}

fn alert_copy(string: &rquickjs::String<'_>, label: bool) -> Result<String, DecodeError> {
    // Checked UTF-8 conversion rejects QuickJS's encoded lone surrogates.
    let text = string.to_string().map_err(engine)?;
    if text.contains('\0') {
        return Err(fail(Reason::Alert(dekto_core::AlertValidationError::Nul)));
    }
    if label && (text.is_empty() || text.contains(['\r', '\n'])) {
        return Err(fail(Reason::Alert(dekto_core::AlertValidationError::Label)));
    }
    Ok(text)
}

fn alert_level(value: Value<'_>) -> Result<dekto_core::AlertLevel, DecodeError> {
    match text(value, 32)?.as_str() {
        "info" => Ok(dekto_core::AlertLevel::Info),
        "warning" => Ok(dekto_core::AlertLevel::Warning),
        "critical" => Ok(dekto_core::AlertLevel::Critical),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn alert_button_style(
    value: Value<'_>,
    cancel: &mut bool,
) -> Result<dekto_core::AlertButtonStyle, DecodeError> {
    use dekto_core::AlertValidationError::{CancelCount, Destructive};
    match text(value, 32)?.as_str() {
        "default" => Ok(dekto_core::AlertButtonStyle::Default),
        "cancel" if *cancel => Err(fail(Reason::Alert(CancelCount))),
        "cancel" => {
            *cancel = true;
            Ok(dekto_core::AlertButtonStyle::Cancel)
        }
        "destructive" => Err(fail(Reason::Alert(Destructive))),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

struct AlertButtonInput<'js> {
    text: rquickjs::String<'js>,
    style: dekto_core::AlertButtonStyle,
}

/// Decodes only bounded owned data; never emits a request or mutates the tree.
pub(crate) fn alert(
    value: Value<'_>,
    keys: &Keys,
    request_id: dekto_core::AlertRequestId,
) -> Result<dekto_core::AlertRequest, DecodeError> {
    scan_list! { alert { root, title, buttons, level, message } }

    let decoder = Decoder {
        keys,
        text_left: 0,
        image_left: 0,
        metadata_left: std::cell::Cell::new(0),
    };
    let object = decoder.alert_object(value, &alert::keys(keys))?;
    for field in [
        alert::field::root,
        alert::field::title,
        alert::field::buttons,
        alert::field::level,
    ] {
        object.require(field)?;
    }
    let root = object.required(alert::field::root, id)?;
    let level = object.required(alert::field::level, alert_level)?;
    let mut total = 0;
    let title = object.required(alert::field::title, |value| {
        alert_string(value, dekto_core::MAX_ALERT_TITLE_BYTES, &mut total)
    })?;
    let message = object.optional(alert::field::message, |value| {
        alert_string(value, dekto_core::MAX_ALERT_MESSAGE_BYTES, &mut total)
    })?;
    let inputs = object.required(alert::field::buttons, |value| {
        decoder.alert_buttons(value, &mut total)
    })?;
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
            dekto_core::AlertValidationError::EmptyContent,
        )));
    }
    let buttons = inputs
        .iter()
        .enumerate()
        .map(|(index, input)| {
            Ok(dekto_core::AlertButton {
                text: alert_copy(&input.text, true).field("text").index(index)?,
                style: input.style,
            })
        })
        .collect::<Result<_, DecodeError>>()
        .field("buttons")?;
    Ok(dekto_core::AlertRequest {
        id: request_id,
        root,
        title,
        message,
        buttons,
        level,
    })
}

impl<'keys> Decoder<'keys> {
    fn alert_buttons<'js>(
        &self,
        buttons_value: Value<'js>,
        total: &mut usize,
    ) -> Result<Vec<AlertButtonInput<'js>>, DecodeError> {
        let is_array: bool = self
            .keys
            .array_is_array
            .clone()
            .restore(buttons_value.ctx())
            .map_err(engine)?
            .call((buttons_value.clone(),))
            .map_err(engine)?;
        if !is_array {
            return Err(fail(Reason::Type("array")));
        }
        let buttons = buttons_value
            .into_object()
            .ok_or_else(|| fail(Reason::Type("array")))?;
        let length = self.array_length(&buttons)?;
        if length == 0 || length > dekto_core::MAX_ALERT_BUTTONS {
            return Err(fail(Reason::Alert(
                dekto_core::AlertValidationError::ButtonCount,
            )));
        }
        let mut inputs = Vec::with_capacity(length);
        let mut cancel = false;
        for index in 0..length {
            let value = self.element(&buttons, index)?;
            inputs.push(self.alert_button(value, &mut cancel, total).index(index)?);
        }

        Ok(inputs)
    }

    /// Decodes a button; `cancel` is whether an earlier one took the only cancel style.
    fn alert_button<'js>(
        &self,
        value: Value<'js>,
        cancel: &mut bool,
        total: &mut usize,
    ) -> Result<AlertButtonInput<'js>, DecodeError> {
        scan_list! { alert_button { text, style } }

        let button = self.alert_object(value, &alert_button::keys(self.keys))?;
        button.require(alert_button::field::text)?;
        let style = button
            .optional(alert_button::field::style, |value| {
                alert_button_style(value, cancel)
            })?
            .unwrap_or(dekto_core::AlertButtonStyle::Default);
        Ok(AlertButtonInput {
            text: button.required(alert_button::field::text, |value| {
                alert_string(value, dekto_core::MAX_ALERT_LABEL_BYTES, total)
            })?,
            style,
        })
    }

    fn alert_object<'js>(
        &self,
        value: Value<'js>,
        allowed: &[&Persistent<Atom<'static>>],
    ) -> Result<Scanned<'keys, 'js>, DecodeError> {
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
        self.scanned(value, allowed)
    }
}

fn standard_menu(value: Value<'_>) -> Result<dekto_core::StandardMenu, DecodeError> {
    match text(value, 16)?.as_str() {
        "edit" => Ok(dekto_core::StandardMenu::Edit),
        "window" => Ok(dekto_core::StandardMenu::Window),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn menu_role(value: Value<'_>) -> Result<dekto_core::MenuRole, DecodeError> {
    use dekto_core::MenuRole;
    match text(value, 16)?.as_str() {
        "about" => Ok(MenuRole::About),
        "hide" => Ok(MenuRole::Hide),
        "hideOthers" => Ok(MenuRole::HideOthers),
        "showAll" => Ok(MenuRole::ShowAll),
        "quit" => Ok(MenuRole::Quit),
        "undo" => Ok(MenuRole::Undo),
        "redo" => Ok(MenuRole::Redo),
        "cut" => Ok(MenuRole::Cut),
        "copy" => Ok(MenuRole::Copy),
        "paste" => Ok(MenuRole::Paste),
        "selectAll" => Ok(MenuRole::SelectAll),
        "minimize" => Ok(MenuRole::Minimize),
        "zoom" => Ok(MenuRole::Zoom),
        "close" => Ok(MenuRole::Close),
        "services" => Ok(MenuRole::Services),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn menu_item_token(value: Value<'_>) -> Result<dekto_core::MenuItemToken, DecodeError> {
    dekto_core::MenuItemToken::new(integer(value)?).map_err(|error| fail(error.into()))
}

fn menu_modifier(value: Value<'_>) -> Result<dekto_core::MenuModifier, DecodeError> {
    match text(value, 8)?.as_str() {
        "cmd" => Ok(dekto_core::MenuModifier::Cmd),
        "ctrl" => Ok(dekto_core::MenuModifier::Ctrl),
        "alt" => Ok(dekto_core::MenuModifier::Alt),
        "shift" => Ok(dekto_core::MenuModifier::Shift),
        _ => Err(fail(Reason::UnknownVariant)),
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

fn ellipsize_mode(value: Value<'_>) -> Result<dekto_core::EllipsizeMode, DecodeError> {
    use dekto_core::EllipsizeMode;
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
#[path = "decode/scroll_tests.rs"]
mod scroll_tests;

#[cfg(test)]
#[path = "decode/menu_tests.rs"]
mod menu_tests;
