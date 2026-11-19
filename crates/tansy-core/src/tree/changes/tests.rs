use super::{InputReply, NodeChange, SliderReply, has_changes};
use crate::{FIRST_NODE_ID, NodeId};

/// A flag's field name and a setter that raises only that flag.
type Flag = (&'static str, fn(&mut NodeChange));

// Some flags (`layout_style`, `tooltip`) never occur alone in a real commit, so the
// records are built directly: a commit-driven test could not isolate every field.
#[test]
fn a_record_is_kept_when_any_single_flag_or_declaration_bit_is_set() {
    let empty = NodeChange::new(NodeId::new(FIRST_NODE_ID).unwrap());
    assert!(!has_changes(&empty), "an empty record reports nothing");

    // No `..`: adding a field to `NodeChange` fails to compile here until it is
    // added to `flags` below.
    let NodeChange {
        id: _,
        created: _,
        style: _,
        layout_style: _,
        hover_style: _,
        focus_style: _,
        pressed_style: _,
        press: _,
        focusable: _,
        hidden: _,
        scroll: _,
        list: _,
        list_rows: _,
        input: _,
        image: _,
        indicator: _,
        slider: _,
        accessibility: _,
        tooltip: _,
        declaration_changes: _,
        input_reply: _,
        slider_reply: _,
        text: _,
        parent: _,
        children: _,
    } = empty;
    let flags: [Flag; 23] = [
        ("created", |change| change.created = true),
        ("style", |change| change.style = true),
        ("layout_style", |change| change.layout_style = true),
        ("hover_style", |change| change.hover_style = true),
        ("focus_style", |change| change.focus_style = true),
        ("pressed_style", |change| change.pressed_style = true),
        ("press", |change| change.press = true),
        ("focusable", |change| change.focusable = true),
        ("hidden", |change| change.hidden = true),
        ("scroll", |change| change.scroll = true),
        ("list", |change| change.list = true),
        ("list_rows", |change| change.list_rows = true),
        ("input", |change| change.input = true),
        ("image", |change| change.image = true),
        ("indicator", |change| change.indicator = true),
        ("slider", |change| change.slider = true),
        ("accessibility", |change| change.accessibility = true),
        ("tooltip", |change| change.tooltip = true),
        ("input_reply", |change| {
            change.input_reply = Some(InputReply::Ack);
        }),
        ("slider_reply", |change| {
            change.slider_reply = Some(SliderReply::Ack);
        }),
        ("text", |change| change.text = true),
        ("parent", |change| change.parent = true),
        ("children", |change| change.children = true),
    ];
    for (name, set) in flags {
        let mut change = empty;
        set(&mut change);
        assert!(has_changes(&change), "{name} alone must keep the record");
    }

    for bit in 0..u8::BITS {
        let change = NodeChange {
            declaration_changes: 1 << bit,
            ..empty
        };
        let visible = [
            change.split(),
            change.selection(),
            change.selected_style(),
            change.drop_style(),
            change.layer(),
            change.focus_group(),
            change.selection_reply().is_some(),
        ];
        assert!(
            visible.contains(&true),
            "declaration bit {bit} is read by a public accessor"
        );
        assert!(
            has_changes(&change),
            "declaration bit {bit} alone must keep the record"
        );
    }
}
