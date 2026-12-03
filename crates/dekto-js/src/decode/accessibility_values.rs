//! The accessibility role value: one exact wire spelling per role, anything else an
//! unknown variant.
use super::{DecodeError, Reason, fail, text};
use dekto_core::AccessibilityRole;
use rquickjs::Value;

pub(super) fn role(value: Value<'_>) -> Result<AccessibilityRole, DecodeError> {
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
