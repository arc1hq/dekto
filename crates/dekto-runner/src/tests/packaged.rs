//! A packaged app runs the bundle its launch settings name, as `run` wires it. The process
//! tests (`tests/packaged.rs`) cover the executable itself up to the bundle's read; this is
//! the rest, in a test window.
use super::{
    ImageTestDirectory, TestResult,
    reports::watched,
    stage::{HELLO, Single, WATCHDOG},
};
use crate::{Bundle, Outcome, Packaged, observer::Line, packaged::tests::app};
use dekto_js::Output;

#[test]
fn a_packaged_app_runs_the_bundle_in_its_package() -> TestResult {
    let directory = ImageTestDirectory::new()?;
    let executable = app(
        &directory.0,
        Some(r#"{"format":1,"app":"com.example.notes"}"#),
    );
    let bundle = directory
        .0
        .join("Notes.app/Contents/Resources/dekto/package/bundle.js");
    std::fs::write(&bundle, format!("{HELLO}console.log('packaged');"))?;
    let arguments = Packaged::find(&[], Some(&executable))
        .ok_or("not packaged")?
        .arguments(None)?;
    let process =
        watched(|output| matches!(output, Output::Console { text, .. } if text == "packaged"));
    let mut single = Single::open(
        process.settings,
        Bundle::beside_assets(&arguments.bundle, None)?,
        None,
    )?;
    process.signals.recv_timeout(WATCHDOG)?;
    single.native.settle();
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(
        *process.printed.0.lock().unwrap(),
        [Line::Output("[log] packaged".into())]
    );
    Ok(())
}
