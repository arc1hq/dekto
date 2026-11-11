use super::*;
use tansy_core::editing::Utf16Offset;
use tansy_core::{EventKind, MAX_TEXT_BYTES, NodeId, TextChange, TextRange, TextSelection};

fn text(node: u64, revision: u64, body: &str) -> Result<Event, Box<dyn StdError>> {
    let caret = TextSelection {
        anchor: Utf16Offset(0),
        head: Utf16Offset(0),
    };
    Ok(Event {
        node: NodeId::new(node)?,
        kind: EventKind::ChangeText(TextChange::new(body.into(), revision, caret, None)?),
    })
}

fn press(node: u64) -> Result<Event, Box<dyn StdError>> {
    Ok(Event {
        node: NodeId::new(node)?,
        kind: EventKind::Press,
    })
}

const LOGGER: &str = "__tansy.listen({event(e){console.log(e.kind === 'change_text' ? `${e.node}:${e.text}@${e.revision}` : `${e.kind}:${e.node}`)},fatal(){}})";

#[test]
fn latest_post_between_park_and_wait_wakes_and_delivers() -> TestResult {
    let (sender, receiver) = mpsc::sync_channel(4);
    let inbox = Arc::new(transport::Inbox::new(4));
    let shutdown = Arc::new(AtomicBool::new(false));
    let clock = Rc::new(ManualClock {
        inbox: inbox.clone(),
        sender,
        steps: RefCell::new(std::collections::VecDeque::from([Step::Post(text(
            7, 1, "typed",
        )?)])),
        wakes: Cell::new(0),
        milliseconds: Cell::new(0.0),
        shutdown: shutdown.clone(),
    });
    let outputs = Rc::new(RefCell::new(Vec::new()));
    let collected = outputs.clone();
    let sink: Rc<dyn Fn(Output)> = Rc::new(move |output| collected.borrow_mut().push(output));
    let runtime_clock: Rc<dyn Clock> = clock.clone();
    run(
        options(LOGGER),
        &receiver,
        &shutdown,
        &sink,
        &runtime_clock,
        &mpsc::sync_channel(1).1,
        &inbox,
    )?;
    assert_eq!(console_text(&outputs.borrow()), ["7:typed@1"]);
    // The step ran after idle was armed, so the post itself produced the only wake.
    assert_eq!(clock.wakes.get(), 1);
    assert!(clock.steps.borrow().is_empty());
    Ok(())
}

#[test]
fn javascript_sees_values_sealed_before_each_ordered_event() -> TestResult {
    let outputs = manual(
        LOGGER,
        vec![
            Step::Post(text(1, 1, "a")?),
            Step::Post(text(2, 1, "x")?),
            Step::Post(press(2)?),
            Step::Post(text(1, 2, "ab")?),
            // Replaces revision 2 in place: nothing ordered was posted after it.
            Step::Post(text(1, 3, "abc")?),
            Step::Post(press(1)?),
        ],
    )?;
    assert_eq!(
        console_text(&outputs),
        ["1:a@1", "2:x@1", "press:2", "1:abc@3", "press:1"]
    );
    Ok(())
}

#[test]
fn change_text_encodes_exactly_through_the_live_engine() -> TestResult {
    // A maximal text whose first scalar is astral: UTF-16 offsets differ from bytes and
    // from scalar counts, so a mis-encoded offset or text is visible.
    let body = format!("😀{}", "x".repeat(MAX_TEXT_BYTES - '😀'.len_utf8()));
    assert_eq!(body.len(), MAX_TEXT_BYTES);
    let change = TextChange::new(
        body.clone(),
        tansy_core::editing::MAX_EDIT_REVISION,
        TextSelection {
            anchor: Utf16Offset(2),
            head: Utf16Offset(0),
        },
        Some(TextRange {
            start: Utf16Offset(0),
            end: Utf16Offset(2),
        }),
    )?;
    let event = Event {
        node: NodeId::new(65_536)?,
        kind: EventKind::ChangeText(change),
    };
    let expected = serde_json::json!({
        "node": 65_536,
        "kind": "change_text",
        "text": body,
        "revision": 9_007_199_254_740_991_u64,
        "selection": {"anchor": 2, "head": 0},
        "composing": {"start": 0, "end": 2},
        "priority": "discrete",
    });
    // Core's own wire form, priority included, must agree with the literal above.
    assert_eq!(serde_json::to_value(&event)?, expected);

    let runtime = rquickjs::Runtime::new()?;
    let context = rquickjs::Context::full(&runtime)?;
    context.with(|ctx| -> TestResult {
        ctx.globals().set("encoded", encode::event(&ctx, &event)?)?;
        let json: String = ctx.eval("JSON.stringify(encoded)")?;
        assert_eq!(serde_json::from_str::<serde_json::Value>(&json)?, expected);
        let units: usize = ctx.eval("encoded.text.length")?;
        assert_eq!(units, MAX_TEXT_BYTES - 2);
        let astral: u32 = ctx.eval("encoded.text.codePointAt(0)")?;
        assert_eq!(astral, 0x1F600);
        let keys: String = ctx.eval("Object.keys(encoded).sort().join()")?;
        assert_eq!(keys, "composing,kind,node,priority,revision,selection,text");
        let composing: bool = ctx.eval("encoded.composing !== null")?;
        assert!(composing);
        Ok(())
    })?;

    // With no composition the field is present and null, never absent.
    let caret = TextChange::new(
        String::new(),
        0,
        TextSelection {
            anchor: Utf16Offset(0),
            head: Utf16Offset(0),
        },
        None,
    )?;
    let event = Event {
        node: NodeId::new(1)?,
        kind: EventKind::ChangeText(caret),
    };
    context.with(|ctx| -> TestResult {
        ctx.globals().set("encoded", encode::event(&ctx, &event)?)?;
        let null: bool = ctx.eval("'composing' in encoded && encoded.composing === null")?;
        assert!(null);
        Ok(())
    })?;
    Ok(())
}
