//! Checks app fonts on the platform's real text system, which on macOS starts only on the
//! main thread, where no libtest test runs; `tests/platform_fonts.rs` starts this process
//! and reads its lines (FONTS-1).
//!
//! It writes the font fixtures into family folders of a fresh asset root, loads them as a
//! session does (`FontSet::from_directory`, which checks and renames every face), registers
//! them with a headless window's text system, and checks that each face resolves under its
//! `DektoFace-…` name and shapes with its own advances, that a mixed family draws the face
//! the CSS rule picks, that registering never changes system or monospace text, that a
//! name GPUI does not know fails verification, and that the bullets of a secure input are
//! those of `NSSecureTextField`.
//!
//! Prints `ok <check>` for each check that holds and `FAIL <check>: <detail>` for each that
//! does not, and exits with failure if any failed.
use dekto_assets::{
    AssetRoot,
    fonts::{self, FontSet},
};
use dekto_core::{FamilyName, FontStyle, FontWeight};
use dekto_gpui::headless::{Headless, RegisteredFonts};
use gpui::{Font, SharedString, TextRun, px};
use std::{path::Path, process::ExitCode};

const INTER: &[u8] = include_bytes!("../../../../fixtures/fonts/Inter-Regular.ttf");
const FIRA_MONO: &[u8] = include_bytes!("../../../../fixtures/fonts/FiraMono-Medium.ttf");
const NOTO_HEBREW: &[u8] = include_bytes!("../../../../fixtures/fonts/NotoSansHebrew.ttf");
const GARAMOND_ITALIC: &[u8] = include_bytes!("../../../../fixtures/fonts/EBGaramond12-Italic.otf");

/// A fixture face and advances read from its own `head` and `hmtx` tables, not through
/// any text system.
struct Fixture {
    file: &'static str,
    bytes: &'static [u8],
    units_per_em: f32,
    advances: &'static [(char, f32)],
}

const INTER_FACE: Fixture = Fixture {
    file: "Inter-Regular.ttf",
    bytes: INTER,
    units_per_em: 2816.0,
    advances: &[('m', 2448.0), ('i', 668.0), ('W', 2672.0), ('0', 1760.0)],
};
/// Weight 500: every glyph one advance.
const FIRA_FACE: Fixture = Fixture {
    file: "FiraMono-Medium.ttf",
    bytes: FIRA_MONO,
    units_per_em: 1000.0,
    advances: &[('m', 600.0), ('i', 600.0), ('W', 600.0)],
};
/// Variable: drawn at its default instance.
const HEBREW_FACE: Fixture = Fixture {
    file: "NotoSansHebrew.ttf",
    bytes: NOTO_HEBREW,
    units_per_em: 1000.0,
    advances: &[
        ('m', 935.0),
        ('i', 258.0),
        ('\u{5d0}', 606.0),
        ('\u{5e9}', 703.0),
    ],
};
/// CFF outlines, italic.
const GARAMOND_FACE: Fixture = Fixture {
    file: "EBGaramond12-Italic.otf",
    bytes: GARAMOND_ITALIC,
    units_per_em: 1000.0,
    advances: &[('m', 755.0), ('i', 274.0), ('W', 976.0)],
};

/// Families of one face each, then one of three faces for the matcher.
const SINGLE: [(&str, &Fixture); 4] = [
    ("Inter", &INTER_FACE),
    ("Fira", &FIRA_FACE),
    ("Hebrew", &HEBREW_FACE),
    ("Garamond", &GARAMOND_FACE),
];
const MIXED: &str = "Mixed";
/// Inter with its own names patched to claim Apple's private system font.
const CLAIMS: &str = "Claims";

/// Text the system and monospace checks shape.
const SAMPLE: &str = "Hello, World 0123 mmm";
/// GPUI's family for monospace text, as `style::MONOSPACE_FAMILY` names it.
const MONOSPACE: &str = ".AppleSystemUIFontMonospaced";

fn main() -> ExitCode {
    let root =
        std::env::temp_dir().join(format!("dekto-gpui-platform-fonts-{}", std::process::id()));
    let mut gate = Gate::default();
    match write_fonts(&root) {
        Ok(()) => run(&root, &mut gate),
        Err(error) => gate.check("asset root", Err(error.to_string())),
    }
    // Best effort: the folder is the process's own, under the temporary directory.
    let _ = std::fs::remove_dir_all(&root);
    if gate.failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

#[derive(Default)]
struct Gate {
    failed: bool,
}

impl Gate {
    fn check(&mut self, name: &str, result: Result<(), String>) {
        match result {
            Ok(()) => println!("ok {name}"),
            Err(detail) => {
                self.failed = true;
                println!("FAIL {name}: {detail}");
            }
        }
    }
}

fn write_fonts(root: &Path) -> std::io::Result<()> {
    let fonts = root.join("fonts");
    for (family, fixture) in SINGLE {
        write(&fonts.join(family), fixture.file, fixture.bytes)?;
    }
    for fixture in [&INTER_FACE, &FIRA_FACE, &GARAMOND_FACE] {
        write(&fonts.join(MIXED), fixture.file, fixture.bytes)?;
    }
    write(
        &fonts.join(CLAIMS),
        INTER_FACE.file,
        &claiming_system_names(INTER),
    )
}

fn write(folder: &Path, file: &str, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    std::fs::write(folder.join(file), bytes)
}

fn run(root: &Path, gate: &mut Gate) {
    let set = match AssetRoot::new(root) {
        Ok(assets) => FontSet::from_directory(&assets),
        Err(error) => return gate.check("asset root", Err(error.to_string())),
    };
    let mut headless = match Headless::with_platform_text() {
        Ok(headless) => headless,
        Err(error) => return gate.check("headless window", Err(error.to_string())),
    };
    let system = Font::default();
    let monospace = gpui::font(MONOSPACE);
    let before = [
        width(&mut headless, &system, SAMPLE, 14.0),
        width(&mut headless, &monospace, SAMPLE, 14.0),
    ];
    let registered = headless.register_fonts(&set);
    gate.check(
        "every face registers",
        if registered.warnings().is_empty() && set.families().len() == SINGLE.len() + 2 {
            Ok(())
        } else {
            Err(format!(
                "{} families, {:?}",
                set.families().len(),
                registered.warnings()
            ))
        },
    );
    for (family, fixture) in SINGLE {
        let font = font(&registered, family, None, None);
        gate.check(
            &format!("{family} resolves under its face name"),
            font.as_ref()
                .filter(|font| font.family.starts_with("DektoFace-"))
                .filter(|font| headless.resolves_font(&font.family))
                .map(|_| ())
                .ok_or_else(|| format!("{font:?}")),
        );
        if let Some(font) = font {
            gate.check(
                &format!("{family} shapes with its own advances"),
                own_advances(&mut headless, &font, fixture),
            );
        }
    }
    for (weight, style, fixture) in [
        (None, None, &INTER_FACE),
        (Some(FontWeight::Semibold), None, &FIRA_FACE),
        (Some(FontWeight::Bold), None, &FIRA_FACE),
        (None, Some(FontStyle::Italic), &GARAMOND_FACE),
        (
            Some(FontWeight::Bold),
            Some(FontStyle::Italic),
            &GARAMOND_FACE,
        ),
    ] {
        let check = format!("{MIXED} {weight:?} {style:?} draws {}", fixture.file);
        match font(&registered, MIXED, weight, style) {
            Some(font) => gate.check(&check, own_advances(&mut headless, &font, fixture)),
            None => gate.check(&check, Err("no font".to_owned())),
        }
    }
    let after = [
        width(&mut headless, &system, SAMPLE, 14.0),
        width(&mut headless, &monospace, SAMPLE, 14.0),
    ];
    check_claims(gate, &registered);
    check_bullets(gate, &mut headless, &registered);
    gate.check(
        "system and monospace text are unchanged",
        if before.map(f32::to_bits) == after.map(f32::to_bits)
            && font(&registered, CLAIMS, None, None).is_some()
        {
            Ok(())
        } else {
            Err(format!("before {before:?}, after {after:?}"))
        },
    );
    gate.check(
        "a name the text system lacks fails verification",
        if headless.resolves_font("DektoFace-00000000000000000000") {
            Err("resolved".to_owned())
        } else {
            Ok(())
        },
    );
}

/// A row of `NSSecureTextField`'s bullets in the system font, in points, read from the
/// pixels of one drawn off screen at 8x (hue-5b, macOS 27.2).
struct AppKitBullets {
    size: f32,
    pitch: f32,
    diameter: f32,
}

const APPKIT_BULLETS: [AppKitBullets; 4] = [
    AppKitBullets {
        size: 11.0,
        pitch: 6.96,
        diameter: 4.81,
    },
    AppKitBullets {
        size: 13.0,
        pitch: 8.08,
        diameter: 5.65,
    },
    AppKitBullets {
        size: 17.0,
        pitch: 10.25,
        diameter: 7.35,
    },
    AppKitBullets {
        size: 24.0,
        pitch: 14.67,
        diameter: 10.06,
    },
];

/// How far a bullet may be from `AppKit`'s, in points: far less than between one character
/// and the next that a font may have for it.
const BULLET_TOLERANCE: f32 = 0.25;

/// A secure input draws the character `NSSecureTextField` picks in each kind of font, and in
/// the system font that is as wide, and as far from the next, as `AppKit`'s at every size.
fn check_bullets(gate: &mut Gate, headless: &mut Headless, registered: &RegisteredFonts) {
    let system = Font::default();
    for (name, font, expected) in [
        ("the system font", Some(system.clone()), '\u{f79a}'),
        (
            "the bold system font",
            Some(system.clone().bold()),
            '\u{f79a}',
        ),
        (
            "the italic system font",
            Some(system.clone().italic()),
            '\u{2981}',
        ),
        (
            "the monospaced system font",
            Some(gpui::font(MONOSPACE)),
            '\u{2022}',
        ),
        ("Inter", font(registered, "Inter", None, None), '\u{2022}'),
    ] {
        let bullet = font.map(|font| headless.secure_bullet(&font));
        gate.check(
            &format!("a secure input in {name} draws AppKit's character"),
            if bullet == Some(expected) {
                Ok(())
            } else {
                Err(format!("{bullet:?}, not {expected:?}"))
            },
        );
    }
    let bullet = headless.secure_bullet(&system);
    for appkit in &APPKIT_BULLETS {
        let row = String::from(bullet).repeat(8);
        let pitch = width(headless, &system, &row, appkit.size) / 8.0;
        let diameter = headless.read_window(|window| {
            let text = window.text_system();
            text.typographic_bounds(text.resolve_font(&system), px(appkit.size), bullet)
                .map(|bounds| f32::from(bounds.size.width))
        });
        let near = |measured: f32, expected: f32| (measured - expected).abs() <= BULLET_TOLERANCE;
        gate.check(
            &format!("bullets at {} pt are AppKit's", appkit.size),
            match diameter {
                Ok(diameter) if near(pitch, appkit.pitch) && near(diameter, appkit.diameter) => {
                    Ok(())
                }
                diameter => Err(format!(
                    "pitch {pitch} and diameter {diameter:?}, not {} and {}",
                    appkit.pitch, appkit.diameter
                )),
            },
        );
    }
}

/// The `Claims` face's own names claim Apple's private system font, so the system text
/// check that follows tests a face that tries to take it over; renamed, it is a face of
/// its own.
fn check_claims(gate: &mut Gate, registered: &RegisteredFonts) {
    let claims = fonts::check(&claiming_system_names(INTER));
    let claims_face = font(registered, CLAIMS, None, None);
    let inter_face = font(registered, "Inter", None, None);
    gate.check(
        "the Claims file names itself .SFNS and registers as a face of its own",
        match &claims {
            Ok(info)
                if info.family() == ".SFNS"
                    && info.postscript_name() == ".SFNS-Regular"
                    && claims_face.is_some()
                    && claims_face.as_ref().map(|font| &font.family)
                        != inter_face.as_ref().map(|font| &font.family) =>
            {
                Ok(())
            }
            other => Err(format!("{other:?}, {claims_face:?}")),
        },
    );
}

fn font(
    registered: &RegisteredFonts,
    family: &str,
    weight: Option<FontWeight>,
    style: Option<FontStyle>,
) -> Option<Font> {
    registered.font(FamilyName::new(family).ok()?, weight, style)
}

/// Each glyph alone, at a size of one unit per em, is exactly its `hmtx` advance wide, so
/// the face drew it and not a fallback.
fn own_advances(headless: &mut Headless, font: &Font, fixture: &Fixture) -> Result<(), String> {
    for &(glyph, advance) in fixture.advances {
        let shaped = width(
            headless,
            font,
            glyph.encode_utf8(&mut [0; 4]),
            fixture.units_per_em,
        );
        if (shaped - advance).abs() > 0.01 {
            return Err(format!(
                "{glyph:?} is {shaped} wide, its advance is {advance}"
            ));
        }
    }
    Ok(())
}

fn width(headless: &mut Headless, font: &Font, text: &str, size: f32) -> f32 {
    let run = TextRun {
        len: text.len(),
        font: font.clone(),
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let text = SharedString::from(text.to_owned());
    headless.read_window(|window| {
        f32::from(
            window
                .text_system()
                .layout_line(text, px(size), &[run], None)
                .width,
        )
    })
}

/// `bytes` with every UTF-16 `Inter` in its `name` table spelled `.SFNS`, the same length:
/// a face that claims the family and PostScript name `.SFNS`/`.SFNS-Regular`, as a hostile
/// file could. Returns the bytes unchanged if the table directory does not hold `name`.
fn claiming_system_names(bytes: &[u8]) -> Vec<u8> {
    let mut patched = bytes.to_vec();
    let Some((start, end)) = table(bytes, *b"name") else {
        return patched;
    };
    let from: Vec<u8> = "Inter".encode_utf16().flat_map(u16::to_be_bytes).collect();
    let to: Vec<u8> = ".SFNS".encode_utf16().flat_map(u16::to_be_bytes).collect();
    let mut at = start;
    while at + from.len() <= end {
        if patched.get(at..at + from.len()) == Some(&from[..]) {
            if let Some(span) = patched.get_mut(at..at + to.len()) {
                span.copy_from_slice(&to);
            }
            at += from.len();
        } else {
            at += 1;
        }
    }
    patched
}

/// The byte range of table `tag` in a single sfnt.
fn table(bytes: &[u8], tag: [u8; 4]) -> Option<(usize, usize)> {
    let u16_at = |at: usize| Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    let u32_at = |at: usize| {
        let value = u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?);
        usize::try_from(value).ok()
    };
    (0..usize::from(u16_at(4)?)).find_map(|index| {
        let record = 12 + 16 * index;
        if bytes.get(record..record + 4)? != tag {
            return None;
        }
        let offset = u32_at(record + 8)?;
        Some((offset, offset.checked_add(u32_at(record + 12)?)?))
    })
}
