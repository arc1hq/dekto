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

#[test]
fn dev_usage_errors_open_no_window() -> Result<(), Box<dyn std::error::Error>> {
    for (arguments, message) in [
        (
            vec!["--dev", "--timings"],
            "--timings cannot be used with --dev",
        ),
        (vec!["--dev", "app.js"], "usage:"),
        (vec!["app.js", "--dev"], "usage:"),
        (vec!["--version", "--dev"], "usage:"),
    ] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_tansy-runner"))
            .args(&arguments)
            .output()?;
        assert_eq!(output.status.code(), Some(2), "{arguments:?}");
        let text = String::from_utf8(output.stderr)?;
        assert!(text.starts_with(message), "{arguments:?}: {text}");
        assert!(output.stdout.is_empty());
    }
    Ok(())
}

#[test]
fn the_version_names_the_protocol_and_the_host_interface() -> Result<(), Box<dyn std::error::Error>>
{
    let version = |arguments: &[&str]| -> Result<String, Box<dyn std::error::Error>> {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_tansy-runner"))
            .args(arguments)
            .output()?;
        assert_eq!(output.status.code(), Some(0));
        Ok(String::from_utf8(output.stdout)?)
    };
    let runner = env!("CARGO_PKG_VERSION");
    let protocol = tansy_core::PROTOCOL_VERSION;
    let host = tansy_js::HOST_INTERFACE_VERSION;
    assert_eq!(
        version(&["--version"])?,
        format!("tansy-runner {runner} (protocol {protocol}, host interface {host})\n")
    );
    assert_eq!(
        version(&["--version", "--json"])?,
        format!(
            "{{\"runner\":\"{runner}\",\"protocol\":{protocol},\"host_interface\":{host},\"modules\":{{}}}}\n"
        )
    );
    Ok(())
}
