use super::*;

fn batch(ops: Vec<Op>) -> Batch {
    Batch {
        version: PROTOCOL_VERSION,
        ops,
    }
}

fn request(id: NodeId, expected_revision: u64, value: f64) -> Result<Op, crate::ValueError> {
    Ok(Op::SetStepperValue(Box::new(
        crate::StepperValueRequest::new(id, expected_revision, value)?,
    )))
}

fn controlled(value: f64) -> Kind {
    Kind::Stepper(Box::new(crate::StepperProps {
        value: Some(value),
        value_change: true,
        ..crate::StepperProps::default()
    }))
}

#[test]
fn exhausted_date_revision_refuses_native_date_edits_atomically()
-> Result<(), Box<dyn std::error::Error>> {
    let id = NodeId::new(FIRST_NODE_ID)?;
    let mut tree = Tree::new();
    tree.apply(batch(vec![Op::Create {
        id,
        kind: Kind::Stepper(Box::new(crate::StepperProps {
            date: Some(Box::default()),
            min: f64::from(crate::MIN_DAY),
            max: f64::from(crate::MAX_DAY),
            ..crate::StepperProps::default()
        })),
    }]))?;
    let slot = tree.slot(id)?;
    let NodeKind::Element(Kind::Stepper(stepper)) = &mut tree.node_mut(slot).kind else {
        unreachable!("test created a stepper");
    };
    stepper.state.set_revision_for_test(crate::MAX_ID);
    let before = tree.clone();
    assert_eq!(
        tree.set_stepper_date(id, 5),
        Err(crate::StepperAdjustError::Revision { id })
    );
    assert_eq!(
        tree.step_stepper_date(
            id,
            crate::DateSegment::Month,
            crate::StepperDirection::Increment
        ),
        Err(crate::StepperAdjustError::Revision { id })
    );
    assert_eq!(tree, before);
    // An unchanged value needs no revision.
    assert_eq!(tree.set_stepper_date(id, 0), Ok(false));
    Ok(())
}

#[test]
fn exhausted_stepper_revision_refuses_every_change_atomically()
-> Result<(), Box<dyn std::error::Error>> {
    let id = NodeId::new(FIRST_NODE_ID)?;
    let mut tree = Tree::new();
    tree.apply(batch(vec![Op::Create {
        id,
        kind: controlled(5.0),
    }]))?;
    let slot = tree.slot(id)?;
    let NodeKind::Element(Kind::Stepper(stepper)) = &mut tree.node_mut(slot).kind else {
        unreachable!("test created a stepper");
    };
    stepper.state.set_revision_for_test(crate::MAX_ID);
    let before = tree.clone();
    assert_eq!(
        tree.apply(batch(vec![request(id, crate::MAX_ID, 6.0)?])),
        Err(ApplyError::Op {
            op: 0,
            reason: Reason::StepperRevision { id }
        })
    );
    assert_eq!(tree, before);
    assert_eq!(
        tree.adjust_stepper(id, crate::StepperDirection::Increment),
        Err(crate::StepperAdjustError::Revision { id })
    );
    assert_eq!(tree, before);
    let clamp = Op::Patch {
        id,
        props: crate::PropsPatch {
            slider: Some(Box::new(crate::SliderPatch {
                max: Patch::Set(4.0),
                ..crate::SliderPatch::default()
            })),
            ..crate::PropsPatch::default()
        },
    };
    assert_eq!(
        tree.apply(batch(vec![clamp])),
        Err(ApplyError::Op {
            op: 0,
            reason: Reason::Revision
        })
    );
    assert_eq!(tree, before);
    // An exact echo needs no revision, so it still succeeds and replies nothing.
    let changes = tree.apply(batch(vec![request(id, crate::MAX_ID, 5.0)?]))?;
    assert!(changes.live.is_empty());
    assert!(changes.slider_events.is_empty());
    assert_eq!(
        tree.stepper_state(id)
            .map(|state| (state.value(), state.revision())),
        Some((5.0, crate::MAX_ID))
    );
    Ok(())
}

#[test]
fn adjust_and_request_touch_a_fixed_number_of_slots_among_siblings()
-> Result<(), Box<dyn std::error::Error>> {
    let mut measured = Vec::new();
    for count in [2_000_u64, 20_000] {
        let mut tree = Tree::new();
        let root = NodeId::new(0)?;
        tree.add_root(root)?;
        let mut ops = Vec::new();
        for offset in 0..count {
            let child = NodeId::new(FIRST_NODE_ID + offset)?;
            ops.push(Op::Create {
                id: child,
                kind: controlled(1.0),
            });
            ops.push(Op::Append {
                parent: root,
                child,
            });
        }
        tree.apply(batch(ops))?;
        // A middle sibling: neither end of the child list is a shortcut.
        let target = NodeId::new(FIRST_NODE_ID + count / 2)?;
        STORAGE_ACCESSES.with(|accesses| accesses.set(0));
        let adjusted = tree.adjust_stepper(target, crate::StepperDirection::Increment)?;
        let adjust_accesses = STORAGE_ACCESSES.with(std::cell::Cell::get);
        assert!(adjusted.changed());
        STORAGE_ACCESSES.with(|accesses| accesses.set(0));
        let changes = tree.apply(batch(vec![request(target, 1, 7.0)?]))?;
        let request_accesses = STORAGE_ACCESSES.with(std::cell::Cell::get);
        assert_eq!(changes.slider_events.len(), 1);
        measured.push((adjust_accesses, request_accesses));
    }
    assert_eq!(measured.first(), measured.last(), "{measured:?}");
    assert!(
        measured
            .iter()
            .all(|(adjust, request)| *adjust == 1 && *request <= 4),
        "{measured:?}"
    );
    Ok(())
}
