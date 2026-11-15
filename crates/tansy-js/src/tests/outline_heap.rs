//! Source/index heap gates using the real host's quiescent full-GC accounting.
use super::windowed_heap::{collected, live_bytes};
use super::*;
use tansy_core::{EventKind, NodeId};

const DEADLINE: Duration = Duration::from_secs(120);

fn wait_for_phase(receiver: &Receiver<Output>, phase: &str) -> TestResult {
    loop {
        match receiver.recv_timeout(DEADLINE)? {
            Output::Console { text, .. } if text == phase => return Ok(()),
            Output::Console { text, .. } => {
                return Err(format!("unexpected console: {text}").into());
            }
            Output::Stopped(reason) => return Err(format!("stopped: {reason:?}").into()),
            _ => {}
        }
    }
}

fn outline_gate(count: u32) -> TestResult {
    let bundle = bundle_app(include_bytes!("outline-heap.js"))?;
    let started = Instant::now();
    for shape in ["flat", "balanced"] {
        let mut config = options(&format!(
            "globalThis.outlineHeap={{count:{count},shape:'{shape}'}};{bundle}"
        ));
        if count > 100_000 {
            // App data alone exceeds the production heap at one million items.
            config.limits.memory_bytes = 2 * 1024 * 1024 * 1024;
        }
        let (sender, receiver) = mpsc::channel();
        let handle = spawn(config, move |output| {
            let _ = sender.send(output);
        })?;
        let measured = (|| -> TestResult {
            loop {
                match receiver.recv_timeout(DEADLINE)? {
                    Output::Ready => break,
                    Output::Stopped(reason) => return Err(format!("stopped: {reason:?}").into()),
                    _ => {}
                }
            }
            let baseline = live_bytes(&collected(&handle)?)?;
            eprintln!("OUTLINE {count},{shape},empty,{baseline}");
            let mut data_bytes = 0;
            for phase in ["data", "list", "index", "collapsed", "expanded"] {
                handle.event(Event {
                    node: NodeId::new(0)?,
                    kind: EventKind::Press,
                })?;
                wait_for_phase(&receiver, phase)?;
                let retained = live_bytes(&collected(&handle)?)?;
                let bytes = retained
                    .checked_sub(baseline)
                    .ok_or("heap below baseline")?;
                eprintln!("OUTLINE {count},{shape},{phase},{retained} delta={bytes}");
                match phase {
                    "data" => data_bytes = bytes,
                    "list" => assert!(bytes < data_bytes + 1024 * 1024),
                    "expanded" => assert!(bytes <= 3 * data_bytes),
                    _ => assert!(bytes <= 2 * data_bytes),
                }
            }
            Ok(())
        })();
        handle.shutdown();
        handle.join()?;
        measured?;
    }
    eprintln!(
        "OUTLINE {count} gate: {:.3}s",
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

#[test]
fn outline_sources_100k_retained_heap() -> TestResult {
    outline_gate(100_000)
}

#[test]
#[ignore = "million-item heap acceptance matrix takes longer than the default check budget"]
fn outline_sources_million_item_retained_heap() -> TestResult {
    outline_gate(1_000_000)
}
