//! Mode resets from hostile batches must rebuild a previously rendered logical index.
use super::{fixtures::*, *};
use tansy_core::{
    ItemExtent, ListAxis, ListConfig, ListExtent, ListRowsRequest, ListRun, ListSplice,
};
use tansy_core::{Patch, PropsPatch};

const LIST: u64 = 65_536;
const ROW: u64 = 65_537;

fn config(windowed: bool) -> Result<ListConfig, tansy_core::ValueError> {
    Ok(ListConfig {
        row_metadata: tansy_core::ListMetadata::default(),
        axis: ListAxis::Vertical,
        extent: ListExtent::Fixed(ItemExtent::new(10.0)?),
        overscan: None,
        windowed,
    })
}

fn mode(windowed: bool) -> Result<Op, tansy_core::ValueError> {
    Ok(Op::Patch {
        id: id(LIST),
        props: PropsPatch {
            list: Some(Box::new(Patch::Set(config(windowed)?))),
            ..Default::default()
        },
    })
}

fn declaration(
    count: u32,
    revision: u64,
    row: u32,
    insert: u32,
) -> Result<Op, tansy_core::ValueError> {
    Ok(Op::ListRows(Box::new(ListRowsRequest::new(
        id(LIST),
        revision,
        count,
        Box::new([ListRun {
            start: row,
            count: 1,
        }]),
        Box::new([ListSplice {
            at: 0,
            remove: 0,
            insert,
        }]),
    )?)))
}

fn wheel(cx: &mut gpui::VisualTestContext, distance: f32) {
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(50.0), px(50.0)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-distance))),
        ..Default::default()
    });
}

#[::core::prelude::v1::test]
fn hostile_reset_batches_rebuild_from_the_final_declaration() -> TestResult {
    for declaration_before_reset in [false, true] {
        let mut app = TestAppContext::single();
        let (entity, cx) = app.add_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        commit(
            cx,
            &entity,
            vec![
                view(
                    LIST,
                    Props {
                        list: Some(Box::new(config(true)?)),
                        style: Style {
                            width: Some(points(200.0)),
                            height: Some(points(100.0)),
                            ..Default::default()
                        }
                        .into(),
                        ..Default::default()
                    },
                ),
                append(0, LIST),
                view(ROW, Props::default()),
                append(LIST, ROW),
                declaration(1000, 1, 0, 1000)?,
            ],
        )?;
        assert!(painted(cx, &entity, id(ROW)).is_some());
        wheel(cx, 200.0);
        let ops = if declaration_before_reset {
            vec![
                declaration(1005, 2, 0, 5)?,
                mode(false)?,
                mode(true)?,
                Op::Remove {
                    parent: id(LIST),
                    child: id(ROW),
                },
            ]
        } else {
            vec![mode(false)?, mode(true)?, declaration(17, 1, 6, 17)?]
        };
        // Production apply plus a headless frame must not use stale row keys/counts.
        commit(cx, &entity, ops)?;
        let offset = cx.update(|_, cx| entity.read(cx).renderer.scroll_offset(id(LIST)));
        assert_eq!(offset.map(|offset| offset.y), Some(px(0.0)));
        if declaration_before_reset {
            assert!(painted(cx, &entity, id(ROW)).is_none());
        } else {
            assert_eq!(
                painted(cx, &entity, id(ROW))
                    .ok_or("new row not painted")?
                    .top(),
                px(60.0)
            );
        }
        wheel(cx, 10_000.0);
        let offset = cx.update(|_, cx| entity.read(cx).renderer.scroll_offset(id(LIST)));
        assert_eq!(
            offset.map(|offset| offset.y),
            Some(px(if declaration_before_reset { 0.0 } else { 70.0 }))
        );
    }
    Ok(())
}
