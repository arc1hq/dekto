//! Applies the exact batches emitted by the pinned React reconciler.
use crate::support::fixture;
use std::{error::Error, fs, path::Path};
use tansy_core::{Batch, NodeId, Tree};

#[derive(serde::Deserialize)]
struct GoldenSession {
    scenario: String,
    roots: Vec<NodeId>,
    batches: Vec<Batch>,
}

#[test]
fn reconciler_goldens_apply() -> Result<(), Box<dyn Error>> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/reconciler");
    let mut scenarios = 0;
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.extension().is_none_or(|extension| extension != "json") {
            continue;
        }
        let fixture: GoldenSession =
            serde_json::from_value(fixture::parse(&fs::read_to_string(&path)?)?)?;
        let mut tree = Tree::new();
        for root in fixture.roots {
            tree.add_root(root)?;
        }
        for (index, batch) in fixture.batches.into_iter().enumerate() {
            let result = tree.apply(batch);
            assert!(
                result.is_ok(),
                "{} batch {index}: {result:?}",
                fixture.scenario
            );
        }
        scenarios += 1;
    }
    assert!(scenarios > 0, "golden directory must not be empty");
    Ok(())
}
