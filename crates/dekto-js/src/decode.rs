//! Decodes what a bundle hands native, a commit's op batch, the protocol
//! acknowledgement and an alert request, from engine values into `dekto_core`
//! types. Every input is untrusted (AGENTS.md invariant 6): a malformed value fails
//! with a `DecodeError` that names its path, an unknown key fails rather than being
//! ignored, and every string and collection is checked against its limit before it
//! is copied out of the engine.
//!
//! This file holds the entry points, the interned `Keys`, the error contract, the
//! scan lists every decoder reads through and the primitive readers. Each shape's
//! decoder lives in a submodule.
use dekto_core::{
    Acknowledgement, Batch, Finite, FontFamilies, MAX_BATCH_TEXT_BYTES, MAX_OPS, MAX_TEXT_BYTES,
    NodeId, NonNegative, ValueError,
};
use rquickjs::{Atom, Ctx, Object, Persistent, Value};

pub(crate) use alert_request::alert;

/// The keys of one scan list that an object carries, one bit per key in list order.
/// By convention decoders take single-key values only from `scan_list!`, which derives
/// each bit from the key's place in the list, so no presence test names a bit by
/// number; only the scan machinery (`scan_object`, `exact_object`) works on places.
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
    error.path.key(name);
    error
}

// Declared after `scan_list!`, which the decoders use, and each with `#[path]`: the
// host bench includes this file by path, and a plain `mod` would then resolve beside
// it instead of under `decode/`.
#[path = "decode/kind_props.rs"]
mod kind_props;

#[path = "decode/accessibility.rs"]
mod accessibility;

#[path = "decode/layer.rs"]
mod layer;

#[path = "decode/list_config.rs"]
mod list_config;

#[path = "decode/style_object.rs"]
mod style_object;

#[path = "decode/view_declarations.rs"]
mod view_declarations;

#[path = "decode/split_values.rs"]
mod split_values;

#[path = "decode/values.rs"]
mod values;

#[path = "decode/patch.rs"]
mod patch;

#[path = "decode/ops.rs"]
mod ops;

#[path = "decode/window_declarations.rs"]
mod window_declarations;

#[path = "decode/status_items.rs"]
mod status_items;

#[path = "decode/alert_request.rs"]
mod alert_request;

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

/// One step of an error path: a key, named statically for a known key or copied for
/// an unknown one, or an array index.
#[derive(Debug)]
enum Segment {
    Key(std::borrow::Cow<'static, str>),
    Index(usize),
}

/// Where a decode error happened, innermost segment first so each caller pushes its
/// own step as the error unwinds. Displays outermost first, keys joined with `.` and
/// indexes as `[n]`, followed by `: ` unless empty.
#[derive(Debug, Default)]
struct Path(Vec<Segment>);

impl Path {
    fn key(&mut self, name: impl Into<std::borrow::Cow<'static, str>>) {
        self.0.push(Segment::Key(name.into()));
    }
}

impl std::fmt::Display for Path {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (index, segment) in self.0.iter().rev().enumerate() {
            match segment {
                Segment::Key(name) => {
                    if index != 0 {
                        formatter.write_str(".")?;
                    }
                    formatter.write_str(name)?;
                }
                Segment::Index(index) => write!(formatter, "[{index}]")?,
            }
        }
        if !self.0.is_empty() {
            formatter.write_str(": ")?;
        }
        Ok(())
    }
}

/// The budget a string or collection exceeded. The spellings are part of the error
/// contract pinned in docs/protocol.md and the tests, mixed as they are.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Budget {
    #[error("string bytes")]
    StringBytes,
    #[error("image_bytes")]
    ImageBytes,
    #[error("batch_image_bytes")]
    BatchImageBytes,
    #[error("text_bytes")]
    TextBytes,
    #[error("batch_text_bytes")]
    BatchTextBytes,
    #[error("array entries")]
    ArrayEntries,
    #[error("batch_list_metadata_entries")]
    BatchListMetadataEntries,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum Reason {
    #[error(transparent)]
    Menu(#[from] dekto_core::MenuBarError),
    #[error(transparent)]
    StatusItems(#[from] dekto_core::StatusItemsError),
    #[error(transparent)]
    Alert(#[from] dekto_core::AlertValidationError),
    #[error(transparent)]
    Scroll(#[from] dekto_core::ScrollError),
    #[error(transparent)]
    Window(#[from] dekto_core::WindowSpecError),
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
    /// The batch's `ops` holds more than `MAX_OPS` entries: worded as any array over its
    /// budget, and it keeps the count for the stop report.
    #[error("array entries budget exceeded")]
    TooManyOps(usize),
    #[error("engine property/conversion exception: {0}")]
    Engine(rquickjs::Error),
    #[error("expected exactly one variant")]
    VariantCount,
    #[error("expected {0} tuple entries, got {1}")]
    TupleLength(&'static str, usize),
    #[error("missing required field")]
    MissingField,
}

/// A rejected input: the reason, after the path to the value that caused it. Its
/// message is the decode error JS sees, byte for byte.
#[derive(Debug, thiserror::Error)]
#[error("{path}{reason}")]
pub(crate) struct DecodeError {
    path: Path,
    reason: Reason,
}

impl DecodeError {
    /// How many operations the batch held, if it was refused for holding more than
    /// `MAX_OPS`.
    #[allow(
        dead_code,
        reason = "the decode bench compiles this file without the session that reads it"
    )]
    pub(crate) fn too_many_ops(&self) -> Option<usize> {
        match self.reason {
            Reason::TooManyOps(count) => Some(count),
            _ => None,
        }
    }
}

fn fail(reason: Reason) -> DecodeError {
    DecodeError {
        path: Path::default(),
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
            error.path.key(name);
            error
        })
    }

    fn index(self, index: usize) -> Self {
        self.map_err(|mut error| {
            error.path.0.push(Segment::Index(index));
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
    preferred,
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
    open_window,
    close_window,
    resizable,
    closable,
    titlebar,
    transparent,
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
    status_items,
    icon,
    symbol,
    template,
    activates,
    scroll_list,
    view_position,
    view_offset,
    end,
    animated,
    focus,
    focused,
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
    append_text,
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
    secure,
    frame,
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
    focus_ring,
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
    stick_to_end,
    at_end_change,
    layout_change,
    default_action,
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

// The keys every props shape lists first, in this order: `common_props` and its two
// halves read these bits on the presence of any shape that declares `common` as its
// prefix.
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

// View props. The `common` keys come first; only `view_props` reads the rest.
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
        focus_ring,
        chevron,
        focus_entry,
        inactive_style,
        toolbar,
        stick_to_end,
        at_end_change,
        layout_change,
        default_action,
    }
}

// Text props: no `scroll`, `list` or other View-only key, so a Text that names one
// fails as an unknown field.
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
        layout_change,
    }
}

// Every key a props patch may carry; 63 keys, so the mask is wider than 32 bits.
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
        secure,
        frame,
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
        focus_ring,
        combobox,
        date,
        chevron,
        focus_entry,
        inactive_style,
        toolbar,
        stick_to_end,
        at_end_change,
        layout_change,
        default_action,
    }
}

struct Decoder<'keys> {
    keys: &'keys Keys,
    /// The families this session's `Startup::fonts` declares: the only names
    /// `font_family` accepts besides the generic two.
    families: &'keys FontFamilies,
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

/// Any `u32`, like serde's: a protocol version, a focus group's entry position or a
/// list row index or count.
fn u32_integer(value: Value<'_>) -> Result<u32, DecodeError> {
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

/// A `dekto_core::wire_enum!` value: a string of at most `MAX_BYTES` UTF-8 bytes that is
/// one of `T`'s spellings. Any other string is an unknown variant; a longer one or a
/// non-string fails as [`text()`] does.
fn variant<T: dekto_core::WireEnum, const MAX_BYTES: usize>(
    value: Value<'_>,
) -> Result<T, DecodeError> {
    T::from_wire(&text(value, MAX_BYTES)?).ok_or_else(|| fail(Reason::UnknownVariant))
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

    /// `scanned` for an exact shape: every key of `allowed` must be present as well.
    /// The first one missing, in list order, fails with a missing-field error at its
    /// name before any key is read.
    fn exact<'js>(
        &self,
        value: Value<'js>,
        allowed: &[&Persistent<Atom<'static>>],
    ) -> Result<Scanned<'keys, 'js>, DecodeError> {
        self.exact_object(object(value)?, allowed)
    }

    /// `exact` on an object already known to be one.
    fn exact_object<'js>(
        &self,
        object: Object<'js>,
        allowed: &[&Persistent<Atom<'static>>],
    ) -> Result<Scanned<'keys, 'js>, DecodeError> {
        let object = self.scanned_object(object, allowed)?;
        if let Some((index, key)) = allowed
            .iter()
            .enumerate()
            .find(|(index, _)| object.present.0 & (1 << index) == 0)
        {
            debug_assert!(index < allowed.len());
            let mut error = fail(Reason::MissingField);
            error.path.key(self.keys.name(key));
            return Err(error);
        }
        Ok(object)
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
                error.path.key(unknown_name(&atom)?);
                return Err(error);
            }
        }
        Ok((object, Presence(present)))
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
}

pub(crate) fn acknowledgement(
    value: Value<'_>,
    keys: &Keys,
) -> Result<Acknowledgement, DecodeError> {
    scan_list! { acknowledgement { version } }

    let decoder = Decoder {
        keys,
        families: &FontFamilies::default(),
        text_left: 0,
        image_left: 0,
        metadata_left: std::cell::Cell::new(0),
    };
    let version = decoder
        .exact(value, &acknowledgement::keys(keys))
        .and_then(|object| object.required(acknowledgement::field::version, u32_integer))
        .field("acknowledge")?;
    Ok(Acknowledgement { version })
}

/// Decodes one commit's batch. A `font_family` name decodes only when `families`, the
/// session's declared set, holds it.
pub(crate) fn batch(
    value: Value<'_>,
    keys: &Keys,
    families: &FontFamilies,
) -> Result<Batch, DecodeError> {
    scan_list! { batch { version, ops } }

    let mut decoder = Decoder {
        keys,
        families,
        text_left: MAX_BATCH_TEXT_BYTES,
        image_left: dekto_core::MAX_BATCH_IMAGE_BYTES,
        metadata_left: std::cell::Cell::new(dekto_core::MAX_BATCH_LIST_METADATA_ENTRIES),
    };
    let object = decoder.exact(value, &batch::keys(keys))?;
    let version = object.required(batch::field::version, u32_integer)?;
    let ops = object.required(batch::field::ops, |value| {
        let (array, length) = decoder.array(value, usize::MAX)?;
        if length > MAX_OPS {
            return Err(fail(Reason::TooManyOps(length)));
        }
        let mut ops = Vec::with_capacity(length);
        for index in 0..length {
            let value = decoder.element(&array, index)?;
            ops.push(decoder.op(value).index(index)?);
        }
        Ok(ops)
    })?;
    Ok(Batch { version, ops })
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
