//! `-- --group-keys-only` times one native End or Home key dispatch, alternating,
//! inside a focus group of 10, 100 and 1,000 focusable members; `--group-tab-only`
//! times Tab out of the group and back into it. The dispatch is timed without the
//! frame it requests, with no JS responder. CSV is `shape,members,metric,median_ms,
//! p95_ms,samples`, 100 samples after 20 warmups. Fails unless every key moves focus to
//! the expected member.

use crate::bench::{Result, print_row};
use dekto_gpui::headless::Headless;

/// Isolated native focus-group dispatch with no JS responder; existing shapes stay unchanged.
pub(crate) fn report_group_navigation(tab: bool) -> Result<()> {
    use dekto_core::{Batch, FocusGroup, Kind, Modifiers, NodeId, Op, Props};
    println!("shape,members,metric,median_ms,p95_ms,samples");
    for members in [10_u64, 100, 1_000] {
        let mut window = Headless::new()?;
        let group = NodeId::new(65536)?;
        let mut ops = vec![
            Op::Create {
                id: group,
                kind: Kind::View(Props {
                    focus_group: Some(FocusGroup::default()),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: window.root(),
                child: group,
            },
        ];
        for offset in 1..=members + 1 {
            let id = NodeId::new(65536 + offset)?;
            ops.extend([
                Op::Create {
                    id,
                    kind: Kind::View(Props {
                        focusable: true.into(),
                        press: true,
                        ..Props::default()
                    }),
                },
                Op::Append {
                    parent: if offset <= members {
                        group
                    } else {
                        window.root()
                    },
                    child: id,
                },
            ]);
        }
        window.handle().submit(Batch {
            version: dekto_core::PROTOCOL_VERSION,
            ops,
        })?;
        window.apply_next()?;
        window.key("tab", Modifiers::default(), true, false);
        window.take_events();
        let mut samples = Vec::new();
        for sample in 0..120 {
            let elapsed = window.timed_key_down(
                if tab {
                    "tab"
                } else if sample % 2 == 0 {
                    "end"
                } else {
                    "home"
                },
                Modifiers::default(),
            );
            let events = window.take_events();
            let destination = if sample % 2 == 0 {
                65536 + members + u64::from(tab)
            } else {
                65537
            };
            let destination = NodeId::new(destination)?;
            if !events.iter().any(|event| {
                event.node == destination && event.kind == dekto_core::EventKind::Focus
            }) {
                return Err("focus group benchmark failed to move focus".into());
            }
            if sample >= 20 {
                samples.push(elapsed);
            }
        }
        let shape = if tab { "group_tab" } else { "group_keys" };
        print_row(format_args!("{shape},{members},dispatch"), 6, &mut samples)?;
    }
    Ok(())
}
