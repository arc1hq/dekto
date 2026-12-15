//! Rust-only protocol counter: cargo run -p dekto-gpui --example counter.
use dekto_core::{Batch, Kind, Length, NodeId, NonNegative, Op, PROTOCOL_VERSION, Props, Style};
use dekto_gpui::{Callbacks, Handle, Options, run};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let label = NodeId::new(65_537)?;
    let raw = NodeId::new(65_538)?;
    let button = NodeId::new(65_539)?;
    let button_text = NodeId::new(65_540)?;
    let button_raw = NodeId::new(65_541)?;
    let container = NodeId::new(65_536)?;
    let gap = NonNegative::new(16.0)?;
    let height = NonNegative::new(48.0)?;
    let handle: Rc<RefCell<Option<Handle>>> = Rc::default();
    let events = handle.clone();
    let count = Cell::new(0_u64);
    run(
        Options::default(),
        Callbacks {
            retired: Box::new(|_| {}),
            event: Box::new(move |_| increment(&events, &count, raw)),
            error: Box::new(|error| eprintln!("fatal commit: {error}")),
            diagnostic: Box::new(|diagnostic| eprintln!("render warning: {diagnostic}")),
            // This example submits no alerts.
            alert: Box::new(|_, _| {}),
            // Nor does it ask to hear of a quit.
            quit: dekto_gpui::QuitQuestions::unheard(),
        },
        move |root, sender| {
            let batch = Batch {
                version: PROTOCOL_VERSION,
                ops: vec![
                    Op::Create {
                        id: container,
                        kind: Kind::View(Props {
                            style: Style {
                                gap: Some(gap),
                                ..Default::default()
                            }
                            .into(),
                            ..Default::default()
                        }),
                    },
                    Op::Create {
                        id: label,
                        kind: Kind::Text(Props::default()),
                    },
                    Op::Create {
                        id: raw,
                        kind: Kind::Raw("0".into()),
                    },
                    Op::Create {
                        id: button,
                        kind: Kind::View(Props {
                            press: true,
                            style: Style {
                                height: Some(Length::Points(height)),
                                background: Some([210, 230, 255, 255].into()),
                                ..Default::default()
                            }
                            .into(),
                            ..Default::default()
                        }),
                    },
                    Op::Create {
                        id: button_text,
                        kind: Kind::Text(Props::default()),
                    },
                    Op::Create {
                        id: button_raw,
                        kind: Kind::Raw("Increment".into()),
                    },
                    Op::Append {
                        parent: label,
                        child: raw,
                    },
                    Op::Append {
                        parent: button_text,
                        child: button_raw,
                    },
                    Op::Append {
                        parent: button,
                        child: button_text,
                    },
                    Op::Append {
                        parent: container,
                        child: label,
                    },
                    Op::Append {
                        parent: container,
                        child: button,
                    },
                    Op::Append {
                        parent: root,
                        child: container,
                    },
                ],
            };
            if let Err(error) = sender.submit(batch) {
                eprintln!("{error}");
            }
            *handle.borrow_mut() = Some(sender);
        },
        dekto_gpui::RunHooks::default(),
    )?;
    Ok(())
}

fn increment(events: &RefCell<Option<Handle>>, count: &Cell<u64>, raw: NodeId) {
    count.set(count.get().saturating_add(1));
    if let Some(handle) = events.borrow().as_ref()
        && let Err(error) = handle.submit(Batch {
            version: PROTOCOL_VERSION,
            ops: vec![Op::Text {
                id: raw,
                text: count.get().to_string(),
            }],
        })
    {
        eprintln!("{error}");
    }
}
