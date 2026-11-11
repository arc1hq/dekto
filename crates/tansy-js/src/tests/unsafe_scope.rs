use std::{fs, path::Path};

/// The one file allowed to leave safe Rust: the engine heap probe.
const HEAP_PROBE: &str = "crates/tansy-js/src/heap_probe.rs";

/// Workspace-relative `path:line` of every Rust line that leaves safe Rust or names
/// the lint that forbids doing so.
fn sites_outside_safe_rust(root: &Path) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    // Built at runtime so that this file does not match its own needles.
    let keyword = ["un", "safe"].concat();
    let lint = format!("{keyword}_code");
    let mut sites = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(&directory)? {
            let path = entry?.path();
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("");
            if path.is_dir() {
                if !name.starts_with('.') && name != "target" && name != "node_modules" {
                    pending.push(path);
                }
                continue;
            }
            if path.extension().and_then(|extension| extension.to_str()) != Some("rs") {
                continue;
            }
            let text = fs::read_to_string(&path)?;
            for (index, line) in text.lines().enumerate() {
                if line.contains(&lint) || has_unsafe_keyword(line, &keyword) {
                    let relative = path.strip_prefix(root)?.to_string_lossy().into_owned();
                    sites.push(format!("{relative}:{}", index + 1));
                }
            }
        }
    }
    sites.sort();
    Ok(sites)
}

/// True when `line` uses the keyword as code: before a block, `fn`, `impl`, `extern`,
/// `trait` or an attribute's parenthesis. Prose such as "no unsafe numbers" and
/// identifiers that merely contain the word do not count.
fn has_unsafe_keyword(line: &str, keyword: &str) -> bool {
    line.match_indices(keyword).any(|(start, _)| {
        let identifier = |character: char| character.is_alphanumeric() || character == '_';
        let before = line.get(..start).and_then(|head| head.chars().next_back());
        let rest = line.get(start + keyword.len()..).unwrap_or("");
        if before.is_some_and(identifier) || rest.chars().next().is_some_and(identifier) {
            return false;
        }
        let rest = rest.trim_start();
        rest.starts_with('{')
            || rest.starts_with('(')
            || ["fn", "impl", "extern", "trait"].iter().any(|item| {
                rest.strip_prefix(item)
                    .is_some_and(|tail| !tail.chars().next().is_some_and(identifier))
            })
    })
}

#[test]
fn only_the_heap_probe_leaves_safe_rust() -> super::TestResult {
    let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let sites = sites_outside_safe_rust(root)?;
    let elsewhere: Vec<_> = sites
        .iter()
        .filter(|site| !site.starts_with(&format!("{HEAP_PROBE}:")))
        .collect();
    assert!(elsewhere.is_empty(), "{elsewhere:?}");
    // The scan finds the probe's own blocks and lint allowance, so it does see code.
    assert!(sites.len() >= 3, "{sites:?}");
    Ok(())
}

#[test]
fn the_scan_tells_code_from_prose() {
    let keyword = ["un", "safe"].concat();
    for code in [
        format!("    {keyword} {{"),
        format!("let value = {keyword} {{ call() }};"),
        format!("pub {keyword} fn raw() {{}}"),
        format!("{keyword} impl Send for Raw {{}}"),
        format!("{keyword} extern \"C\" {{"),
        format!("#[{keyword}(no_mangle)]"),
    ] {
        assert!(has_unsafe_keyword(&code, &keyword), "{code}");
    }
    for prose in [
        format!("/// so no `{keyword}` is needed."),
        format!("for {keyword}_selection in selections {{"),
        format!("/// Rejects {keyword} numeric magnitudes."),
        format!("let not{keyword} = {{ 1 }};"),
        format!("{keyword} fnord"),
    ] {
        assert!(!has_unsafe_keyword(&prose, &keyword), "{prose}");
    }
}
