//! `stick_to_end`, `at_end_change` and `layout_change` (CTL-1), and `default_action`
//! (HUE-1), through the live engine: the decoder's four props and the list field, both
//! events' wire shapes, and the two latest channels they arrive on.
use super::*;
use crate::log::{ENTRY_OVERHEAD_BYTES, EventLog};
use dekto_core::{
    EventKind, Finite, Kind, LayoutChange, ListRange, NodeId, NonNegative, Op, Patch, Props,
    PropsPatch, SelectionChange, SelectionRange,
};

/// Each prop, with how to read it from a create and from a patch.
type Interest = (
    &'static str,
    fn(&Props) -> bool,
    fn(&PropsPatch) -> &Patch<bool>,
);

const INTERESTS: [Interest; 4] = [
    (
        "stick_to_end",
        |props| props.stick_to_end,
        |patch| &patch.stick_to_end,
    ),
    (
        "at_end_change",
        |props| props.at_end_change,
        |patch| &patch.at_end_change,
    ),
    (
        "layout_change",
        |props| props.layout_change,
        |patch| &patch.layout_change,
    ),
    (
        "default_action",
        |props| props.default_action,
        |patch| &patch.default_action,
    ),
];

/// A kind's name, its props as JS up to where one more field fits, and whether it takes
/// `layout_change`. Only the View takes the other props.
const KINDS: [(&str, &str, bool); 7] = [
    ("view", "view:{", true),
    ("text", "text:{", true),
    ("text_input", "text_input:{", true),
    (
        "image",
        "image:{source:{request:1,value:{bundle:'a.png'}},",
        true,
    ),
    ("slider", "slider:{", false),
    ("stepper", "stepper:{", false),
    ("activity_indicator", "activity_indicator:{", false),
];

fn frame(node: u64, width: f64) -> Result<Event, Box<dyn StdError>> {
    Ok(Event {
        node: NodeId::new(node)?,
        kind: EventKind::LayoutChange(LayoutChange {
            x: Finite::new(-0.5)?,
            y: Finite::new(2.25)?,
            width: NonNegative::new(width)?,
            height: NonNegative::new(0.0)?,
        }),
    })
}

fn at_end(node: u64, at_end: bool) -> Result<Event, Box<dyn StdError>> {
    Ok(Event {
        node: NodeId::new(node)?,
        kind: EventKind::AtEndChange { at_end },
    })
}

fn props_of(kind: &Kind) -> Option<&Props> {
    match kind {
        Kind::View(props) | Kind::Text(props) => Some(props),
        Kind::TextInput(input) => Some(&input.props),
        Kind::Image(image) => Some(&image.props),
        _ => None,
    }
}

#[test]
fn each_prop_decodes_on_the_kinds_that_take_it() -> TestResult {
    for (name, read, _) in INTERESTS {
        for (kind, prefix, takes_layout) in KINDS {
            let takes = match name {
                "layout_change" => takes_layout,
                _ => kind == "view",
            };
            if !takes {
                assert_create_rejected(prefix, &format!("{name}:true"), "ops[0]")?;
                continue;
            }
            for (fields, expected) in [
                (String::new(), false),
                (format!("{name}:false"), false),
                (format!("{name}:true"), true),
            ] {
                let batch = decoded_ops(&format!(
                    "{{op:'create',id:65536,kind:{{{prefix}{fields}}}}}}}"
                ))?;
                let [Op::Create { kind: decoded, .. }] = batch.ops.as_slice() else {
                    return Err(format!("{kind} {fields}: {:?}", batch.ops).into());
                };
                let props = props_of(decoded).ok_or("a kind without props")?;
                assert_eq!(read(props), expected, "{kind} {fields}");
                for (other, read_other, _) in INTERESTS {
                    assert!(other == name || !read_other(props), "{kind}: {other}");
                }
            }
        }
    }
    Ok(())
}

#[test]
fn each_prop_decodes_every_patch() -> TestResult {
    for (name, _, read) in INTERESTS {
        let batch = decoded_ops(&format!(
            "{{op:'patch',id:65536,props:{{}}}},\
             {{op:'patch',id:65536,props:{{{name}:'keep'}}}},\
             {{op:'patch',id:65536,props:{{{name}:'reset'}}}},\
             {{op:'patch',id:65536,props:{{{name}:{{set:true}}}}}},\
             {{op:'patch',id:65536,props:{{{name}:{{set:false}}}}}}"
        ))?;
        let patches = batch
            .ops
            .iter()
            .map(|op| match op {
                Op::Patch { props, .. } => props,
                other => unreachable!("{other:?}"),
            })
            .collect::<Vec<_>>();
        assert_eq!(
            patches.iter().map(|patch| read(patch)).collect::<Vec<_>>(),
            [
                &Patch::Keep,
                &Patch::Keep,
                &Patch::Reset,
                &Patch::Set(true),
                &Patch::Set(false)
            ],
            "{name}"
        );
        for (other, _, read_other) in INTERESTS {
            assert!(
                other == name
                    || patches
                        .iter()
                        .all(|patch| *read_other(patch) == Patch::Keep),
                "{name} changed {other}"
            );
        }
    }
    Ok(())
}

#[test]
fn only_a_boolean_is_a_value_and_the_error_names_the_field() -> TestResult {
    for (name, _, _) in INTERESTS {
        for value in ["null", "undefined", "0", "1", "'true'"] {
            assert_create_rejected(
                "view:{",
                &format!("{name}:{value}"),
                &format!("ops[0].kind.view.{name}: expected boolean"),
            )?;
            let outputs = evaluate(&try_commit(
                &ops(&format!(
                    "{{op:'patch',id:65536,props:{{{name}:{{set:{value}}}}}}}"
                )),
                "error instanceof TypeError, error.message",
            ))?;
            let lines = console_text(&outputs);
            let expected = format!("true ops[0].props.{name}.set: expected boolean");
            assert!(
                matches!(lines.as_slice(), [line] if line.starts_with(&expected)),
                "{value}: {outputs:?}"
            );
            assert!(batches(&outputs).is_empty(), "{value}: {outputs:?}");
        }
    }
    for (kind, prefix, takes_layout) in KINDS {
        if takes_layout {
            assert_create_rejected(
                prefix,
                "layout_change:1",
                &format!("ops[0].kind.{kind}.layout_change: expected boolean"),
            )?;
        }
    }
    Ok(())
}

#[test]
fn a_list_decodes_stick_to_end_as_a_boolean() -> TestResult {
    for shape in ["", "windowed:true,"] {
        for (field, expected) in [
            ("", false),
            ("stick_to_end:false", false),
            ("stick_to_end:true", true),
        ] {
            let batch = decoded_ops(&format!(
                "{{op:'create',id:65536,kind:{{view:{{list:{{axis:'vertical',item_extent:40,{shape}{field}}}}}}}}}"
            ))?;
            let [Op::Create { kind, .. }] = batch.ops.as_slice() else {
                return Err(format!("{:?}", batch.ops).into());
            };
            let props = props_of(kind).ok_or("a kind without props")?;
            let list = props.list.as_ref().ok_or("no list")?;
            assert_eq!(list.stick_to_end, expected, "{shape}{field}");
            assert!(!props.stick_to_end, "the View prop is another declaration");
        }
        for value in ["null", "1", "'true'"] {
            assert_create_rejected(
                "view:{",
                &format!("list:{{axis:'vertical',item_extent:40,{shape}stick_to_end:{value}}}"),
                "ops[0].kind.view.list.stick_to_end: expected boolean",
            )?;
        }
    }
    Ok(())
}

/// Every field is an own property that a hostile prototype setter never sees, and the
/// engine's object equals core's wire form.
#[test]
fn both_events_encode_exactly_despite_prototype_setters() -> TestResult {
    const HOSTILE: &str = "let calls=0;\
        for (const name of ['node','kind','x','y','width','height','at_end','priority'])\
        Object.defineProperty(Object.prototype,name,{set(){calls++},configurable:true});\
        __dekto.listen({event(e){console.log(JSON.stringify(e));console.log(calls)},fatal(){}});";
    for (event, expected) in [
        (
            frame(65_536, 320.125)?,
            serde_json::json!({
                "node": 65_536, "kind": "layout_change", "x": -0.5, "y": 2.25,
                "width": 320.125, "height": 0, "priority": "continuous",
            }),
        ),
        (
            at_end(65_536, true)?,
            serde_json::json!({
                "node": 65_536, "kind": "at_end_change", "at_end": true,
                "priority": "continuous",
            }),
        ),
        (
            at_end(65_536, false)?,
            serde_json::json!({
                "node": 65_536, "kind": "at_end_change", "at_end": false,
                "priority": "continuous",
            }),
        ),
    ] {
        let outputs = manual(HOSTILE, vec![Step::Post(event.clone())])?;
        let lines = console_text(&outputs);
        let [payload, calls] = lines.as_slice() else {
            return Err(format!("{outputs:?}").into());
        };
        assert_eq!(*calls, "0", "{event:?}");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(payload)?,
            expected
        );
        assert_eq!(serde_json::from_value::<Event>(expected)?, event);
    }
    Ok(())
}

/// JS runs nothing while native posts: every step is queued before the session starts. Only
/// the newest frame of each node arrives, where the node's first one stood, and presses
/// keep their order with the frame each of them followed in front of it.
#[test]
fn a_slow_js_side_sees_only_the_newest_frame_per_node_and_every_press_in_order() -> TestResult {
    const LOGGER: &str = "__dekto.listen({event(e){console.log(e.kind==='layout_change'?`${e.node}:${e.width}`:e.kind==='at_end_change'?`${e.node}:${e.at_end}`:`${e.kind}:${e.node}`)},fatal(){}})";
    let mut steps = Vec::new();
    for width in 1..=100 {
        steps.push(Step::Post(frame(1, f64::from(width))?));
        steps.push(Step::Post(frame(2, f64::from(width) + 1000.0)?));
        steps.push(Step::Post(at_end(1, width % 2 == 0)?));
    }
    steps.push(Step::Post(press(7)?));
    steps.push(Step::Post(press(8)?));
    for width in 201..=300 {
        steps.push(Step::Post(frame(1, f64::from(width))?));
    }
    steps.push(Step::Post(press(9)?));
    steps.push(Step::Post(frame(1, 400.0)?));
    let outputs = manual(LOGGER, steps)?;
    assert_eq!(
        console_text(&outputs),
        [
            "1:100", "2:1100", "1:true", "press:7", "press:8", "1:300", "press:9", "1:400"
        ]
    );
    Ok(())
}

/// The largest set of channels one node can own: a windowed selectable list that also
/// declares both interests. A value on one channel replaces nothing on another, each costs
/// the entry overhead, and retiring the node voids them all.
#[test]
fn a_node_holds_one_value_on_each_of_its_four_channels() -> TestResult {
    let mut log = EventLog::new(8);
    let node = NodeId::new(1)?;
    let range = Event {
        node,
        kind: EventKind::ListRange(ListRange::new(1, 0, 1, None)?),
    };
    let selection = Event {
        node,
        kind: EventKind::SelectionChange(Box::new(SelectionChange {
            revision: 1,
            rows_revision: 1,
            ranges: Box::new([SelectionRange { start: 2, count: 3 }]),
            anchor: None,
            cursor: Some(2),
            sync: false,
        })),
    };
    for event in [
        range.clone(),
        selection.clone(),
        frame(1, 10.0)?,
        at_end(1, true)?,
        frame(1, 20.0)?,
        at_end(1, false)?,
    ] {
        log.post(event)?;
    }
    assert_eq!(log.usage().tail_keys, 4);
    assert_eq!(log.usage().tail_bytes, 4 * ENTRY_OVERHEAD_BYTES + 8);
    log.audit()?;
    assert_eq!(
        drain(&mut log)?,
        [
            range.clone(),
            selection.clone(),
            frame(1, 20.0)?,
            at_end(1, false)?
        ]
    );
    for event in [range, selection, frame(1, 30.0)?, at_end(1, true)?] {
        log.post(event)?;
    }
    log.post(press(2)?)?;
    log.post(frame(1, 40.0)?)?;
    log.post(at_end(1, false)?)?;
    log.post(frame(2, 50.0)?)?;
    assert_eq!(log.retire(&[node]).len(), 6);
    assert_eq!(drain(&mut log)?, [press(2)?, frame(2, 50.0)?]);
    Ok(())
}
