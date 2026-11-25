//! What the engine prints as a stack. `tansy dev` maps these texts to the app's sources, so
//! the format, the line base and the column unit are pinned here.

use super::*;
use serde_json::{Value as Json, json};
use std::path::Path;

/// The bundle's path as `tansy dev` gives it, with characters that frames also use.
const BUNDLE: &str = "/apps/my app (1)/node_modules/.cache/tansy/dev/run-7/app.1.js";

/// Everything the engine reported, in order, as the fixture holds it.
fn reports(outputs: &[Output]) -> Vec<Json> {
    outputs
        .iter()
        .filter_map(|output| match output {
            Output::Exception {
                message,
                stack,
                rejection,
                ..
            } => Some(json!({ "message": message, "stack": stack, "rejection": rejection })),
            Output::Console { level, text } => {
                Some(json!({ "console": format!("{level:?}").to_lowercase(), "text": text }))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn stacks_are_the_ones_the_cli_parses() -> TestResult {
    let built: Json = serde_json::from_str(&node(
        "packages/tansy-cli/fixtures/stacks",
        r"
        import {build} from 'esbuild';
        import {bundleOptions} from '../../src/bundler.ts';
        const outfile=process.cwd()+'/node_modules/.cache/tansy/dev/run-7/app.1.js';
        const result=await build({
          ...bundleOptions({entry:'src/index.ts',outfile,production:false,write:false}),
          absWorkingDir:process.cwd(),
        });
        const text=extension=>result.outputFiles.find(({path})=>path.endsWith(extension)).text;
        console.log(JSON.stringify({bundle:text('.js'),map:text('.map')}));
        ",
        b"",
    )?)?;
    let mut config = options(built["bundle"].as_str().ok_or("missing bundle")?);
    config.name = BUNDLE.into();
    let (outputs, _) = manual_options(config, vec![])?;
    let captured = json!({
        "path": BUNDLE,
        "bundle": built["bundle"],
        "map": built["map"],
        "reports": reports(&outputs),
    });
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/tansy-cli/fixtures/stacks/engine.json");
    if std::env::var_os("TANSY_CAPTURE_STACKS").is_some() {
        std::fs::write(&path, serde_json::to_string_pretty(&captured)?)?;
        return Ok(());
    }
    let committed: Json = serde_json::from_str(&std::fs::read_to_string(&path)?)?;
    assert_eq!(captured, committed);
    Ok(())
}
