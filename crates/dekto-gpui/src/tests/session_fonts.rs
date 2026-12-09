//! A session's app fonts through the production process wiring (FONTS-1): a session's
//! `Fonts` are registered when it is installed, before its `ready`, and its declared
//! families draw in their faces in its main window and in every window it opens later;
//! a replacing session registers its own set, reusing the faces the process already
//! has, and is told about the faces it cannot use.
use super::{
    declared_fonts::{declared, text_style, width_in},
    fixtures::{append, raw, styled, text},
    id,
    session_support::{Call, Shared, Stage},
    support::{
        Events, TestWindow,
        faces::{FIRA_MONO, FaceFile, GARAMOND_ITALIC, INTER, app_face, font_set, mixed_and_inter},
    },
    windows::{SECOND, spec},
};
use crate::fonts::{Failure, FontRegistry, Outcome};
use dekto_core::{FontWeight, Op};
use std::rc::Rc;

/// `mixed_and_inter` registers Inter first (family "Inter", byte order), then Fira Mono,
/// then EB Garamond italic; Mixed's copy of Inter is the same face.
const INTER_FACE: gpui::FontId = app_face(0);
const FIRA_FACE: gpui::FontId = app_face(1);

/// Paragraph `node` under `parent`, holding `content` in `family` at `weight`.
fn paragraph(
    parent: u64,
    node: u64,
    family: &str,
    weight: Option<FontWeight>,
    content: &str,
) -> Vec<Op> {
    vec![
        text(
            node,
            styled(text_style(Some(declared(family)), weight, None)),
        ),
        raw(node + 1, content),
        append(node, node + 1),
        append(parent, node),
    ]
}

/// The width of the line `node` painted in `window`, after a frame.
fn painted_width(window: &mut TestWindow, node: u64) -> f32 {
    window.draw();
    let lines = window
        .read(|surface| surface.renderer.painted_lines(id(node)))
        .expect("the paragraph painted");
    f32::from(lines.lines[0].unwrapped_layout.width)
}

/// The stage's running session's main window, for reading what it painted.
fn main_window(stage: &mut Stage) -> TestWindow {
    TestWindow::from_parts(stage.surface(), stage.cx.clone(), Events::default())
}

/// The calls of `session` about its fonts and its start, in order.
fn font_calls(stage: &Stage, session: u32) -> Vec<String> {
    stage
        .calls_of(session)
        .into_iter()
        .filter(|call| call.starts_with("registered") || call == "ready")
        .collect()
}

/// Has the next session to start record `ready` among its calls.
fn record_ready(shared: &Rc<Shared>, session: u32) {
    let calls = shared.clone();
    shared.on_ready.replace(Some(Box::new(move |_| {
        calls.calls.borrow_mut().push(Call {
            session,
            what: "ready".into(),
        });
    })));
}

#[::core::prelude::v1::test]
fn a_session_s_fonts_register_before_it_is_ready_and_draw_in_every_window_it_opens()
-> Result<(), Box<dyn std::error::Error>> {
    let shared = Rc::new(Shared::default());
    shared.fonts.borrow_mut().insert(1, mixed_and_inter());
    record_ready(&shared, 1);
    let mut stage = Stage::on_fake_text(shared)?;
    assert_eq!(font_calls(&stage, 1), ["registered []", "ready"]);

    let mut ops = paragraph(0, 70_000, "Inter", None, "ii");
    ops.push(Op::OpenWindow {
        root: id(SECOND),
        window: spec(),
    });
    ops.extend(paragraph(
        SECOND,
        70_002,
        "Mixed",
        Some(FontWeight::Medium),
        "ii",
    ));
    stage.commit(ops);

    let mut main = main_window(&mut stage);
    assert!((painted_width(&mut main, 70_000) - width_in(INTER_FACE, "ii")).abs() < 0.01);
    // The window the session opened later draws the session's families too.
    let mut beside = main.beside(SECOND);
    assert!((painted_width(&mut beside, 70_002) - width_in(FIRA_FACE, "ii")).abs() < 0.01);
    Ok(())
}

#[::core::prelude::v1::test]
fn a_replacing_session_registers_its_own_fonts_and_reuses_the_faces_registered_before()
-> Result<(), Box<dyn std::error::Error>> {
    let shared = Rc::new(Shared::default());
    shared.fonts.borrow_mut().insert(
        1,
        font_set(&[FaceFile {
            family: "Body",
            file: "Inter-Regular.ttf",
            bytes: INTER,
        }]),
    );
    let mut stage = Stage::on_fake_text(shared.clone())?;
    // Session 2 names Inter again, under another family, and brings a face the process
    // does not have yet.
    shared.fonts.borrow_mut().insert(
        2,
        font_set(&[
            FaceFile {
                family: "Sans",
                file: "Inter-Regular.ttf",
                bytes: INTER,
            },
            FaceFile {
                family: "Serif",
                file: "EBGaramond12-Italic.otf",
                bytes: GARAMOND_ITALIC,
            },
        ]),
    );
    record_ready(&shared, 2);
    assert_eq!(stage.replace(), 2);
    assert_eq!(font_calls(&stage, 2), ["registered []", "ready"]);

    let mut ops = paragraph(0, 70_000, "Sans", None, "ii");
    ops.extend(paragraph(0, 70_002, "Serif", None, "ii"));
    stage.commit(ops);
    let mut main = main_window(&mut stage);
    assert!((painted_width(&mut main, 70_000) - width_in(INTER_FACE, "ii")).abs() < 0.01);
    // Garamond is the second face the text system learned: Inter was not added again.
    let garamond = app_face(1);
    assert!((painted_width(&mut main, 70_002) - width_in(garamond, "ii")).abs() < 0.01);
    Ok(())
}

#[::core::prelude::v1::test]
fn a_replacing_session_is_told_each_face_it_cannot_use() -> Result<(), Box<dyn std::error::Error>> {
    let shared = Rc::new(Shared::default());
    let mut stage = Stage::on_fake_text(shared.clone())?;
    // The text system refused Fira Mono's name before, so the process never uses it.
    let refused = stage.cx.cx.update(|cx| {
        let text_system = cx.text_system().clone();
        let name = dekto_assets::fonts::face_name(FIRA_MONO);
        cx.default_global::<FontRegistry>()
            .register(&text_system, &name, b"not a font", usize::MAX)
    });
    assert_eq!(refused, Outcome::Failed(Failure::Refused));
    shared.fonts.borrow_mut().insert(
        2,
        font_set(&[
            FaceFile {
                family: "Mono",
                file: "FiraMono-Medium.ttf",
                bytes: FIRA_MONO,
            },
            FaceFile {
                family: "Sans",
                file: "Inter-Regular.ttf",
                bytes: INTER,
            },
        ]),
    );
    assert_eq!(stage.replace(), 2);
    assert_eq!(
        font_calls(&stage, 2),
        [r#"registered ["Mono/FiraMono-Medium.ttf: the text system refused the font"]"#]
    );

    let mut ops = paragraph(0, 70_000, "Mono", None, "ii");
    ops.extend(paragraph(0, 70_002, "Sans", None, "ii"));
    stage.commit(ops);
    let mut main = main_window(&mut stage);
    // A family with no usable face draws as the system font; the other draws its face.
    assert!(
        (painted_width(&mut main, 70_000) - width_in(super::support::faces::SYSTEM, "ii")).abs()
            < 0.01
    );
    assert!((painted_width(&mut main, 70_002) - width_in(INTER_FACE, "ii")).abs() < 0.01);
    Ok(())
}
