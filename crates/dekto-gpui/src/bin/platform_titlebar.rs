//! Checks the wash on a standard title bar on the main thread, where `AppKit` windows live
//! and no libtest test runs; `tests/platform_titlebar.rs` starts this process and reads its
//! lines (hue-11f).
//!
//! It builds real `NSWindow`s, never orders one in, washes them through the production code
//! (`dekto_gpui::titlebar_probe`) and compares drawings: every pixel of the bar outside the
//! buttons, the title's among them, is what the wash makes of the pixel without it.
//!
//! Run with the argument `frames` it checks in a real GPUI window, never ordered in either,
//! that a page whose wash changes is drawn in the transaction the bar's change goes out with
//! (`dekto_gpui::titlebar_frames_probe`, hue-14).
//!
//! Prints `ok <check>` for each check that holds and `FAIL <check>: <detail>` for each that
//! does not, and exits with failure if any failed.

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    if std::env::args().nth(1).as_deref() == Some("frames") {
        // Ends the process itself; GPUI returns from its run loop only when that failed.
        frames::run();
        return std::process::ExitCode::FAILURE;
    }
    if checks::run() {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}

/// The wash on a title bar is macOS's; elsewhere there is nothing to check.
#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
mod checks {
    use dekto_gpui::titlebar_probe::{Frame, Look, Shot, TitlebarProbe, Wash};
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};

    /// Runs every check; whether all held.
    pub(super) fn run() -> bool {
        let Some(mtm) = MainThreadMarker::new() else {
            println!("FAIL main thread: this process must check on its main thread");
            return false;
        };
        // Never an app a person could see or bring to the front.
        NSApplication::sharedApplication(mtm)
            .setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
        let mut held = true;
        for (check, result) in [
            (
                "every step of a fade dims the whole bar with its title",
                dims(mtm),
            ),
            (
                "on a display of another gamma the wash is the same numbers",
                matches(mtm),
            ),
            (
                "the wash lies just below the buttons, for nobody to meet",
                lies(mtm),
            ),
            ("a wash given again stays the one view", again(mtm)),
            (
                "after a change of appearance the next frame dims the title again",
                turns(mtm),
            ),
            ("the wash grows with the bar", grows(mtm)),
            ("a bar without its wash is as it was", leaves(mtm)),
            (
                "a bar over the content, and a window without one, get none",
                others(mtm),
            ),
        ] {
            match result {
                Ok(()) => println!("ok {check}"),
                Err(detail) => {
                    held = false;
                    println!("FAIL {check}: {detail}");
                }
            }
        }
        held
    }

    fn expect(holds: bool, detail: impl FnOnce() -> String) -> Result<(), String> {
        if holds { Ok(()) } else { Err(detail()) }
    }

    /// Whether `washed` is `plain` with `wash` over it, to within a level of rounding.
    fn dimmed(plain: &Shot, washed: &Shot, wash: Wash) -> Result<(), String> {
        expect(
            plain.rows.len() == washed.rows.len() && plain.pixels().count() > 0,
            || "the two drawings do not match in size, or are empty".to_owned(),
        )?;
        let furthest = plain
            .rows
            .iter()
            .flatten()
            .zip(washed.rows.iter().flatten())
            .filter_map(|(plain, washed)| Some(((*plain)?, (*washed)?)))
            .map(|(plain, washed)| {
                let expected = plain * (1.0 - wash.alpha) + wash.grey * 255.0 * wash.alpha;
                (plain, washed, (washed - expected).abs())
            })
            .max_by(|one, other| one.2.total_cmp(&other.2));
        let Some((plain, washed, off)) = furthest else {
            return Err("no pixel outside the buttons".to_owned());
        };
        expect(off <= 1.5, || {
            format!("{plain} became {washed}, {off} from what {wash:?} makes of it")
        })
    }

    fn washed(probe: &TitlebarProbe, shown: f32) -> (Shot, Wash) {
        probe.wash(Some(shown));
        (probe.shot(), probe.wash_of(shown))
    }

    fn dims(mtm: MainThreadMarker) -> Result<(), String> {
        for look in [Look::Light, Look::Dark] {
            let probe = TitlebarProbe::new(Frame::Standard, look, mtm);
            let plain = probe.shot();
            let first = plain.pixels().next();
            expect(
                plain
                    .pixels()
                    .any(|pixel| first.is_some_and(|first| (pixel - first).abs() > 30.0)),
                || format!("{look:?}: the bar shows no title"),
            )?;
            for shown in [0.1, 0.35, 0.8, 1.0] {
                let (shot, wash) = washed(&probe, shown);
                dimmed(&plain, &shot, wash)
                    .map_err(|detail| format!("{look:?}, {shown} of the way: {detail}"))?;
            }
        }
        Ok(())
    }

    /// The page's wash reaches a display as numbers it does not convert, so the bar's must.
    fn matches(mtm: MainThreadMarker) -> Result<(), String> {
        for look in [Look::Light, Look::Dark] {
            let probe = TitlebarProbe::new(Frame::Standard, look, mtm);
            probe.set_other_gamma();
            let plain = probe.shot();
            let (shot, wash) = washed(&probe, 1.0);
            dimmed(&plain, &shot, wash).map_err(|detail| format!("{look:?}: {detail}"))?;
        }
        Ok(())
    }

    fn lies(mtm: MainThreadMarker) -> Result<(), String> {
        let probe = TitlebarProbe::new(Frame::Standard, Look::Light, mtm);
        let hits = probe.hits();
        expect(hits.iter().flatten().count() > 0, || "no hits".to_owned())?;
        expect(!probe.wash_below_buttons(), || "before the wash".to_owned())?;
        probe.wash(Some(1.0));
        expect(probe.wash_below_buttons(), || "its place".to_owned())?;
        expect(probe.hits() == hits, || {
            "the pointer meets other views".to_owned()
        })
    }

    fn again(mtm: MainThreadMarker) -> Result<(), String> {
        let probe = TitlebarProbe::new(Frame::Standard, Look::Light, mtm);
        let before = probe.views();
        for shown in [0.2, 0.2, 1.0, 1.0] {
            probe.wash(Some(shown));
            let views = probe.views();
            expect(views == before + 1, || format!("{views} after {before}"))?;
        }
        Ok(())
    }

    fn turns(mtm: MainThreadMarker) -> Result<(), String> {
        // Once its appearance has changed, with or without a wash, `AppKit` rules the bar off
        // with a line one point high in a view above the one the buttons are in. It is a
        // black that lets the wash through, not a part of the bar the wash lies over.
        let above_line = |mut shot: Shot| {
            shot.rows
                .truncate(shot.rows.len().saturating_sub(shot.scale));
            shot
        };
        let mut probe = TitlebarProbe::new(Frame::Standard, Look::Light, mtm);
        probe.wash(Some(1.0));
        let _ = probe.shot();
        probe.set_look(Look::Dark);
        // The frame may come before `AppKit`'s own layout, as here.
        let (first, wash) = washed(&probe, 1.0);
        let (second, _) = washed(&probe, 1.0);
        probe.wash(None);
        let plain = above_line(probe.shot());
        let (first, second) = (above_line(first), above_line(second));
        dimmed(&plain, &first, wash).map_err(|detail| format!("the first frame: {detail}"))?;
        dimmed(&plain, &second, wash).map_err(|detail| format!("the second frame: {detail}"))
    }

    fn grows(mtm: MainThreadMarker) -> Result<(), String> {
        let probe = TitlebarProbe::new(Frame::Standard, Look::Light, mtm);
        probe.wash(Some(1.0));
        probe.set_width(560.0);
        let wide = probe.shot();
        probe.wash(None);
        dimmed(&probe.shot(), &wide, probe.wash_of(1.0))
    }

    fn leaves(mtm: MainThreadMarker) -> Result<(), String> {
        let probe = TitlebarProbe::new(Frame::Standard, Look::Dark, mtm);
        let (views, plain) = (probe.views(), probe.shot());
        probe.wash(Some(1.0));
        let _ = probe.shot();
        probe.wash(None);
        probe.wash(None);
        expect(probe.views() == views, || "a view is left".to_owned())?;
        expect(probe.shot().rows == plain.rows, || {
            "the drawing differs".to_owned()
        })
    }

    fn others(mtm: MainThreadMarker) -> Result<(), String> {
        for frame in [Frame::ContentBelow, Frame::Bare] {
            let probe = TitlebarProbe::new(frame, Look::Light, mtm);
            let views = probe.views();
            // Nor the view that is there before a frame's wash.
            for shown in [0.0, 1.0] {
                probe.wash(Some(shown));
                expect(views > 0 && probe.views() == views, || {
                    format!("{frame:?} got a view for {shown}")
                })?;
            }
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod frames {
    use dekto_gpui::titlebar_frames_probe::{
        Broken, FramesProbe, Given, Seen, View, run as run_app,
    };
    use gpui::AsyncApp;

    /// Runs every check; the process ends with success if all held.
    pub(super) fn run() {
        run_app(async |probe, cx| {
            let held = match probe {
                Ok(mut probe) => checks(&mut probe, cx).await,
                Err(error) => Err(error.into()),
            };
            if let Err(Failed(detail)) = &held {
                println!("FAIL {detail}");
            }
            held.is_ok()
        });
    }

    struct Failed(String);

    impl From<Broken> for Failed {
        fn from(error: Broken) -> Self {
            Self(error.to_string())
        }
    }

    fn expect(holds: bool, check: &str, detail: impl FnOnce() -> String) -> Result<(), Failed> {
        if holds {
            Ok(())
        } else {
            Err(Failed(format!("{check}: {}", detail())))
        }
    }

    /// Whether one frame was drawn, in the transaction in which the bar was given what the
    /// page has, by a view that was there and had drawn itself before.
    fn together(seen: &Seen) -> bool {
        let (joined, apart): (Vec<&Given>, Vec<&Given>) =
            seen.given.iter().partition(|given| given.joined);
        seen.frames == 1
            && matches!(
                joined.as_slice(),
                [Given { strength, before: View::Drawn, .. }] if (strength - seen.page).abs() < 1e-5
            )
            && apart.iter().all(|given| given.strength == 0.0)
    }

    async fn checks(probe: &mut FramesProbe, cx: &mut AsyncApp) -> Result<(), Failed> {
        let check = "a window at rest draws nothing, and its frames are not in the transaction";
        probe.display(cx)?;
        probe.seen(cx).await?;
        probe.display(cx)?;
        let seen = probe.seen_soon(cx).await?;
        let rest = probe.at_rest(cx)?;
        expect(
            rest == (false, false)
                && seen.frames == 0
                && seen.given.is_empty()
                && seen.view == View::Absent,
            check,
            || format!("visible and joined {rest:?}, {seen:?}"),
        )?;
        println!("ok {check}");

        let check = "a wash that comes and goes at one stroke has its frame in the transaction";
        probe.reduce_motion(true, cx);
        probe.mount_sheet(cx)?;
        let seen = probe.seen(cx).await?;
        expect(together(&seen) && seen.page > 0.0, check, || {
            format!("opened: {seen:?}")
        })?;
        let full = seen.page;
        probe.set_open(false, cx)?;
        let seen = probe.seen(cx).await?;
        expect(together(&seen) && seen.page == 0.0, check, || {
            format!("closed: {seen:?}")
        })?;
        println!("ok {check}");

        let check = "the view of a wash that ended goes with no frame, and nothing asks for more";
        let waited = probe.update(cx)?;
        let after = probe.seen_soon(cx).await?;
        expect(
            seen.view == View::Absent && (waited, after.frames, after.given.len()) == (0, 0, 0),
            check,
            || format!("{seen:?}, then {waited} waited, {after:?}"),
        )?;
        println!("ok {check}");

        let check = "each update of a fade draws one frame, in the transaction";
        let mut between = 0;
        // On a machine too busy to draw during one fade, another one may do.
        for _ in 0..10 {
            probe.reduce_motion(false, cx);
            probe.set_open(true, cx)?;
            // The first frame of a fade shows no wash yet, so nothing asked for it.
            probe.display(cx)?;
            probe.seen(cx).await?;
            while probe.fades(cx)? {
                probe.update(cx)?;
                let seen = probe.seen(cx).await?;
                expect(together(&seen), check, || format!("{seen:?}"))?;
                between += u32::from(seen.page < full);
            }
            probe.reduce_motion(true, cx);
            probe.set_open(false, cx)?;
            probe.seen(cx).await?;
            if between > 0 {
                break;
            }
        }
        expect(between > 0, check, || "no frame of a fade".to_owned())?;
        println!("ok {check}");

        let check = "the notice of a stopped app has its frame in the transaction";
        probe.stop(cx)?;
        let seen = probe.seen(cx).await?;
        expect(together(&seen) && seen.page > 0.0, check, || {
            format!("{seen:?}")
        })?;
        println!("ok {check}");
        Ok(())
    }
}
