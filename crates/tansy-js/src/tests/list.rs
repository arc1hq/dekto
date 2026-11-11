use super::*;
use std::io::Write;
use std::process::{Command, Stdio};
use tansy_core::{EventKind, Kind, NodeId, Op, Patch, Tree};

#[test]
fn list_row_removal_and_navigation_fit_the_default_heap() -> TestResult {
    // Use the production bundler and pinned real reconciler, not a simulated host config.
    let mut builder = Command::new("node")
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packages/tansy"))
        .args([
            "--input-type=module",
            "--eval",
            r"
            import {build} from 'esbuild';
            import {hostDefines,hostPlugins} from '../../scripts/bundle.mjs';
            let source=''; for await(const chunk of process.stdin) source+=chunk;
            const result=await build({stdin:{contents:source,resolveDir:process.cwd()},bundle:true,write:false,format:'iife',platform:'neutral',define:hostDefines(true),plugins:hostPlugins()});
            process.stdout.write(result.outputFiles[0].text);
            ",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()?;
    builder
        .stdin
        .take()
        .ok_or("missing bundler stdin")?
        .write_all(include_bytes!("list-removal.js"))?;
    let bundle = builder.wait_with_output()?;
    assert!(bundle.status.success());
    let bundle = String::from_utf8(bundle.stdout)?;
    for count in [10, 1000, 10_000] {
        for (decorated, wrapper_labels) in [(false, false), (true, false), (true, true)] {
            let source = format!(
                "globalThis.rowCount={count};globalThis.decorated={decorated};globalThis.wrapperLabels={wrapper_labels};{bundle}"
            );
            let mut config = options(&source);
            let root = NodeId::new(0)?;
            config.startup.roots = vec![root];
            let mut tree = Tree::new();
            tree.add_root(root)?;
            let (sender, receiver) = mpsc::channel();
            let runtime = spawn(config, move |output| {
                let _ = sender.send(output);
            })?;
            let initial = next_list_batch(&receiver)?;
            let buttons: Vec<_> = initial
                .ops
                .iter()
                .filter_map(|op| match op {
                    Op::Create {
                        id,
                        kind: Kind::View(props),
                    } if props.press => Some(*id),
                    _ => None,
                })
                .take(2)
                .collect();
            tree.apply(initial)?;
            let [remove, navigate] = buttons.as_slice() else {
                return Err("missing List controls".into());
            };
            runtime.event(Event {
                node: *remove,
                kind: EventKind::Press,
            })?;
            let removed = next_list_batch(&receiver)?;
            assert!(matches!(removed.ops.first(), Some(Op::Remove { .. })));
            assert!(matches!(removed.ops.get(1), Some(Op::Destroy { .. })));
            assert_eq!(
                removed.ops.len(),
                if wrapper_labels { count + 1 } else { 2 }
            );
            for (index, operation) in removed.ops.iter().skip(2).enumerate() {
                let Op::Patch { props, .. } = operation else {
                    return Err("expected wrapper accessibility patch".into());
                };
                let Some(Patch::Set(accessibility)) = props.accessibility.as_deref() else {
                    return Err("expected replacement accessibility declaration".into());
                };
                assert_eq!(
                    accessibility
                        .label
                        .as_ref()
                        .map(tansy_core::AccessibilityText::as_str),
                    Some(format!("Wrapper row {} index {index}", index + 1).as_str())
                );
            }
            let before = tree.nodes().count();
            tree.apply(removed)?;
            assert_eq!(tree.nodes().count(), before - if decorated { 4 } else { 3 });
            runtime.event(Event {
                node: *navigate,
                kind: EventKind::Press,
            })?;
            tree.apply(next_list_batch(&receiver)?)?;
            assert!(tree.nodes().count() < 10);
            runtime.shutdown();
            runtime.join()?;
        }
    }
    Ok(())
}

fn next_list_batch(receiver: &Receiver<Output>) -> Result<Batch, Box<dyn StdError>> {
    loop {
        match receiver.recv_timeout(Duration::from_secs(30))? {
            Output::Batch(batch) => return Ok(batch),
            Output::Acknowledged(_) | Output::Ready => {}
            other => return Err(format!("unexpected output before List commit: {other:?}").into()),
        }
    }
}
