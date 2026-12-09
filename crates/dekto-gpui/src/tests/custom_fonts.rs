//! A session's app fonts on the fake text system: `register` maps each declared family's
//! weights and slants to faces GPUI resolves, each face shapes with its own advances, a
//! process registers a face once and within its byte limit, and a face GPUI refuses or
//! does not resolve is never used.
use super::support::faces::{
    self, FIRA_MONO, FaceFile, GARAMOND_ITALIC, INTER, family, font_set, mixed_and_inter,
};
use crate::fonts::{Failure, FontRegistry, Outcome, register, register_within, resolves};
use dekto_assets::fonts::{face_name, renamed};
use dekto_core::{FontStyle, FontWeight};
use gpui::{App, Font, TextSystem, px};
use std::sync::Arc;

/// Width of `m` in `font` at 1000 px: its advance in font units on the fake text system.
fn units(cx: &App, font: &Font) -> f32 {
    let text_system = cx.text_system();
    f32::from(
        text_system
            .advance(text_system.resolve_font(font), px(1000.0), 'm')
            .unwrap()
            .width,
    )
}

#[test]
fn each_slot_names_the_face_the_css_rule_picks_with_its_own_traits() {
    let set = mixed_and_inter();
    let registration = faces::app().update(|cx| register(cx, &set));
    assert!(registration.warnings.is_empty());
    let fonts = &registration.fonts;
    let mixed = family("Mixed");
    let named = |weight, style| {
        let font = fonts.font(mixed, weight, style).unwrap();
        (font.family.to_string(), font.weight, font.style)
    };
    let (inter, fira, garamond) = (
        face_name(INTER).as_str().to_owned(),
        face_name(FIRA_MONO).as_str().to_owned(),
        face_name(GARAMOND_ITALIC).as_str().to_owned(),
    );
    let regular = (
        inter.clone(),
        gpui::FontWeight(400.0),
        gpui::FontStyle::Normal,
    );
    let medium = (fira, gpui::FontWeight(500.0), gpui::FontStyle::Normal);
    let slanted = (garamond, gpui::FontWeight(400.0), gpui::FontStyle::Italic);
    assert_eq!(named(None, None), regular);
    assert_eq!(
        named(Some(FontWeight::Normal), Some(FontStyle::Normal)),
        regular
    );
    assert_eq!(named(Some(FontWeight::Medium), None), medium);
    assert_eq!(named(Some(FontWeight::Semibold), None), medium);
    assert_eq!(named(Some(FontWeight::Bold), None), medium);
    for weight in [None, Some(FontWeight::Medium), Some(FontWeight::Bold)] {
        assert_eq!(named(weight, Some(FontStyle::Italic)), slanted);
    }
    // One file in two folders is one face.
    let alone = fonts
        .font(family("Inter"), Some(FontWeight::Bold), None)
        .unwrap();
    assert_eq!(alone.family.as_ref(), inter);
    assert!(fonts.font(family("Lora"), None, None).is_none());
}

#[test]
fn registered_faces_shape_with_their_own_advances() {
    let set = mixed_and_inter();
    let cx = faces::app();
    let registration = cx.update(|cx| register(cx, &set));
    let fonts = &registration.fonts;
    let mixed = family("Mixed");
    cx.update(|cx| {
        // The fake text system learned the faces in the set's order: Inter's family comes
        // first, and Mixed's copy of Inter is the same face, so it was not added again.
        let shaped = [
            (None, None),
            (Some(FontWeight::Medium), None),
            (None, Some(FontStyle::Italic)),
        ]
        .map(|(weight, style)| units(cx, fonts.font(mixed, weight, style).unwrap()));
        let own = [0, 1, 2].map(faces::app_face_units);
        assert_eq!(shaped.map(f32::to_bits), own.map(f32::to_bits));
        assert_eq!(
            units(cx, &Font::default()).to_bits(),
            600.0_f32.to_bits(),
            "system text is unchanged"
        );
    });
}

fn text_system() -> Arc<TextSystem> {
    faces::app().update(|cx| cx.text_system().clone())
}

/// The renamed bytes a session registers for a fixture.
fn renamed_face(bytes: &[u8]) -> Vec<u8> {
    renamed(bytes, &face_name(bytes)).unwrap()
}

/// Bytes the three faces of [`mixed_and_inter`] register, each once.
fn mixed_bytes() -> usize {
    [INTER, FIRA_MONO, GARAMOND_ITALIC]
        .map(|bytes| renamed_face(bytes).len())
        .iter()
        .sum()
}

#[test]
fn a_name_registers_once_and_its_bytes_are_not_read_again() {
    let text_system = text_system();
    let name = face_name(INTER);
    let bytes = renamed_face(INTER);
    let mut registry = FontRegistry::default();
    assert_eq!(
        registry.register(&text_system, &name, &bytes, usize::MAX),
        Outcome::Registered
    );
    assert_eq!(
        registry.register(&text_system, &name, b"not a font", usize::MAX),
        Outcome::Registered
    );
    assert!(resolves(&text_system, name.as_str()));
}

#[test]
fn refused_bytes_fail_and_stay_failed() {
    let text_system = text_system();
    let name = face_name(INTER);
    let mut registry = FontRegistry::default();
    let refused = Outcome::Failed(Failure::Refused);
    assert_eq!(
        registry.register(&text_system, &name, b"not a font", usize::MAX),
        refused
    );
    let bytes = renamed_face(INTER);
    assert_eq!(
        registry.register(&text_system, &name, &bytes, usize::MAX),
        refused
    );
    assert!(!resolves(&text_system, name.as_str()));
}

#[test]
fn a_face_the_text_system_does_not_resolve_by_its_name_fails() {
    let text_system = text_system();
    // Fira's renamed bytes, registered under Inter's name: GPUI learns Fira's name only.
    let mut registry = FontRegistry::default();
    assert_eq!(
        registry.register(
            &text_system,
            &face_name(INTER),
            &renamed_face(FIRA_MONO),
            usize::MAX
        ),
        Outcome::Failed(Failure::Unresolved)
    );
    assert!(resolves(&text_system, face_name(FIRA_MONO).as_str()));
    assert!(!resolves(&text_system, face_name(INTER).as_str()));
}

#[test]
fn refused_bytes_count_toward_the_limit() {
    let text_system = text_system();
    let inter = renamed_face(INTER);
    let refused = b"not a font";
    // Room for Inter only if the refused bytes were not counted.
    let limit = refused.len() + inter.len() - 1;
    let mut registry = FontRegistry::default();
    assert_eq!(
        registry.register(&text_system, &face_name(FIRA_MONO), refused, limit),
        Outcome::Failed(Failure::Refused)
    );
    assert_eq!(
        registry.register(&text_system, &face_name(INTER), &inter, limit),
        Outcome::Failed(Failure::ProcessLimit)
    );
}

#[test]
fn a_face_counts_its_bytes_once_and_one_that_exactly_fills_the_limit_registers() {
    let set = mixed_and_inter();
    // Inter is in both families; counted twice, Garamond would not fit.
    let registration = faces::app().update(|cx| register_within(cx, &set, mixed_bytes()));
    assert!(registration.warnings.is_empty());
    assert!(
        registration
            .fonts
            .font(family("Mixed"), None, Some(FontStyle::Italic))
            .is_some_and(|font| font.family.as_ref() == face_name(GARAMOND_ITALIC).as_str())
    );
}

#[test]
fn faces_past_the_limit_warn_draw_as_system_and_register_once_room_is_found() {
    let set = mixed_and_inter();
    let cx = faces::app();
    let registration = cx.update(|cx| register_within(cx, &set, mixed_bytes() - 1));
    let warned: Vec<String> = registration
        .warnings
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(
        warned,
        [
            "Mixed/c.otf: fonts registered in this process reached 128 MiB; restart to load changed fonts"
        ]
    );
    let fonts = &registration.fonts;
    let italic = fonts.font(family("Mixed"), None, Some(FontStyle::Italic));
    assert_eq!(
        italic.map(|font| font.family.to_string()),
        Some(face_name(INTER).as_str().to_owned()),
        "with Garamond refused, italic text draws the upright face"
    );
    // A refusal is not remembered: a later session with room registers the face.
    let registration = cx.update(|cx| register_within(cx, &set, mixed_bytes()));
    assert!(registration.warnings.is_empty());
}

#[test]
fn a_family_with_no_registered_face_has_no_font_and_warnings_escape_file_names() {
    let set = font_set(&[FaceFile {
        family: "Inter",
        file: "Inter\n\u{1b}[2J.ttf",
        bytes: INTER,
    }]);
    let registration = faces::app().update(|cx| register_within(cx, &set, 0));
    let warned: Vec<String> = registration
        .warnings
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(
        warned,
        [
            "Inter/Inter\\n\\x1b[2J.ttf: fonts registered in this process reached 128 MiB; restart to load changed fonts"
        ]
    );
    for weight in [None, Some(FontWeight::Bold)] {
        for style in [None, Some(FontStyle::Italic)] {
            assert!(
                registration
                    .fonts
                    .font(family("Inter"), weight, style)
                    .is_none()
            );
        }
    }
}

#[test]
fn each_app_has_its_own_registry() {
    let set = mixed_and_inter();
    let first = faces::app();
    first.update(|cx| register(cx, &set));
    assert!(first.update(|cx| cx.has_global::<FontRegistry>()));
    let second = faces::app();
    assert!(!second.update(|cx| cx.has_global::<FontRegistry>()));
    // The second app's text system learns every face itself; were the registry shared,
    // it would skip them and none would resolve there.
    let registration = second.update(|cx| register(cx, &set));
    assert!(registration.warnings.is_empty());
    let text_system = second.update(|cx| cx.text_system().clone());
    for bytes in [INTER, FIRA_MONO, GARAMOND_ITALIC] {
        assert!(resolves(&text_system, face_name(bytes).as_str()));
    }
}

#[test]
fn failure_messages_say_why() {
    let set = font_set(&[FaceFile {
        family: "Inter",
        file: "a.ttf",
        bytes: INTER,
    }]);
    let cx = faces::app();
    // The face's name, already refused by the text system in this process.
    cx.update(|cx| {
        let text_system = cx.text_system().clone();
        cx.default_global::<FontRegistry>().register(
            &text_system,
            &face_name(INTER),
            b"not a font",
            usize::MAX,
        );
    });
    let registration = cx.update(|cx| register(cx, &set));
    assert_eq!(
        registration
            .warnings
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        ["Inter/a.ttf: the text system refused the font"]
    );
    assert_eq!(registration.warnings[0].failure, Failure::Refused);
    let cx = faces::app();
    cx.update(|cx| {
        let text_system = cx.text_system().clone();
        cx.default_global::<FontRegistry>().register(
            &text_system,
            &face_name(INTER),
            &renamed_face(FIRA_MONO),
            usize::MAX,
        );
    });
    let registration = cx.update(|cx| register(cx, &set));
    assert_eq!(
        registration
            .warnings
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        ["Inter/a.ttf: the text system does not resolve the font"]
    );
}
