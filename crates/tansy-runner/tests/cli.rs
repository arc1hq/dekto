//! Usage failures never start a native application.
// Marks every item as test code for clippy; integration tests always build with cfg(test).
#![cfg(test)]
#[test]
fn usage_and_io_exit_codes() -> Result<(), Box<dyn std::error::Error>> {
    for arguments in [vec!["--help"], vec!["bundle", "--help"]] {
        let help = std::process::Command::new(env!("CARGO_BIN_EXE_tansy-runner"))
            .args(arguments)
            .output()?;
        assert_eq!(help.status.code(), Some(0));
        assert!(String::from_utf8(help.stdout)?.contains("usage:"));
    }
    for arguments in [vec![], vec!["--bad"], vec!["bundle", "--width", "NaN"]] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_tansy-runner"))
            .args(arguments)
            .output()?;
        assert_eq!(output.status.code(), Some(2));
        assert!(!output.stderr.is_empty());
    }
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_tansy-runner"))
        .arg("/nonexistent/tansy-test-bundle.js")
        .output()?;
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8(output.stderr)?.contains("could not read bundle"));
    Ok(())
}
