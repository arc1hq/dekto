//! App fonts on GPUI's text system (FONTS-1). A process registers each face once, by the
//! content name dekto-assets renamed it to, and keeps it only if GPUI then resolves that
//! name to the face itself. A session maps each declared family to the verified faces the
//! CSS rule picks for every weight and slant, so text only ever names a face GPUI has.

pub(crate) mod matching;

use dekto_assets::fonts::{Face, FaceName, FontSet};
use dekto_core::FamilyName;
use gpui::{App, Font, FontFeatures, Global, SharedString, TextSystem};
use matching::Traits;
use std::{borrow::Cow, collections::HashMap, fmt, sync::Arc};

/// Most bytes of app faces one process registers with GPUI, across every session it runs.
/// GPUI never unregisters a face, so registered bytes live until the process exits; past
/// this, a session's new faces draw in the system font until a restart.
pub(crate) const MAX_REGISTERED_FONT_BYTES: usize = 128 * 1024 * 1024;
/// [`MAX_REGISTERED_FONT_BYTES`] in MiB, for its warning.
const MAX_REGISTERED_FONT_MIB: usize = MAX_REGISTERED_FONT_BYTES / (1024 * 1024);

/// The weights a style can ask for: `dekto_core::FontWeight`'s four, in order.
const WEIGHTS: [u16; 4] = [400, 500, 600, 700];

/// The faces this app's text system holds, by name. One per GPUI app, as its text system
/// is, so each test app has its own. Every entry stands for bytes counted in `bytes`, so
/// the map is bounded by [`MAX_REGISTERED_FONT_BYTES`].
#[derive(Default)]
pub(crate) struct FontRegistry {
    faces: HashMap<FaceName, Outcome>,
    bytes: usize,
}

impl Global for FontRegistry {}

/// What registering one face name came to; final for the process, except that a face
/// refused by the byte limit is not remembered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// GPUI resolves the name to the face.
    Registered,
    /// It never will: GPUI refused the bytes, or does not resolve the name to them.
    Failed(Failure),
}

/// Why a face is not used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Failure {
    /// Registering it would pass the process's byte limit; it was not registered.
    ProcessLimit,
    /// The text system refused the bytes.
    Refused,
    /// The text system took the bytes but does not resolve the face's name to them, as
    /// GPUI does for a face it drops (no `m`, unreadable traits, no PostScript name).
    Unresolved,
}

/// A face of a session that is not used: its family draws the face the matcher picks
/// among the others, or the system font when none is left. Shows `<Family>/<file>` and
/// the reason, with the file name escaped as dekto-assets' own warnings escape it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{family}/{file}: {}", reason(*failure))]
pub(crate) struct FaceWarning {
    /// The family the face was declared in.
    pub(crate) family: FamilyName,
    /// The face file's name.
    pub(crate) file: EscapedName,
    /// Why it is not used.
    pub(crate) failure: Failure,
}

fn reason(failure: Failure) -> String {
    match failure {
        Failure::ProcessLimit => format!(
            "fonts registered in this process reached {MAX_REGISTERED_FONT_MIB} MiB; restart to load changed fonts"
        ),
        Failure::Refused => "the text system refused the font".to_owned(),
        Failure::Unresolved => "the text system does not resolve the font".to_owned(),
    }
}

/// A file name shown with every byte outside printable ASCII escaped, so it cannot break a
/// warning line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EscapedName(String);

impl fmt::Display for EscapedName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0.as_bytes().escape_ascii())
    }
}

/// One session's fonts: what [`register`] gives.
pub(crate) struct Registration {
    /// The families and the faces their text draws in.
    pub(crate) fonts: SessionFonts,
    /// Every face not used, in the order of the set.
    pub(crate) warnings: Vec<FaceWarning>,
}

/// Registers `set`'s faces with this app's text system, once per process for each face
/// name, and maps each declared family to its verified faces. A face is used only after
/// GPUI resolves its name to it; a name that failed before fails again without a second
/// attempt, and gets its warning again. Copies each new face's bytes once into memory that
/// lives as long as the process, as GPUI holds them, at most [`MAX_REGISTERED_FONT_BYTES`]
/// in all; call it on the main thread, before the session's text is laid out.
pub(crate) fn register(cx: &mut App, set: &FontSet) -> Registration {
    register_within(cx, set, MAX_REGISTERED_FONT_BYTES)
}

/// [`register`], with `limit` in place of [`MAX_REGISTERED_FONT_BYTES`].
pub(crate) fn register_within(cx: &mut App, set: &FontSet, limit: usize) -> Registration {
    let text_system = cx.text_system().clone();
    let registry = cx.default_global::<FontRegistry>();
    let mut warnings = Vec::new();
    let mut families = Vec::with_capacity(set.families().len());
    for family in set.families() {
        let mut verified = Vec::with_capacity(family.faces().len());
        for face in family.faces() {
            match registry.register(&text_system, face.name(), face.bytes(), limit) {
                Outcome::Registered => verified.push(VerifiedFace::of(face)),
                Outcome::Failed(failure) => warnings.push(FaceWarning {
                    family: family.name(),
                    file: EscapedName(face.file().to_owned()),
                    failure,
                }),
            }
        }
        families.push(FamilyFaces::new(family.name(), &verified));
    }
    Registration {
        fonts: SessionFonts(families.into()),
        warnings,
    }
}

impl FontRegistry {
    /// Registers `bytes` as `name` unless the name was registered or failed before, in
    /// which case `bytes` are not read. Refuses bytes that would take the registry past
    /// `limit`, without remembering the name.
    pub(crate) fn register(
        &mut self,
        text_system: &TextSystem,
        name: &FaceName,
        bytes: &[u8],
        limit: usize,
    ) -> Outcome {
        if let Some(outcome) = self.faces.get(name) {
            return *outcome;
        }
        let total = self.bytes.saturating_add(bytes.len());
        if total > limit {
            // Not recorded, so every entry stands for bytes counted in `self.bytes` and the
            // map stays bounded; the next session gets the same refusal and warning.
            return Outcome::Failed(Failure::ProcessLimit);
        }
        self.bytes = total;
        // GPUI holds the bytes until the process exits whether or not they load, so they
        // are counted either way. The borrowed form keeps GPUI on CoreText's own reader and
        // off font-kit's, which indexes collection headers without bounds checks.
        let leaked: &'static [u8] = Box::leak(bytes.into());
        let outcome = match text_system.add_fonts(vec![Cow::Borrowed(leaked)]) {
            Err(_) => Outcome::Failed(Failure::Refused),
            Ok(()) if resolves(text_system, name.as_str()) => Outcome::Registered,
            Ok(()) => Outcome::Failed(Failure::Unresolved),
        };
        self.faces.insert(name.clone(), outcome);
        outcome
    }
}

/// Whether GPUI resolves `family` to a face of that family itself. GPUI records a family
/// it could not load as a fallback, and the fallback's own entry names the fallback's
/// family, so a dropped face never passes.
pub(crate) fn resolves(text_system: &TextSystem, family: &str) -> bool {
    let id = text_system.resolve_font(&gpui::font(SharedString::from(family.to_owned())));
    text_system
        .get_font_for_id(id)
        .is_some_and(|font| font.family.as_ref() == family)
}

/// A face GPUI resolves: its traits for matching and the GPUI font that names it.
struct VerifiedFace {
    traits: Traits,
    font: Font,
}

impl VerifiedFace {
    fn of(face: &Face) -> Self {
        let traits = Traits {
            weight: face.info().weight(),
            italic: face.info().is_italic(),
        };
        // The face's own weight and slant, so GPUI's match among the one face it knows for
        // this name is exact.
        let font = Font {
            family: SharedString::from(face.name().as_str().to_owned()),
            features: FontFeatures::default(),
            fallbacks: None,
            weight: gpui::FontWeight(f32::from(traits.weight)),
            style: if traits.italic {
                gpui::FontStyle::Italic
            } else {
                gpui::FontStyle::Normal
            },
        };
        Self { traits, font }
    }
}

/// A declared family's font for each weight and slant, chosen once at registration;
/// `None` throughout when the family has no verified face.
struct FamilyFaces {
    name: FamilyName,
    /// By weight, in [`WEIGHTS`] order.
    upright: [Option<Font>; 4],
    /// By weight, in [`WEIGHTS`] order.
    italic: [Option<Font>; 4],
}

impl FamilyFaces {
    fn new(name: FamilyName, faces: &[VerifiedFace]) -> Self {
        let traits: Vec<Traits> = faces.iter().map(|face| face.traits).collect();
        let slant = |italic| {
            WEIGHTS.map(|weight| {
                let chosen = matching::choose(&traits, Traits { weight, italic })?;
                #[expect(
                    clippy::indexing_slicing,
                    reason = "choose returns an index into `traits`, which holds one entry per face"
                )]
                let face = &faces[chosen];
                Some(face.font.clone())
            })
        };
        Self {
            name,
            upright: slant(false),
            italic: slant(true),
        }
    }

    fn font(
        &self,
        weight: Option<dekto_core::FontWeight>,
        style: Option<dekto_core::FontStyle>,
    ) -> Option<&Font> {
        let [normal, medium, semibold, bold] = match style {
            None | Some(dekto_core::FontStyle::Normal) => &self.upright,
            Some(dekto_core::FontStyle::Italic) => &self.italic,
        };
        match weight {
            None | Some(dekto_core::FontWeight::Normal) => normal.as_ref(),
            Some(dekto_core::FontWeight::Medium) => medium.as_ref(),
            Some(dekto_core::FontWeight::Semibold) => semibold.as_ref(),
            Some(dekto_core::FontWeight::Bold) => bold.as_ref(),
        }
    }
}

/// One session's declared families and the face each draws for every weight and slant.
/// Cheap to clone; the empty value declares nothing.
#[derive(Clone, Default)]
pub(crate) struct SessionFonts(Arc<[FamilyFaces]>);

impl SessionFonts {
    /// Whether text built with `self` and with `other` names the same faces: one
    /// registration shared, or two that declare no family.
    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || (self.0.is_empty() && other.0.is_empty())
    }

    /// The GPUI font for text in `family` at `weight` and `style` (`None` meaning normal):
    /// the verified face the CSS rule picks, named by its face name and with its own
    /// weight and slant, never a synthesized one. `None` when the family is not declared
    /// or has no verified face; such text uses the system font.
    pub(crate) fn font(
        &self,
        family: FamilyName,
        weight: Option<dekto_core::FontWeight>,
        style: Option<dekto_core::FontStyle>,
    ) -> Option<&Font> {
        // Families come from a `FontSet`, in byte order of their names, which is
        // `FamilyName`'s order.
        let index = self
            .0
            .binary_search_by(|faces| faces.name.cmp(&family))
            .ok()?;
        #[expect(
            clippy::indexing_slicing,
            reason = "binary_search_by returns an index into the slice it searched"
        )]
        let faces = &self.0[index];
        faces.font(weight, style)
    }
}
