//! Real React bundles, real engine, retained tree, layout and pointer hit testing.
use super::single_session;
use crate::Outcome;
use dekto_core::{Kind, NodeKind};
use dekto_gpui::headless::Headless;
use dekto_js::Output;
use std::sync::mpsc;
type Result = std::result::Result<(), Box<dyn std::error::Error>>;

#[test]
#[cfg(debug_assertions)]
fn production_and_development_counter() -> Result {
    for suffix in ["", ".development"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../examples/counter/dist/counter{suffix}.js"));
        let source = std::fs::read_to_string(&path)
            .map_err(|error| format!("{}: {error}; run pnpm build first", path.display()))?;
        let (events, clicks) = mpsc::channel();
        let mut renderer = Headless::with_events(move |event| {
            let _ = events.send(event);
        })?;
        let (submitted, batches) = mpsc::channel();
        let mut session = single_session();
        let handler = session.output_handler(renderer.handle());
        let output = move |output| {
            let batch = matches!(output, Output::Batch(_));
            handler(output);
            if batch {
                submitted.send(()).unwrap();
            }
        };
        session.start_with_output(
            dekto_js::Options {
                source,
                name: path.display().to_string(),
                startup: dekto_core::Startup {
                    version: dekto_core::PROTOCOL_VERSION,
                    roots: vec![renderer.root()],
                    environment: crate::initial_environment(renderer.root(), 640.0, 480.0),
                    fonts: dekto_core::FontFamilies::default(),
                },
                limits: dekto_js::Limits::default(),
                updates: dekto_js::UpdateFeed::default(),
                modules: dekto_js::NativeModules::default(),
                http: dekto_js::NativeHttp::default(),
                sockets: dekto_js::NativeSockets::default(),
                files: dekto_js::NativeFiles::default(),
                storage: dekto_js::Options::memory_storage(),
                refresh: false,
            },
            renderer.handle(),
            output,
        );
        // This timeout is a failure watchdog; the channel establishes ordering.
        batches.recv_timeout(std::time::Duration::from_secs(10))?;
        renderer.apply_next()?;
        renderer.inspect(assert_initial_tree);
        for count in ["1", "2"] {
            // Harness viewport matches the default 640x480 native window.
            assert!(renderer.click_node(dekto_core::NodeId::new(65_540)?));
            session.event(clicks.try_recv()?);
            batches.recv_timeout(std::time::Duration::from_secs(10))?;
            renderer.apply_next()?;
            renderer.inspect(|tree| {
                assert!(tree.nodes().any(|node| {
                    matches!(node.kind(), NodeKind::Element(Kind::Raw(text)) if text == count)
                }));
            });
        }
        assert_eq!(session.finish(Ok(())), Outcome::Success);
    }
    Ok(())
}

fn assert_initial_tree(tree: &dekto_core::Tree) {
    let column = tree.roots().next().unwrap().children().next().unwrap();
    let children: Vec<_> = column.children().collect();
    assert_eq!(children.len(), 2);
    let NodeKind::Element(Kind::View(props)) = column.kind() else {
        panic!("expected column")
    };
    assert_eq!(
        serde_json::to_value(&props.style).unwrap(),
        serde_json::json!({"padding":[24.0,24.0,24.0,24.0],"gap":16.0,"align":"center"}),
    );
    let NodeKind::Element(Kind::Text(props)) = children[0].kind() else {
        panic!("expected count")
    };
    assert_eq!(
        serde_json::to_value(&props.style).unwrap(),
        serde_json::json!({"font_size":32.0,"font_weight":"bold"}),
    );
    assert!(matches!(
        children[0].children().next().unwrap().kind(),
        NodeKind::Element(Kind::Raw(text)) if text == "0"
    ));
    let NodeKind::Element(Kind::View(props)) = children[1].kind() else {
        panic!("expected button")
    };
    assert!(props.press);
    assert_eq!(
        serde_json::to_value(&props.style).unwrap(),
        serde_json::json!({"padding":[12.0,20.0,12.0,20.0],"background":[65,105,225,255],"border_radius":8.0}),
    );
    let label = children[1].children().next().unwrap();
    let NodeKind::Element(Kind::Text(props)) = label.kind() else {
        panic!("expected label")
    };
    assert_eq!(
        serde_json::to_value(&props.style).unwrap(),
        serde_json::json!({"color":[255,255,255,255],"font_size":16.0}),
    );
    assert!(matches!(
        label.children().next().unwrap().kind(),
        NodeKind::Element(Kind::Raw(text)) if text == "Increment"
    ));
}
