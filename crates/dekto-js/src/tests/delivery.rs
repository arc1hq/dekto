use super::*;
use dekto_core::editing::Utf16Offset;
use dekto_core::{EventKind, MAX_TEXT_BYTES, NodeId, TextChange, TextRange, TextSelection};
use std::collections::BTreeMap;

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

const LOGGER: &str = "__dekto.listen({event(e){console.log(e.kind === 'change_text' ? `${e.node}:${e.text}@${e.revision}` : `${e.kind}:${e.node}`)},fatal(){}})";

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
        dekto_core::editing::MAX_EDIT_REVISION,
        TextSelection {
            anchor: Utf16Offset(2),
            head: Utf16Offset(0),
        },
        Some(TextRange {
            start: Utf16Offset(0),
            end: Utf16Offset(2),
        }),
    )?
    .with_sync(true);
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
        "sync": true,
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
        assert_eq!(
            keys,
            "composing,kind,node,priority,revision,selection,sync,text"
        );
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
        // A native edit is never a sync reply, and the field is always present.
        let native: bool = ctx.eval("encoded.sync === false")?;
        assert!(native);
        Ok(())
    })?;
    Ok(())
}

/// Ordered capacity for the saturation test; small so the queue fills quickly, the same
/// code path as the default 1,024.
const SATURATED_CAPACITY: usize = 64;

/// Nodes that type while JS is stalled.
const TYPING_NODES: u64 = 4;

/// Presses are posted on nodes from here up, one node per press, so each is identifiable.
const FIRST_PRESS_NODE: u64 = 10_000;

/// The press JS is handling while the test saturates the log.
const STALL_NODE: u64 = 9_999;

/// What the saturation posted while JS was stalled.
#[derive(Default)]
struct Saturation {
    /// Admitted presses in post order, each with every node's newest revision at its post.
    admitted: Vec<(u64, BTreeMap<u64, u64>)>,
    refused: usize,
    newest: BTreeMap<u64, u64>,
    texts: usize,
    failure: Option<String>,
}

impl Saturation {
    fn post(&mut self, inbox: &transport::Inbox, sender: &SyncSender<Message>) -> TestResult {
        let mut revision = 0;
        let mut text_round = |saturation: &mut Self| -> TestResult {
            for node in 1..=TYPING_NODES {
                revision += 1;
                inbox.post(
                    text(node, revision, &format!("n{node}r{revision}"))?,
                    sender,
                )?;
                saturation.newest.insert(node, revision);
                saturation.texts += 1;
            }
            Ok(())
        };
        // Interleave typing with presses until well past the ordered capacity.
        for press_index in 0..3 * SATURATED_CAPACITY as u64 {
            text_round(self)?;
            let node = FIRST_PRESS_NODE + press_index;
            match inbox.post(press(node)?, sender) {
                Ok(()) => self.admitted.push((node, self.newest.clone())),
                Err(Error::QueueFull {
                    reason: crate::QueueFullReason::Capacity,
                }) => self.refused += 1,
                Err(error) => return Err(error.into()),
            }
        }
        // The queue is full; typing must keep being admitted, coalescing in place.
        for _ in 0..1_000 {
            text_round(self)?;
        }
        Ok(())
    }
}

/// Parses `LOGGER` lines into `(node, Some(revision))` for text and `(node, None)` for
/// presses.
fn logged(line: &str) -> Result<(u64, Option<u64>), Box<dyn StdError>> {
    if let Some(node) = line.strip_prefix("press:") {
        return Ok((node.parse()?, None));
    }
    let (node, rest) = line.split_once(':').ok_or("unparsed line")?;
    let (_, revision) = rest.split_once('@').ok_or("unparsed line")?;
    Ok((node.parse()?, Some(revision.parse()?)))
}

#[test]
fn saturation_while_javascript_is_stalled_delivers_newest_text_and_causal_order() -> TestResult {
    let (sender, receiver) = mpsc::sync_channel(4);
    let inbox = Arc::new(transport::Inbox::new(SATURATED_CAPACITY));
    inbox.post(press(STALL_NODE)?, &sender)?;
    let shutdown = Arc::new(AtomicBool::new(false));
    let clock = Rc::new(ManualClock {
        inbox: inbox.clone(),
        sender: sender.clone(),
        steps: RefCell::default(),
        wakes: Cell::new(0),
        milliseconds: Cell::new(0.0),
        shutdown: shutdown.clone(),
    });
    let saturation = Rc::new(RefCell::new(Saturation::default()));
    let outputs = Rc::new(RefCell::new(Vec::new()));
    let sink: Rc<dyn Fn(Output)> = {
        let (inbox, saturation, outputs) = (inbox.clone(), saturation.clone(), outputs.clone());
        Rc::new(move |output| {
            let stalled = matches!(&output, Output::Console { text, .. } if *text == format!("press:{STALL_NODE}"));
            outputs.borrow_mut().push(output);
            if stalled {
                // The sink runs on the JS thread inside the press handler, so JS cannot
                // pop anything until every post below has returned.
                let mut saturation = saturation.borrow_mut();
                if let Err(error) = saturation.post(&inbox, &sender) {
                    saturation.failure = Some(error.to_string());
                }
            }
        })
    };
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
    let saturation = saturation.take();
    assert_eq!(saturation.failure, None);
    assert_eq!(saturation.admitted.len(), SATURATED_CAPACITY);
    assert_eq!(saturation.refused, 2 * SATURATED_CAPACITY);
    assert!(saturation.texts > 4_000);

    let outputs = outputs.take();
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::Exception { .. })),
        "{outputs:?}"
    );
    let lines = console_text(&outputs);
    assert_eq!(lines.first(), Some(&format!("press:{STALL_NODE}").as_str()));
    let mut seen: BTreeMap<u64, u64> = BTreeMap::new();
    let mut presses = saturation.admitted.iter();
    let mut text_deliveries = 0;
    for line in lines.iter().skip(1) {
        match logged(line)? {
            (node, Some(revision)) => {
                let previous = seen.insert(node, revision);
                assert!(
                    previous.is_none_or(|previous| previous < revision),
                    "node {node} went from {previous:?} back to {revision}"
                );
                text_deliveries += 1;
            }
            (node, None) => {
                let (expected, snapshot) = presses.next().ok_or("an unadmitted press arrived")?;
                assert_eq!(node, *expected, "presses out of order");
                // Each press follows exactly the text every node had when it was posted.
                assert_eq!(&seen, snapshot, "press {node} overtook the text before it");
            }
        }
    }
    assert!(presses.next().is_none(), "an admitted press never arrived");
    // JS drained with no further input and received every node's newest text.
    assert_eq!(seen, saturation.newest);
    // Coalescing held: at most one value per node between consecutive presses.
    let bound = usize::try_from(TYPING_NODES)? * (SATURATED_CAPACITY + 1);
    assert!(text_deliveries <= bound, "{text_deliveries} > {bound}");
    // Nothing woke JS: it drained on its own native turns, then parked on an empty log.
    assert_eq!(clock.wakes.get(), 0);
    assert_eq!(inbox.pop()?, None);
    Ok(())
}

/// Failure bound only: a correct runtime answers in milliseconds, and nothing waits for
/// this to elapse.
const WATCHDOG: Duration = Duration::from_secs(60);

#[test]
fn fatal_overtakes_pending_text_and_later_posts_are_stopped() -> TestResult {
    let (sender, receiver) = mpsc::channel();
    let (resume, held) = mpsc::channel::<()>();
    let held = Mutex::new(held);
    let source = format!(
        "__dekto.acknowledge({{version:{}}});__dekto.listen({{event(e){{console.log(e.kind === 'change_text' ? `${{e.node}}:${{e.text}}@${{e.revision}}` : `${{e.kind}}:${{e.node}}`)}},fatal(f){{console.log(`fatal:${{f.kind}}`)}}}})",
        dekto_core::PROTOCOL_VERSION
    );
    let handle = spawn(options(&source), move |output| {
        let stalled = matches!(&output, Output::Console { text, .. } if text == "press:1");
        let _ = sender.send(output);
        if stalled {
            let _ = held.lock().map(|held| held.recv_timeout(WATCHDOG));
        }
    })?;
    // Rebound after `handle` so a failing assertion drops it first: unwinding then
    // releases the held JS thread before `handle`'s drop joins it.
    let resume = resume;
    handle.event(press(1)?)?;
    let mut outputs = Vec::new();
    while !matches!(outputs.last(), Some(Output::Console { text, .. }) if text == "press:1") {
        outputs.push(receiver.recv_timeout(WATCHDOG)?);
    }
    // JS is held inside the press handler: Text, then the fatal, then Text.
    handle.event(text(1, 1, "before")?)?;
    handle.apply_error(ApplyError::Batch {
        reason: dekto_core::Reason::Revision,
    })?;
    assert!(matches!(
        handle.event(text(1, 2, "after")?),
        Err(Error::Stopped)
    ));
    assert!(matches!(handle.event(press(2)?), Err(Error::Stopped)));
    resume.send(())?;
    let stopped = loop {
        let output = receiver.recv_timeout(WATCHDOG)?;
        if let Output::Stopped(reason) = output {
            break reason;
        }
        outputs.push(output);
    };
    handle.join()?;
    assert_eq!(stopped, StopReason::Apply);
    let lines = console_text(&outputs);
    let held_at = lines
        .iter()
        .position(|line| *line == "press:1")
        .ok_or("press never logged")?;
    // The fatal handler is the first thing JS runs after the stall, and nothing follows.
    assert_eq!(lines.get(held_at + 1..), Some(&["fatal:apply"][..]));
    assert!(!lines.iter().any(|line| line.contains("after")));
    assert!(matches!(
        handle.event(text(1, 3, "late")?),
        Err(Error::Stopped)
    ));
    Ok(())
}

#[test]
fn list_range_live_encoding_matches_core_including_null_and_pin() -> TestResult {
    let events = [
        Event {
            node: NodeId::new(65_536)?,
            kind: EventKind::ListRange(dekto_core::ListRange::new(
                dekto_core::MAX_ID,
                0,
                dekto_core::MAX_REQUEST_ROWS,
                None,
            )?),
        },
        Event {
            node: NodeId::new(65_537)?,
            kind: EventKind::ListRange(dekto_core::ListRange::new(
                0,
                dekto_core::MAX_LIST_COUNT,
                dekto_core::MAX_LIST_COUNT,
                Some(dekto_core::MAX_LIST_COUNT - 1),
            )?),
        },
    ];
    let outputs = manual(
        "__dekto.listen({event(e){console.log(JSON.stringify(e))},fatal(){}})",
        events.iter().cloned().map(Step::Post).collect(),
    )?;
    let values = console_text(&outputs)
        .into_iter()
        .map(serde_json::from_str)
        .collect::<Result<Vec<serde_json::Value>, _>>()?;
    assert_eq!(
        values,
        events
            .iter()
            .map(serde_json::to_value)
            .collect::<Result<Vec<_>, _>>()?
    );
    Ok(())
}

#[test]
fn selection_snapshot_reaches_live_js_on_executor_clock() -> TestResult {
    let event = Event {
        node: NodeId::new(65536)?,
        kind: EventKind::SelectionChange(Box::new(dekto_core::SelectionChange {
            revision: 7,
            rows_revision: 3,
            ranges: Box::new([dekto_core::SelectionRange { start: 2, count: 4 }]),
            anchor: None,
            cursor: Some(5),
            sync: false,
        })),
    };
    let outputs = manual(
        "__dekto.listen({event(event){console.log(JSON.stringify(event))},fatal(){}})",
        vec![Step::Post(event.clone())],
    )?;
    assert_eq!(console_text(&outputs).len(), 1);
    let encoded: serde_json::Value = serde_json::from_str(
        console_text(&outputs)
            .first()
            .ok_or("missing selection event")?,
    )?;
    assert_eq!(encoded, serde_json::to_value(event)?);
    Ok(())
}

fn split(node: u64, size: f64, active: bool) -> Result<Event, Box<dyn StdError>> {
    let pane = |offset: u64, size: f64| -> Result<_, Box<dyn StdError>> {
        Ok(dekto_core::SplitPaneSnapshot {
            node: NodeId::new(node + offset)?,
            size: dekto_core::NonNegative::new(size)?,
            collapsed: false,
        })
    };
    Ok(Event {
        node: NodeId::new(node)?,
        kind: EventKind::SplitChange(Box::new(dekto_core::SplitChange::new(
            vec![pane(1, size)?, pane(2, 600.0 - size)?].into(),
            active,
        )?)),
    })
}

#[test]
fn split_snapshots_coalesce_per_split_and_reach_live_js_exactly() -> TestResult {
    // Fractional sizes, so JS prints numbers serde reads back as the same floats.
    let events = [
        split(65_536, 200.5, true)?,
        split(65_536, 210.25, true)?,
        split(70_000, 100.5, true)?,
        // Replaces both earlier values of 65536 in place: nothing ordered followed them.
        split(65_536, 220.75, false)?,
        press(9)?,
        split(65_536, 230.125, true)?,
    ];
    let outputs = manual(
        "__dekto.listen({event(e){console.log(JSON.stringify(e))},fatal(){}})",
        events.iter().cloned().map(Step::Post).collect(),
    )?;
    let delivered = console_text(&outputs)
        .into_iter()
        .map(serde_json::from_str)
        .collect::<Result<Vec<serde_json::Value>, _>>()?;
    let [_, _, other, last, press, after] = &events;
    let value = serde_json::to_value::<&Event>;
    let (other, last, press, after) = (value(other)?, value(last)?, value(press)?, value(after)?);
    // Different keys between two ordered events may arrive in any relative order.
    let first = delivered.get(..2).ok_or("two values before the press")?;
    assert!(
        first == [other.clone(), last.clone()] || first == [last, other],
        "{first:?}"
    );
    assert_eq!(delivered.get(2..), Some(&[press, after][..]));
    Ok(())
}
