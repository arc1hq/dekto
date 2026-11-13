//! M1 acceptance: while the JS thread is blocked, the window keeps scrolling and its
//! hover and pressed styles keep responding. A real React bundle runs in the real
//! engine; the JS thread is held inside a console call by this test, not by a clock.
use crate::{Outcome, Output, Session};
use std::{
    cell::RefCell,
    error::Error,
    path::Path,
    process::Command,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, ThreadId},
    time::{Duration, Instant},
};
use tansy_core::{Color, Kind, Modifiers, NodeId, NodeKind, NodeRef, Scroll, Tree};
use tansy_gpui::headless::Headless;

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

/// Failure watchdog for cross-thread deliveries; channels establish the ordering.
const WATCHDOG: Duration = Duration::from_secs(20);

const ROW: Color = rgb(0xf8, 0xf9, 0xfa);
const ROW_HOVER: Color = rgb(0xff, 0xd6, 0x66);
const BUTTON: Color = rgb(0x3b, 0x5b, 0xdb);
const BUTTON_HOVER: Color = rgb(0x4c, 0x6e, 0xf5);
const BUTTON_PRESSED: Color = rgb(0xd6, 0x33, 0x6c);

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color { r, g, b, a: 255 }
}

/// Bundles `hover_stall.js` with the repository's own build settings (the esbuild
/// options of `scripts/bundle.mjs::bundle`, its defines and its plugins), resolving
/// imports from `packages/tansy` as the reconciler goldens do. Returns the classic
/// development script.
fn bundle() -> Result<String> {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let entry = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/tests/hover_stall.js");
    let package = repository.join("packages/tansy");
    let script = r#"
        import { readFileSync } from "node:fs";
        import { build } from "esbuild";
        import { hostDefines, hostPlugins } from "./scripts/bundle.mjs";
        const [entry, resolveDir] = process.argv.slice(1);
        const result = await build({
          stdin: { contents: readFileSync(entry, "utf8"), resolveDir, sourcefile: entry },
          bundle: true,
          write: false,
          format: "iife",
          platform: "neutral",
          target: "es2023",
          conditions: ["default"],
          define: hostDefines(false),
          plugins: hostPlugins(),
        });
        process.stdout.write(result.outputFiles[0].text);
    "#;
    let output = Command::new("node")
        .current_dir(&repository)
        .arg("--input-type=module")
        .arg("-e")
        .arg(script)
        .arg(&entry)
        .arg(&package)
        .output()
        .map_err(|error| format!("running node to bundle the test app: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "bundling the test app failed (run pnpm install first): {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    Ok(String::from_utf8(output.stdout)?)
}

/// The nodes the test drives, found by structure in the mounted tree.
struct App {
    viewport: NodeId,
    rows: Vec<NodeId>,
    button: NodeId,
    list: NodeId,
    list_rows: Vec<NodeId>,
}

fn find(tree: &Tree) -> Option<App> {
    let root = tree.roots().next()?;
    let column = root.children().next()?;
    let mut children = column.children();
    let viewport = children.next()?;
    let button = children.next()?;
    let list = children.next()?;
    let scrolls = matches!(viewport.kind(), NodeKind::Element(Kind::View(props)) if props.scroll == Scroll::Vertical);
    let presses = matches!(button.kind(), NodeKind::Element(Kind::View(props)) if props.press);
    let content = viewport.children().next()?;
    (scrolls && presses).then(|| App {
        viewport: viewport.id(),
        rows: content.children().map(NodeRef::id).collect(),
        button: button.id(),
        list: list.id(),
        list_rows: list.children().map(NodeRef::id).collect(),
    })
}

fn label(tree: &Tree, button: NodeId) -> Option<String> {
    let text = tree.get(button)?.children().next()?;
    match text.children().next()?.kind() {
        NodeKind::Element(Kind::Raw(content)) => Some(content.clone()),
        NodeKind::Root | NodeKind::Element(_) => None,
    }
}

/// Frame timings in milliseconds: median and maximum.
fn summary(samples: &[Duration]) -> Result<(f64, f64)> {
    let mut sorted: Vec<f64> = samples
        .iter()
        .map(|sample| sample.as_secs_f64() * 1000.0)
        .collect();
    sorted.sort_by(f64::total_cmp);
    let middle = sorted.len() / 2;
    let median = if sorted.len().is_multiple_of(2) {
        (sorted.get(middle.wrapping_sub(1)).ok_or("no samples")?
            + sorted.get(middle).ok_or("no samples")?)
            / 2.0
    } else {
        *sorted.get(middle).ok_or("no samples")?
    };
    Ok((median, *sorted.last().ok_or("no samples")?))
}

/// State only JS can change: the retained tree's revision and nodes, and the commits
/// JS has sent.
#[derive(Debug, PartialEq)]
struct Frozen {
    revision: u64,
    nodes: usize,
    label: Option<String>,
}

#[test]
// Channel receivers stay live until the session has joined, so these sends succeed.
#[allow(clippy::unwrap_used, clippy::too_many_lines)]
fn window_scrolls_hovers_and_presses_while_js_is_blocked() -> Result {
    let source = bundle()?;
    let session = Rc::new(RefCell::new(Session::new(None, false)));
    let events = session.clone();
    let mut native = Headless::with_events(move |event| events.borrow_mut().event(event))?;
    let (submitted, batches) = mpsc::channel::<ThreadId>();
    let (entered, stalled) = mpsc::channel::<ThreadId>();
    let (release, resume) = mpsc::channel::<()>();
    // Set while the JS thread is inside the stall, cleared when it leaves.
    let inside = Arc::new(AtomicBool::new(false));
    let blocked = inside.clone();
    let handler = session.borrow().output_handler(native.handle());
    let (logged, logs) = mpsc::channel();
    let output = move |output: Output| {
        if let Output::Console { text, .. } = &output {
            logged.send(text.clone()).unwrap();
        }
        let stall = matches!(&output, Output::Console { text, .. } if text == "stall");
        let batch = matches!(output, Output::Batch(_));
        handler(output);
        if batch {
            submitted.send(thread::current().id()).unwrap();
        }
        if stall {
            blocked.store(true, Ordering::SeqCst);
            entered.send(thread::current().id()).unwrap();
            // The JS thread waits here, in the middle of running the app's code.
            resume.recv().unwrap();
            blocked.store(false, Ordering::SeqCst);
        }
    };
    session.borrow_mut().start_with_output(
        tansy_js::Options {
            source,
            name: "hover_stall.js".into(),
            startup: tansy_core::Startup {
                version: tansy_core::PROTOCOL_VERSION,
                roots: vec![native.root()],
                environment: crate::initial_environment(native.root(), 640.0, 480.0),
            },
            limits: tansy_js::Limits::default(),
        },
        native.handle(),
        output,
    );
    let js_thread = batches.recv_timeout(WATCHDOG)?;
    native.apply_next()?;
    native.render_pass();
    // The thread that sent the mount is now inside the stall, so it is blocked, not
    // idle in its event loop.
    assert_eq!(stalled.recv_timeout(WATCHDOG)?, js_thread);
    assert_ne!(js_thread, thread::current().id());
    assert!(inside.load(Ordering::SeqCst));
    let app = native.inspect(find).ok_or("unexpected app tree")?;
    assert_eq!(app.rows.len(), 200);
    let frozen = |native: &mut Headless| Frozen {
        revision: native.inspect(Tree::revision),
        nodes: native.inspect(|tree| tree.nodes().count()),
        label: native.inspect(|tree| label(tree, app.button)),
    };
    let before = frozen(&mut native);
    assert_eq!(before.label.as_deref(), Some("presses 0"));
    let row = |native: &mut Headless, index: usize| -> Result<(f32, f32)> {
        let node = *app.rows.get(index).ok_or("row index")?;
        Ok(native
            .painted_bounds(node)
            .ok_or("row not painted")?
            .center())
    };
    let background = |native: &mut Headless, index: usize| -> Option<Color> {
        native.painted_background(*app.rows.get(index)?)
    };
    let mut timings = Vec::new();
    // Every input below draws exactly one frame; time it from dispatch to drawn frame.
    let mut frame = |native: &mut Headless, input: &dyn Fn(&mut Headless)| -> Result {
        let frames = native.frames();
        let start = Instant::now();
        input(native);
        timings.push(start.elapsed());
        if native.frames() != frames + 1 {
            return Err("an input must draw exactly one frame".into());
        }
        Ok(())
    };

    // Hover row 2.
    let pointer = row(&mut native, 2)?;
    frame(&mut native, &|native| native.move_pointer(pointer))?;
    assert_eq!(background(&mut native, 2), Some(ROW_HOVER));
    assert_eq!(background(&mut native, 3), Some(ROW));

    // Wheel 45pt down under the stationary pointer: row 4 moves under it.
    frame(&mut native, &|native| native.scroll_at(pointer, 0.0, -45.0))?;
    let offset = native
        .scroll_offset(app.viewport)
        .ok_or("no scroll state")?;
    assert!((offset.y - 45.0).abs() < f32::EPSILON, "{offset:?}");
    assert_eq!(background(&mut native, 4), Some(ROW_HOVER));
    assert_eq!(background(&mut native, 2), Some(ROW));

    // Another wheel, then a move to row 7: hover follows, the previous row reverts.
    frame(&mut native, &|native| native.scroll_at(pointer, 0.0, -20.0))?;
    let offset = native
        .scroll_offset(app.viewport)
        .ok_or("no scroll state")?;
    assert!((offset.y - 65.0).abs() < f32::EPSILON, "{offset:?}");
    assert_eq!(background(&mut native, 5), Some(ROW_HOVER));
    assert_eq!(background(&mut native, 4), Some(ROW));
    let seventh = row(&mut native, 7)?;
    frame(&mut native, &|native| native.move_pointer(seventh))?;
    assert_eq!(background(&mut native, 7), Some(ROW_HOVER));
    assert_eq!(background(&mut native, 5), Some(ROW));

    // Onto the button: hover, then press-down paints the pressed overlay.
    let button = native
        .painted_bounds(app.button)
        .ok_or("button not painted")?
        .center();
    assert_eq!(native.painted_background(app.button), Some(BUTTON));
    frame(&mut native, &|native| native.move_pointer(button))?;
    assert_eq!(native.painted_background(app.button), Some(BUTTON_HOVER));
    assert_eq!(background(&mut native, 7), Some(ROW));
    frame(&mut native, &|native| native.press_down(button))?;
    assert_eq!(native.painted_background(app.button), Some(BUTTON_PRESSED));
    // The press holds while the pointer leaves the button.
    frame(&mut native, &|native| native.move_pointer(seventh))?;
    assert_eq!(native.painted_background(app.button), Some(BUTTON_PRESSED));
    assert_eq!(background(&mut native, 7), Some(ROW_HOVER));
    frame(&mut native, &|native| native.move_pointer(button))?;
    assert_eq!(native.painted_background(app.button), Some(BUTTON_PRESSED));
    // Releasing on it completes the press: the overlay goes, the event is queued.
    frame(&mut native, &|native| native.release(button))?;
    assert_eq!(native.painted_background(app.button), Some(BUTTON_HOVER));
    native.exit_pointer();
    native.key("tab", Modifiers::default(), true, false);
    native.key("tab", Modifiers::default(), false, false);
    assert_eq!(
        native.painted_background(*app.rows.first().ok_or("missing first row")?),
        Some(rgb(0x66, 0xcc, 0x99))
    );
    native.key("space", Modifiers::default(), true, false);
    assert_eq!(
        native.painted_background(*app.rows.first().ok_or("missing first row")?),
        Some(BUTTON_PRESSED)
    );
    native.key("space", Modifiers::default(), false, false);
    assert_eq!(
        native.painted_background(*app.rows.first().ok_or("missing first row")?),
        Some(rgb(0x66, 0xcc, 0x99))
    );
    // A far jump realizes the already retained row contents while JS remains blocked.
    let list_bounds = native
        .painted_bounds(app.list)
        .ok_or("native list missing")?;
    let distant = *app.list_rows.get(400).ok_or("distant list row missing")?;
    assert!(native.painted_bounds(distant).is_none());
    native.scroll_at(list_bounds.center(), 0.0, -8_000.0);
    assert!(native.painted_bounds(distant).is_some());
    let paragraph = native
        .inspect(|tree| {
            tree.get(distant)
                .and_then(|row| row.children().next())
                .map(NodeRef::id)
        })
        .ok_or("row paragraph missing")?;
    assert!(
        native.painted_bounds(paragraph).is_some(),
        "new row text was painted before JS resumed"
    );
    assert_eq!(
        native.inspect(|tree| label(tree, distant)).as_deref(),
        Some("Native row 400")
    );
    // None of this reached JS state: no commit was sent, applied or pending.
    assert!(inside.load(Ordering::SeqCst), "JS is still blocked");
    assert_eq!(frozen(&mut native), before);
    assert!(batches.try_recv().is_err());
    assert!(native.apply_next().is_err());
    let (median, max) = summary(&timings)?;
    eprintln!(
        "frames while JS was blocked: {} inputs, median {median:.3} ms, max {max:.3} ms",
        timings.len()
    );

    // Unblock: JS receives the press, commits, and the commit is applied.
    release.send(())?;
    for expected in [
        "stall",
        "button:focus",
        "button:press",
        "button:down:tab",
        "button:blur",
        "row:focus",
        "button:up:tab",
        "row:down:space",
        "row:up:space",
        "row:press",
    ] {
        assert_eq!(logs.recv_timeout(WATCHDOG)?, expected);
    }
    batches.recv_timeout(WATCHDOG)?;
    native.apply_next()?;
    assert!(!inside.load(Ordering::SeqCst));
    let after = frozen(&mut native);
    assert_eq!(after.revision, before.revision + 1);
    assert_eq!(after.label.as_deref(), Some("presses 1"));
    // The hovered button keeps its hover across the commit that relabelled it.
    assert_eq!(native.painted_background(app.button), Some(BUTTON));
    assert_eq!(session.borrow_mut().finish(Ok(())), Outcome::Success);
    Ok(())
}
