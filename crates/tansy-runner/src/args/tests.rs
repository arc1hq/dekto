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

/// The test key's base64, a valid key.
fn test_key() -> String {
    tansy_updates::testing::base64(&tansy_updates::testing::test_key().unwrap().to_bytes())
}

/// `app.js` with every update flag and `extra` after them.
fn with_updates(extra: &[&str]) -> Result<Command, UsageError> {
    let key = test_key();
    let mut arguments = vec![
        "app",
        "--update-app",
        "dev.tansy.test",
        "--update-key",
        &key,
        "--update-store",
        "/tmp/store",
    ];
    arguments.extend_from_slice(extra);
    command(&arguments)
}

#[test]
fn update_settings_come_all_together() {
    let Ok(Command::Run(arguments)) = with_updates(&["--timings"]) else {
        panic!("every update flag was given")
    };
    let updates = arguments.updates.expect("update settings");
    assert_eq!(updates.app.as_str(), "dev.tansy.test");
    assert_eq!(updates.key, tansy_updates::testing::test_key().unwrap());
    assert_eq!(updates.store, std::path::Path::new("/tmp/store"));
    assert_eq!(arguments.bundle, std::path::Path::new("app"));
    assert!(arguments.timings);
    // Without them the bundle runs as before.
    let Ok(Command::Run(plain)) = command(&["app.js", "--timings"]) else {
        panic!("a bundle was given")
    };
    assert!(plain.updates.is_none());
}

#[test]
fn every_update_flag_misuse_is_its_own_usage_error() {
    use tansy_updates::{AppIdError, KeyError};
    let key = test_key();
    let key = key.as_str();
    for (arguments, error) in [
        (
            vec!["app", "--update-app", "dev.tansy.test"],
            UsageError::PartialUpdates,
        ),
        (vec!["app", "--update-key", key], UsageError::PartialUpdates),
        (
            vec!["app", "--update-store", "/tmp/store"],
            UsageError::PartialUpdates,
        ),
        (
            vec!["app", "--update-app", "dev.tansy.test", "--update-key", key],
            UsageError::PartialUpdates,
        ),
        (
            vec!["app", "--update-key", key, "--update-store", "/tmp/store"],
            UsageError::PartialUpdates,
        ),
        (
            vec!["app", "--update-app", ""],
            UsageError::UpdateApp(AppIdError::Labels),
        ),
        (
            vec!["app", "--update-app", "notes"],
            UsageError::UpdateApp(AppIdError::Labels),
        ),
        (
            vec!["app", "--update-app", "Dev.Tansy"],
            UsageError::UpdateApp(AppIdError::Label),
        ),
        (
            vec!["app", "--update-key", ""],
            UsageError::UpdateKey(KeyError::Encoding),
        ),
        (
            vec!["app", "--update-key", "AAAA"],
            UsageError::UpdateKey(KeyError::Encoding),
        ),
        (vec!["app", "--update-store", ""], UsageError::UpdateStore),
        (vec!["app", "--update-app"], UsageError::Syntax),
        (vec!["app", "--update-key"], UsageError::Syntax),
        (vec!["app", "--update-store"], UsageError::Syntax),
        (
            vec!["--dev", "--update-app", "dev.tansy.test"],
            UsageError::DevUpdates,
        ),
        (vec!["--dev", "--update-key", key], UsageError::DevUpdates),
        (
            vec!["--dev", "--update-store", "/tmp/store"],
            UsageError::DevUpdates,
        ),
    ] {
        assert_eq!(command(&arguments).err(), Some(error), "{arguments:?}");
    }
    for repeated in ["--update-app", "--update-key", "--update-store"] {
        let value = if repeated == "--update-key" {
            key
        } else {
            "dev.tansy.other"
        };
        assert_eq!(
            with_updates(&[repeated, value]).err(),
            Some(UsageError::Syntax),
            "{repeated}"
        );
    }
}

#[cfg(unix)]
#[test]
fn update_values_that_are_not_utf_8_are_refused_by_their_flag() {
    use std::os::unix::ffi::OsStringExt;
    let bytes = || std::ffi::OsString::from_vec(vec![b'a', 0xff, b'.', b'b']);
    for (flag, error) in [
        (
            "--update-app",
            UsageError::UpdateApp(tansy_updates::AppIdError::Label),
        ),
        (
            "--update-key",
            UsageError::UpdateKey(tansy_updates::KeyError::Encoding),
        ),
    ] {
        assert_eq!(
            Command::parse(["app".into(), flag.into(), bytes()]).err(),
            Some(error)
        );
    }
}
