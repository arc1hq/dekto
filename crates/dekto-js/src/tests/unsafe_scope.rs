use std::{fs, path::Path};

/// The files allowed to leave safe Rust: the engine heap probe, by the user's QUIT-1
/// decision (2026-11-18) `dekto-gpui`'s quit Apple Event handler, by CARET-1b's
/// brief `dekto-gpui`'s run-time lookup of the non-blinking caret setting, a C function
/// that no safe binding reaches, by the net stream's byte-view decision (2026-12-04)
/// the slice view of engine buffers that request bodies and UTF-8 decoding read, and by
/// the dialogs design (dlg-d §6, 2026-12-09) `dekto-gpui`'s open and save panel creation,
/// whose nil return objc2-app-kit 0.3.2 types non-null, by NTF-1 `dekto-gpui`'s
/// notification centre adapter, whose delegate is a defined class and whose completions
/// take raw pointers, by the status items decision (TRAY-1) `dekto-gpui`'s status
/// menu target, a defined class set with the unsafe `setTarget:` and `setAction:`, by
/// the password field decision (PWD-1) `dekto-gpui`'s two Carbon calls that turn secure
/// event input on and off, which no safe binding reaches, and by hue-11f's brief
/// `dekto-gpui`'s view over a standard title bar, a defined class so that the pointer
/// passes through it.
const ALLOWED: [&str; 9] = [
    "crates/dekto-js/src/heap_probe.rs",
    "crates/dekto-js/src/web/bytes.rs",
    "crates/dekto-gpui/src/appkit.rs",
    "crates/dekto-gpui/src/quit_event.rs",
    "crates/dekto-gpui/src/non_blinking.rs",
    "crates/dekto-gpui/src/file_dialog/macos.rs",
    "crates/dekto-gpui/src/notifications/center.rs",
    "crates/dekto-gpui/src/status_item/native.rs",
    "crates/dekto-gpui/src/secure_input/macos.rs",
];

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
fn only_the_allowed_files_leave_safe_rust() -> super::TestResult {
    let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let sites = sites_outside_safe_rust(root)?;
    let elsewhere: Vec<_> = sites
        .iter()
        .filter(|site| {
            !ALLOWED
                .iter()
                .any(|file| site.starts_with(&format!("{file}:")))
        })
        .collect();
    assert!(elsewhere.is_empty(), "{elsewhere:?}");
    // The scan finds each allowed file's own blocks and lint allowance, so it does see code.
    for file in ALLOWED {
        let found = sites
            .iter()
            .filter(|site| site.starts_with(&format!("{file}:")))
            .count();
        assert!(found >= 2, "{file}: {sites:?}");
    }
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
