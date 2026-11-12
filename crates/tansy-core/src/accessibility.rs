use crate::ValueError;

/// Maximum UTF-8 bytes of one accessibility label, hint, tooltip or value text.
pub const MAX_ACCESSIBILITY_TEXT_BYTES: usize = 4096;

/// Closed catalogue of declared accessibility roles. Wire names are lowercase.
///
/// `None` is not the same as an absent role: it removes a node that would otherwise
/// get an implicit role from the published tree, re-parenting its semantic children.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "lowercase"))]
pub enum AccessibilityRole {
    /// Transparent: not published even where an implicit role would apply.
    None,
    /// Activatable control.
    Button,
    /// Navigation target.
    Link,
    /// Static text.
    Text,
    /// Section heading.
    Header,
    /// Graphic.
    Image,
    /// Two- or three-state check box; see `AccessibilityState::checked`.
    CheckBox,
    /// On/off switch.
    Switch,
    /// One choice of a radio group.
    Radio,
    /// Container of radio buttons.
    RadioGroup,
    /// One tab of a tab list.
    Tab,
    /// Container of tabs.
    TabList,
    /// Container of list items.
    List,
    /// Menu container.
    Menu,
    /// One menu entry.
    MenuItem,
    /// A menu entry that toggles; see `AccessibilityState::checked` (v24).
    MenuItemCheckBox,
    /// One choice of a group of menu entries; see `AccessibilityState::checked` (v24).
    MenuItemRadio,
    /// Container of tool controls.
    Toolbar,
    /// Important, time-sensitive message.
    Alert,
    /// Editable text field. `TextInput` publishes this role natively without it.
    TextBox,
    /// Dialog window content, such as the root View of a modal layer.
    Dialog,
    /// Dialog that conveys an urgent message and expects a response.
    AlertDialog,
    /// Closed control that opens a list of choices and shows the chosen one as its
    /// `value` (v25). Wire `combobox`; not an editable text field.
    ComboBox,
}

/// A non-empty accessibility label, hint, tooltip or value text of at most
/// `MAX_ACCESSIBILITY_TEXT_BYTES` UTF-8 bytes. The empty string has no value of this
/// type: it means "absent".
// A boxed slice has no spare capacity word, so each optional text costs 16 bytes of
// the declaration box (asserted below `Accessibility`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessibilityText(Box<str>);

impl AccessibilityText {
    /// Validates a label, hint, tooltip or value text; the empty string yields `None`,
    /// the same as absent.
    ///
    /// # Errors
    /// Returns `AccessibilityTextLength` for text over `MAX_ACCESSIBILITY_TEXT_BYTES`.
    pub fn new(text: String) -> Result<Option<Self>, ValueError> {
        if text.len() > MAX_ACCESSIBILITY_TEXT_BYTES {
            return Err(ValueError::AccessibilityTextLength { bytes: text.len() });
        }
        Ok((!text.is_empty()).then(|| Self(text.into_boxed_str())))
    }

    /// The text, between 1 and `MAX_ACCESSIBILITY_TEXT_BYTES` UTF-8 bytes.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The current value of a control, such as the chosen item of a `combobox` (v25). On
/// the wire it is the exact object `{"text": STRING}`; `{}` and `{"text": ""}` equal an
/// absent value, so a present value always has text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessibilityValue {
    /// The value as assistive technology reads it.
    pub text: AccessibilityText,
}

/// Check-box state: unchecked, checked or indeterminate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Checked {
    /// Not checked; wire `false`.
    False,
    /// Checked; wire `true`.
    True,
    /// Indeterminate; wire `"mixed"`.
    Mixed,
}

/// Declared widget state. `disabled` and `busy` are flags whose `false` equals absence;
/// `selected`, `checked` and `expanded` are tri-state, because "not selectable" (absent)
/// differs from "not selected" (`false`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(
        from = "crate::protocol::MapOnly<wire::State>",
        into = "crate::protocol::MapOnly<wire::State>"
    )
)]
pub struct AccessibilityState {
    /// The control cannot be operated.
    pub disabled: bool,
    /// Selection state, if the node is selectable.
    pub selected: Option<bool>,
    /// Check state, if the node is checkable.
    pub checked: Option<Checked>,
    /// Expansion state, if the node is expandable.
    pub expanded: Option<bool>,
    /// The node's content is being updated.
    pub busy: bool,
}

impl AccessibilityState {
    /// Whether the state declares nothing, which equals an absent `state` field.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// One node's declared accessibility semantics: the whole-object `accessibility` prop
/// of View, Text, `TextInput` and Image. Every field is optional. An empty declaration
/// (`Accessibility::default()`) is the same value as no declaration; the tree stores
/// both as `None`. It affects neither layout nor paint; a `tooltip` change only
/// changes which nodes take hover (`NodeChange::tooltip`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(
        from = "crate::protocol::MapOnly<wire::Accessibility>",
        into = "crate::protocol::MapOnly<wire::Accessibility>"
    )
)]
pub struct Accessibility {
    /// Declared role; absent means the node's implicit role.
    pub role: Option<AccessibilityRole>,
    /// Accessible name.
    pub label: Option<AccessibilityText>,
    /// Longer description of the result of acting on the node.
    pub hint: Option<AccessibilityText>,
    /// Text native shows in a tooltip while the pointer rests on the node (v25).
    pub tooltip: Option<AccessibilityText>,
    /// Current value, such as a `combobox`'s chosen item (v25).
    pub value: Option<AccessibilityValue>,
    /// Hide this node and its subtree from assistive technology only.
    pub hidden: bool,
    /// Declared widget state.
    pub state: AccessibilityState,
}

impl Accessibility {
    /// Whether nothing is declared, which equals an absent `accessibility` prop.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// UTF-8 bytes of the label, hint, tooltip and value text, which count toward the
    /// text budgets.
    #[must_use]
    pub fn text_bytes(&self) -> usize {
        let value = self.value.as_ref().map(|value| &value.text);
        [
            self.label.as_ref(),
            self.hint.as_ref(),
            self.tooltip.as_ref(),
            value,
        ]
        .into_iter()
        .flatten()
        .map(|text| text.0.len())
        .sum()
    }
}

// Every node with any declaration pays for this box, and List rows often declare a
// label. Four optional texts at 16 bytes each plus the role, `hidden` and state bytes
// round up to 72; the v25 value text is the 16 bytes over the earlier 56. Nodes without
// a declaration pay nothing, because `Props` holds the box, not the record.
const _: () = assert!(size_of::<Accessibility>() <= 72);

/// Canonical retained form: an empty declaration is stored as `None`.
pub(crate) fn canonical(declaration: Option<Box<Accessibility>>) -> Option<Box<Accessibility>> {
    declaration.filter(|declaration| !declaration.is_empty())
}

/// Text bytes a retained declaration charges to the tree's text budget.
pub(crate) fn declaration_bytes(declaration: Option<&Accessibility>) -> usize {
    declaration.map_or(0, Accessibility::text_bytes)
}

/// Decodes a present `accessibility` field into its canonical form. `null` fails,
/// because `Accessibility` only decodes from an object.
#[cfg(feature = "serde")]
pub(crate) fn decode_declaration<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Box<Accessibility>>, D::Error> {
    let declaration: Accessibility = serde::Deserialize::deserialize(deserializer)?;
    Ok(canonical(Some(Box::new(declaration))))
}

#[cfg(feature = "serde")]
mod wire {
    use super::{
        AccessibilityRole, AccessibilityText, AccessibilityValue, Checked,
        MAX_ACCESSIBILITY_TEXT_BYTES,
    };
    use crate::protocol::MapOnly;

    #[derive(serde::Serialize, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct Accessibility {
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )]
        role: Option<AccessibilityRole>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            serialize_with = "serialize_text",
            deserialize_with = "deserialize_text"
        )]
        label: Option<AccessibilityText>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            serialize_with = "serialize_text",
            deserialize_with = "deserialize_text"
        )]
        hint: Option<AccessibilityText>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            serialize_with = "serialize_text",
            deserialize_with = "deserialize_text"
        )]
        tooltip: Option<AccessibilityText>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )]
        value: Option<MapOnly<Value>>,
        #[serde(default, skip_serializing_if = "is_false")]
        hidden: bool,
        #[serde(default, skip_serializing_if = "super::AccessibilityState::is_empty")]
        state: super::AccessibilityState,
    }

    /// An absent `text` is allowed so later keys can stand alone; with no other key the
    /// object is empty and equals an absent value.
    #[derive(serde::Serialize, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct Value {
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            serialize_with = "serialize_text",
            deserialize_with = "deserialize_text"
        )]
        text: Option<AccessibilityText>,
    }

    #[derive(serde::Serialize, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct State {
        #[serde(default, skip_serializing_if = "is_false")]
        disabled: bool,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )]
        selected: Option<bool>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            serialize_with = "serialize_checked",
            deserialize_with = "deserialize_checked"
        )]
        checked: Option<Checked>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "present"
        )]
        expanded: Option<bool>,
        #[serde(default, skip_serializing_if = "is_false")]
        busy: bool,
    }

    // serde passes skipped fields by reference.
    #[allow(clippy::trivially_copy_pass_by_ref)]
    fn is_false(value: &bool) -> bool {
        !*value
    }

    /// A present field; unlike a plain `Option` field, `null` fails.
    fn present<'de, D: serde::Deserializer<'de>, T: serde::Deserialize<'de>>(
        deserializer: D,
    ) -> Result<Option<T>, D::Error> {
        T::deserialize(deserializer).map(Some)
    }

    // serde passes the field by reference.
    #[allow(clippy::ref_option)]
    fn serialize_text<S: serde::Serializer>(
        text: &Option<AccessibilityText>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(text.as_ref().map_or("", AccessibilityText::as_str))
    }

    /// Checks the length before copying, then maps the empty string to absent.
    fn deserialize_text<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<AccessibilityText>, D::Error> {
        struct Bounded;

        impl serde::de::Visitor<'_> for Bounded {
            type Value = Option<AccessibilityText>;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a string of at most 4096 UTF-8 bytes")
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                if value.len() > MAX_ACCESSIBILITY_TEXT_BYTES {
                    return Err(E::custom("accessibility text exceeds 4096 bytes"));
                }
                AccessibilityText::new(value.to_owned()).map_err(E::custom)
            }
        }

        deserializer.deserialize_str(Bounded)
    }

    // serde passes the field by reference.
    #[allow(clippy::ref_option, clippy::trivially_copy_pass_by_ref)]
    fn serialize_checked<S: serde::Serializer>(
        checked: &Option<Checked>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match checked {
            Some(Checked::Mixed) => serializer.serialize_str("mixed"),
            Some(Checked::True) => serializer.serialize_bool(true),
            Some(Checked::False) | None => serializer.serialize_bool(false),
        }
    }

    fn deserialize_checked<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Checked>, D::Error> {
        struct CheckedVisitor;

        impl serde::de::Visitor<'_> for CheckedVisitor {
            type Value = Option<Checked>;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("true, false or \"mixed\"")
            }

            fn visit_bool<E: serde::de::Error>(self, value: bool) -> Result<Self::Value, E> {
                Ok(Some(if value { Checked::True } else { Checked::False }))
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                if value == "mixed" {
                    Ok(Some(Checked::Mixed))
                } else {
                    Err(E::invalid_value(serde::de::Unexpected::Str(value), &self))
                }
            }
        }

        deserializer.deserialize_any(CheckedVisitor)
    }

    impl From<MapOnly<Accessibility>> for super::Accessibility {
        fn from(MapOnly(wire): MapOnly<Accessibility>) -> Self {
            Self {
                role: wire.role,
                label: wire.label,
                hint: wire.hint,
                tooltip: wire.tooltip,
                value: wire
                    .value
                    .and_then(|MapOnly(value)| value.text)
                    .map(|text| AccessibilityValue { text }),
                hidden: wire.hidden,
                state: wire.state,
            }
        }
    }

    impl From<super::Accessibility> for MapOnly<Accessibility> {
        fn from(declaration: super::Accessibility) -> Self {
            MapOnly(Accessibility {
                role: declaration.role,
                label: declaration.label,
                hint: declaration.hint,
                tooltip: declaration.tooltip,
                value: declaration.value.map(|value| {
                    MapOnly(Value {
                        text: Some(value.text),
                    })
                }),
                hidden: declaration.hidden,
                state: declaration.state,
            })
        }
    }

    impl From<MapOnly<State>> for super::AccessibilityState {
        fn from(MapOnly(wire): MapOnly<State>) -> Self {
            Self {
                disabled: wire.disabled,
                selected: wire.selected,
                checked: wire.checked,
                expanded: wire.expanded,
                busy: wire.busy,
            }
        }
    }

    impl From<super::AccessibilityState> for MapOnly<State> {
        fn from(state: super::AccessibilityState) -> Self {
            MapOnly(State {
                disabled: state.disabled,
                selected: state.selected,
                checked: state.checked,
                expanded: state.expanded,
                busy: state.busy,
            })
        }
    }
}
