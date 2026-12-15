//! Controlled `TextInput` through the production surface: a `set_input_state` reply
//! posts exactly one `sync` snapshot whether or not the input subscribes, native edits
//! of a controlled input are posted even when unsubscribed, replies keep their place
//! among focus and submit events, and an acknowledged change is painted like a native
//! edit while JS is stalled or not.
use super::typing::{Field, INPUT, field};
use super::*;
use dekto_core::{InputStateRequest, Patch, PropsPatch, TextChange, TextInputPatch};
use gpui::EntityInputHandler;

/// A focused controlled input created with `value`; `subscribed` sets `change_text`.
fn controlled(
    app: &mut TestAppContext,
    value: &str,
    subscribed: bool,
) -> Result<Field, Box<dyn Error>> {
    field(app, value, |props| {
        props.value = Some(std::mem::take(&mut props.default_value));
        props.change_text = subscribed;
    })
}

/// A text-only request against `expected`.
fn request(expected: u64, text: &str) -> Result<Op, dekto_core::ValueError> {
    Ok(Op::SetInputState(InputStateRequest::new(
        id(INPUT),
        expected,
        Some(text.into()),
        None,
    )?))
}

/// Short labels in post order; a snapshot is `edit:` or `sync:` with its revision.
fn kinds(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .map(|event| match &event.kind {
            EventKind::ChangeText(change) if change.sync() => {
                format!("sync:{}", change.revision())
            }
            EventKind::ChangeText(change) => format!("edit:{}", change.revision()),
            EventKind::KeyDown { key, .. } => format!("down:{}", key.as_str()),
            EventKind::Submit => "submit".into(),
            EventKind::Blur => format!("blur:{}", event.node.get()),
            EventKind::Focus => format!("focus:{}", event.node.get()),
            other => format!("{other:?}"),
        })
        .collect()
}

/// The text snapshots among `events`.
fn changes(events: &[Event]) -> Vec<&TextChange> {
    events
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::ChangeText(change) => Some(change),
            _ => None,
        })
        .collect()
}

impl Field {
    fn commit(&mut self, ops: Vec<Op>) -> Result<(), dekto_core::ApplyError> {
        let entity = self.entity.clone();
        commit(&mut self.cx, &entity, ops)
    }

    pub(super) fn painted(&mut self) -> Result<crate::retained::PaintedInput, Box<dyn Error>> {
        let entity = self.entity.clone();
        Ok(self
            .cx
            .update(|_, cx| entity.read(cx).renderer.painted_input(id(INPUT)))
            .ok_or("input was not painted")?)
    }

    fn invalidations(&mut self) -> Option<u64> {
        let entity = self.entity.clone();
        self.cx.update(|_, cx| {
            entity
                .read(cx)
                .renderer
                .input_coordinate_invalidations(id(INPUT))
        })
    }
}

#[test]
fn an_unsubscribed_controlled_input_posts_edits_and_one_sync_snapshot_per_ack() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = controlled(&mut app, "", false)?;
    field.type_text("ab");
    assert_eq!(
        kinds(&field.take_events()),
        ["down:a", "edit:1", "down:b", "edit:2"],
        "the wrapper needs every native revision even without onChangeText"
    );
    field.commit(vec![request(2, "AB")?])?;
    let events = field.take_events();
    assert_eq!(kinds(&events), ["sync:3"]);
    let [reply] = changes(&events)[..] else {
        return Err("expected exactly one snapshot".into());
    };
    assert_eq!(reply.text(), "AB");
    assert_eq!(reply.composing(), None);
    assert_eq!(
        (reply.selection().anchor.0, reply.selection().head.0),
        (2, 2)
    );
    // An exact echo is a silent no-op, so it owes and posts nothing.
    field.commit(vec![request(3, "AB")?])?;
    assert!(field.take_events().is_empty());
    // A commit without a request posts no snapshot either.
    field.commit(vec![Op::Patch {
        id: id(INPUT),
        props: PropsPatch {
            input: Some(Box::new(TextInputPatch {
                placeholder: Patch::Set("hint".into()),
                ..TextInputPatch::default()
            })),
            ..PropsPatch::default()
        },
    }])?;
    assert!(field.take_events().is_empty());
    Ok(())
}

#[test]
fn a_subscribed_controlled_input_posts_one_reply_not_two() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = controlled(&mut app, "x", true)?;
    field.commit(vec![request(0, "y")?])?;
    assert_eq!(kinds(&field.take_events()), ["sync:1"]);
    Ok(())
}

#[test]
fn stale_and_composing_requests_resync_with_the_current_state() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = controlled(&mut app, "", false)?;
    field.type_text("ab");
    field.take_events();
    // JS computed this against revision 1; native typing reached revision 2.
    field.commit(vec![request(1, "")?])?;
    let events = field.take_events();
    assert_eq!(kinds(&events), ["sync:2"]);
    let [reply] = changes(&events)[..] else {
        return Err("expected exactly one snapshot".into());
    };
    assert_eq!(reply.text(), "ab");
    assert_eq!(field.state(), ("ab".into(), (2, 2), None, 2));
    // During composition a changing request is deferred; the reply carries the mark.
    field.handler(|surface, window, cx| {
        surface.replace_and_mark_text_in_range(None, "に", Some(1..1), window, cx);
    });
    let (_, _, mark, revision) = field.state();
    assert!(mark.is_some());
    field.take_events();
    field.commit(vec![request(revision, "zz")?])?;
    let events = field.take_events();
    assert_eq!(kinds(&events), [format!("sync:{revision}")]);
    let [reply] = changes(&events)[..] else {
        return Err("expected exactly one snapshot".into());
    };
    assert_eq!(reply.text(), "abに");
    assert!(reply.composing().is_some());
    assert_eq!(field.text(), "abに");
    Ok(())
}

#[test]
fn replies_precede_the_blur_their_batch_causes_and_later_submits() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = controlled(&mut app, "", true)?;
    field.type_text("a");
    field.take_events();
    // One batch both changes the value and hides the focused input, which blurs it.
    field.commit(vec![
        request(1, "A")?,
        Op::Patch {
            id: id(INPUT),
            props: PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        },
    ])?;
    assert_eq!(kinds(&field.take_events()), ["sync:2", "blur:65536"]);
    field.commit(vec![Op::Patch {
        id: id(INPUT),
        props: PropsPatch {
            hidden: Patch::Set(false),
            ..PropsPatch::default()
        },
    }])?;
    field.keys("tab");
    assert_eq!(field.focused(), Some(id(INPUT)));
    field.type_text("b");
    field.take_events();
    field.commit(vec![request(3, "AB")?])?;
    field.keys("enter");
    assert_eq!(
        kinds(&field.take_events()),
        ["sync:4", "down:enter", "submit"]
    );
    Ok(())
}

#[test]
fn an_ack_is_painted_scrolled_to_the_caret_and_refreshes_ime_geometry() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = controlled(&mut app, "short", false)?;
    field.redraw();
    let before = field.invalidations().ok_or("no input")?;
    assert_eq!(field.painted()?.scroll, px(0.0));
    let long = "wide text that overflows the 200 point field ".repeat(4);
    field.commit(vec![request(0, &long)?])?;
    field.redraw();
    let painted = field.painted()?;
    assert_eq!(painted.text.as_ref(), long);
    assert!(
        painted.scroll > px(0.0),
        "the caret at the new end is revealed"
    );
    let caret = painted.caret.ok_or("focused input draws a caret")?;
    assert!(caret.right() <= painted.clip.right() + px(1.0));
    assert_eq!(field.invalidations(), Some(before + 1));
    // A selection-only acknowledgement keeps the shaping and still moves the caret.
    field.commit(vec![Op::SetInputState(InputStateRequest::new(
        id(INPUT),
        1,
        None,
        Some(dekto_core::TextSelection {
            anchor: dekto_core::editing::Utf16Offset(0),
            head: dekto_core::editing::Utf16Offset(0),
        }),
    )?)])?;
    field.redraw();
    assert_eq!(field.painted()?.scroll, px(0.0));
    assert_eq!(field.invalidations(), Some(before + 2));
    Ok(())
}

#[test]
fn typing_echoes_while_js_is_stalled_and_the_value_wins_on_resume() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = controlled(&mut app, "", false)?;
    // A stalled JS thread: a bounded queue nobody drains, posted to without waiting.
    let (sender, receiver) = std::sync::mpsc::sync_channel::<Event>(4);
    let entity = field.entity.clone();
    field.cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.core.update(cx, |core, _| {
                core.event = Rc::new(move |event| {
                    let _ = sender.try_send(event);
                });
            });
        });
    });
    for character in "typed while stalled".chars() {
        field.type_text(&character.to_string());
    }
    field.redraw();
    assert_eq!(field.text(), "typed while stalled");
    assert_eq!(field.painted()?.text.as_ref(), "typed while stalled");
    // JS resumes, sees the latest snapshot and reasserts the parent's value against it.
    let latest = receiver
        .try_iter()
        .filter_map(|event| match event.kind {
            EventKind::ChangeText(change) => Some(change.revision()),
            _ => None,
        })
        .last()
        .ok_or("snapshots were queued")?;
    assert!(
        latest < 19,
        "the stalled queue kept only the oldest snapshots"
    );
    let (_, _, _, revision) = field.state();
    field.commit(vec![request(latest, "parent value")?])?;
    assert_eq!(
        field.text(),
        "typed while stalled",
        "a stale request never erases typing"
    );
    field.commit(vec![request(revision, "parent value")?])?;
    field.redraw();
    assert_eq!(field.text(), "parent value");
    assert_eq!(field.painted()?.text.as_ref(), "parent value");
    Ok(())
}

#[test]
fn controlled_paste_posts_native_revision_and_stale_requests_cannot_erase_it() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = controlled(&mut app, "a", false)?;
    field.clipboard("b\r\nc");
    field.keys("cmd-v");
    assert_eq!(field.text(), "ab c");
    let events = field.take_events();
    assert_eq!(kinds(&events), ["down:v", "edit:1"]);
    let [change] = changes(&events)[..] else {
        return Err("missing paste snapshot".into());
    };
    assert_eq!(change.text(), "ab c");
    assert!(!change.sync());
    field.commit(vec![request(0, "stale")?])?;
    assert_eq!(field.text(), "ab c");
    assert_eq!(kinds(&field.take_events()), ["sync:1"]);
    field.commit(vec![request(1, "AB C")?])?;
    assert_eq!(field.text(), "AB C");
    assert_eq!(kinds(&field.take_events()), ["sync:2"]);
    Ok(())
}

#[test]
fn undo_posts_native_revision_echo_keeps_history_and_js_replacement_is_a_barrier() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = controlled(&mut app, "", false)?;
    field.type_text("a");
    field.type_text("b");
    let revision = field.state().3;
    field.commit(vec![request(revision, "ab")?])?;
    field.take_events();
    field.keys("cmd-z");
    assert_eq!(field.text(), "");
    assert_eq!(field.state().3, revision + 1);
    let events = field.take_events();
    assert!(events.iter().any(|event| matches!(&event.kind,
        EventKind::ChangeText(change) if change.text().is_empty()
            && change.revision() == revision + 1 && !change.sync())));
    field.keys("cmd-shift-z");
    assert_eq!(field.text(), "ab");
    let revision = field.state().3;
    field.commit(vec![request(revision, "JS")?])?;
    let before = field.state();
    field.keys("cmd-z cmd-shift-z");
    assert_eq!(field.state(), before);
    Ok(())
}
