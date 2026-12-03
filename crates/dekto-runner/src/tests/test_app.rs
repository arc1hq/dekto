//! Builds the React test apps in `src/tests/` the way the repository builds an app.
use std::{error::Error, path::Path, process::Command};

/// Bundles `src/tests/<entry>` with the repository's own build settings (the esbuild
/// options of `scripts/bundle.mjs::bundle`, its defines and its plugins), resolving
/// imports from `packages/dekto` as the reconciler goldens do. Returns the classic
/// development script.
pub(super) fn bundle(entry: &str) -> Result<String, Box<dyn Error>> {
    build(entry, false)
}

/// [`bundle`], as the production script.
pub(super) fn production(entry: &str) -> Result<String, Box<dyn Error>> {
    build(entry, true)
}

fn build(entry: &str, production: bool) -> Result<String, Box<dyn Error>> {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let entry = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/tests")
        .join(entry);
    let package = repository.join("packages/dekto");
    let script = r#"
        import { readFileSync } from "node:fs";
        import { build } from "esbuild";
        import { hostDefines, hostPlugins } from "./scripts/bundle.mjs";
        const [entry, resolveDir, mode] = process.argv.slice(1);
        const result = await build({
          stdin: { contents: readFileSync(entry, "utf8"), resolveDir, sourcefile: entry },
          bundle: true,
          write: false,
          format: "iife",
          platform: "neutral",
          target: "es2023",
          minify: mode === "production",
          conditions: ["default"],
          define: hostDefines(mode === "production"),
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
        .arg(if production {
            "production"
        } else {
            "development"
        })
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
