//! The live decoder's `focus` op and the `animated` field of `scroll_list` (CTL-1).
use super::*;
use dekto_core::{FocusRequest, ListScroll, NodeId, Op, ScrollOffset, ScrollTarget};

/// Asserts that committing `op` is a `TypeError` whose message names `path`, and that no
/// batch leaves the engine.
fn assert_op_rejected(op: &str, path: &str) -> TestResult {
    let outputs = evaluate(&try_commit(
        &ops(op),
        "error instanceof TypeError, error.message",
    ))?;
    assert!(
        outputs.iter().any(|output| matches!(
            output,
            Output::Console { text, .. } if text.starts_with(&format!("true {path}"))
        )),
        "{op}: {outputs:?}"
    );
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::Batch(_))),
        "{op}: {outputs:?}"
    );
    Ok(())
}

#[test]
fn focus_decodes_to_the_op_core_applies() -> TestResult {
    let batch = decoded_ops(
        "{op:'focus',id:65536,focused:true},{op:'focus',id:65537,focused:false},\
         {op:'focus',id:65536,focused:true}",
    )?;
    let request = |node, focused| -> Result<Op, Box<dyn StdError>> {
        Ok(Op::Focus(FocusRequest {
            id: NodeId::new(node)?,
            focused,
        }))
    };
    assert_eq!(
        batch.ops,
        [
            request(65_536, true)?,
            request(65_537, false)?,
            request(65_536, true)?
        ]
    );
    Ok(())
}

#[test]
fn a_malformed_focus_names_the_field_that_is_wrong() -> TestResult {
    for (fields, path) in [
        ("id:65536", "ops[0].focused"),
        ("focused:true", "ops[0].id"),
        ("id:65536,focused:1", "ops[0].focused"),
        ("id:65536,focused:null", "ops[0].focused"),
        ("id:65536,focused:undefined", "ops[0].focused"),
        ("id:65536.5,focused:true", "ops[0].id"),
        ("id:65536,focused:true,animated:true", "ops[0]"),
    ] {
        assert_op_rejected(&format!("{{op:'focus',{fields}}}"), path)?;
    }
    Ok(())
}

#[test]
fn animated_is_read_beside_every_scroll_target() -> TestResult {
    let batch = decoded_ops(
        "{op:'scroll_list',id:65536,offset:8,animated:true},\
         {op:'scroll_list',id:65536,end:true,animated:true},\
         {op:'scroll_list',id:65536,end:true,animated:false},\
         {op:'scroll_list',id:65536,end:true},\
         {op:'scroll_list',id:65536,index:0,view_position:1,animated:true}",
    )?;
    let scrolls = batch
        .ops
        .iter()
        .map(|op| match op {
            Op::ScrollList(request) => *request,
            other => unreachable!("{other:?}"),
        })
        .collect::<Vec<_>>();
    let id = NodeId::new(65_536)?;
    let request = |target, animated| ListScroll {
        id,
        target,
        animated,
    };
    assert_eq!(
        scrolls.get(..4),
        Some(
            [
                request(ScrollTarget::Offset(ScrollOffset::new(8.0)?), true),
                request(ScrollTarget::End, true),
                request(ScrollTarget::End, false),
                request(ScrollTarget::End, false),
            ]
            .as_slice()
        )
    );
    // Core refuses an animated index; the shape is legal.
    assert!(scrolls.last().is_some_and(|scroll| scroll.animated));
    for value in ["1", "null", "undefined", "'true'"] {
        assert_op_rejected(
            &format!("{{op:'scroll_list',id:65536,end:true,animated:{value}}}"),
            "ops[0].animated",
        )?;
    }
    // `animated` is not a target.
    assert_op_rejected("{op:'scroll_list',id:65536,animated:true}", "ops[0]")
}
