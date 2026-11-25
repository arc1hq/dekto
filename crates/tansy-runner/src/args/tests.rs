use super::*;

#[test]
fn titlebar_accepted_forms_and_default() -> Result<(), UsageError> {
    use tansy_gpui::Titlebar;
    assert_eq!(
        Arguments::parse(["bundle"].map(Into::into))?
            .window
            .titlebar,
        Titlebar::Standard
    );
    for (value, expected) in [
        ("standard", Titlebar::Standard),
        ("transparent", Titlebar::Transparent { height: 52.0 }),
        ("transparent:28", Titlebar::Transparent { height: 28.0 }),
        ("transparent:96", Titlebar::Transparent { height: 96.0 }),
        ("transparent:40.5", Titlebar::Transparent { height: 40.5 }),
    ] {
        assert_eq!(
            Arguments::parse(["bundle", "--titlebar", value].map(Into::into))?
                .window
                .titlebar,
            expected
        );
    }
    Ok(())
}

fn command(arguments: &[&str]) -> Result<Command, UsageError> {
    Command::parse(arguments.iter().map(Into::into))
}

#[test]
fn dev_takes_the_window_s_flags_and_no_others() -> Result<(), UsageError> {
    let Command::Dev(defaults) = command(&["--dev"])? else {
        panic!("--dev was asked for")
    };
    assert_eq!(defaults.title, tansy_gpui::Options::default().title);
    let Command::Dev(window) = command(&[
        "--dev",
        "--title",
        "App",
        "--width",
        "320",
        "--height",
        "240",
        "--titlebar",
        "transparent:40",
    ])?
    else {
        panic!("--dev was asked for")
    };
    assert_eq!(window.title, "App");
    assert_eq!(window.width.to_bits(), 320.0_f32.to_bits());
    assert_eq!(window.height.to_bits(), 240.0_f32.to_bits());
    assert_eq!(
        window.titlebar,
        tansy_gpui::Titlebar::Transparent { height: 40.0 }
    );
    for (arguments, error) in [
        (vec!["--dev", "--timings"], UsageError::DevTimings),
        (vec!["--dev", "--development"], UsageError::Syntax),
        (vec!["--dev", "app.js"], UsageError::Syntax),
        (vec!["--dev", "--dev"], UsageError::Syntax),
        (
            vec!["--dev", "--title", "a", "--title", "b"],
            UsageError::Syntax,
        ),
        (vec!["--dev", "--help"], UsageError::Help),
        (vec!["app.js", "--dev"], UsageError::Syntax),
        (vec!["--title", "a", "--dev"], UsageError::Syntax),
    ] {
        assert_eq!(command(&arguments).err(), Some(error), "{arguments:?}");
    }
    Ok(())
}

#[test]
fn version_takes_json_and_nothing_else() {
    assert!(matches!(
        command(&["--version"]),
        Ok(Command::Version { json: false })
    ));
    assert!(matches!(
        command(&["--version", "--json"]),
        Ok(Command::Version { json: true })
    ));
    for arguments in [
        vec!["--version", "--title"],
        vec!["--version", "--json", "--json"],
        vec!["--json", "--version"],
        vec!["app.js", "--version"],
    ] {
        assert_eq!(
            command(&arguments).err(),
            Some(UsageError::Syntax),
            "{arguments:?}"
        );
    }
}

#[test]
fn a_bundle_is_run_as_before() {
    assert!(matches!(
        command(&["app.js", "--timings", "--development"]),
        Ok(Command::Run(Arguments {
            timings: true,
            development: true,
            ..
        }))
    ));
    assert_eq!(command(&[]).err(), Some(UsageError::Syntax));
    assert_eq!(command(&["--help"]).err(), Some(UsageError::Help));
}

#[test]
fn titlebar_bad_values_and_repeated_flag() {
    for value in [
        "",
        "other",
        "standard:52",
        "transparent:",
        "transparent:52pt",
        "transparent:NaN",
        "transparent:inf",
        "transparent:-inf",
        "transparent:27.99",
        "transparent:96.01",
        "transparent:0",
        "transparent:52:52",
    ] {
        assert_eq!(
            Arguments::parse(["bundle", "--titlebar", value].map(Into::into)).err(),
            Some(UsageError::Titlebar)
        );
    }
    assert_eq!(
        Arguments::parse(["bundle", "--titlebar"].map(Into::into)).err(),
        Some(UsageError::Titlebar)
    );
    assert_eq!(
        Arguments::parse(
            [
                "bundle",
                "--titlebar",
                "standard",
                "--titlebar",
                "transparent"
            ]
            .map(Into::into)
        )
        .err(),
        Some(UsageError::Syntax)
    );
    assert!(UsageError::Syntax.to_string().contains("--titlebar"));
}
