//! Which face of a declared family draws a requested weight and style: the CSS font
//! matching rule (CSS Fonts 4 §5.2) over the family's own faces, with no synthesis. GPUI
//! never matches across an app's faces, because each face is its own one-face GPUI family
//! (FONTS-1); this is the only matcher that decides.

/// What matching reads from a face, or asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Traits {
    /// OS/2 `usWeightClass`, from 1 to 1000.
    pub(crate) weight: u16,
    /// Italic or oblique.
    pub(crate) italic: bool,
}

/// The lowest and highest desired weights between which CSS tries heavier faces up to
/// 500 before lighter ones.
const NORMAL_WEIGHTS: (u16, u16) = (400, 500);

/// Index of the face in `faces` that draws `wanted`; `None` only when `faces` is empty.
///
/// Style first: faces of the wanted slant if the family has any, otherwise the others, so
/// an italic request in an upright-only family stays upright and the reverse. Then weight:
/// an exact weight wins; for a desired weight from 400 to 500, heavier faces up to 500
/// ascending, then lighter ones descending, then those above 500 ascending; above 500,
/// heavier ascending then lighter descending; below 400, lighter descending then heavier
/// ascending. Two faces with the same traits go to the first. At most two passes over
/// `faces`.
pub(crate) fn choose(faces: &[Traits], wanted: Traits) -> Option<usize> {
    let slant = if faces.iter().any(|face| face.italic == wanted.italic) {
        wanted.italic
    } else {
        !wanted.italic
    };
    faces
        .iter()
        .enumerate()
        .filter(|(_, face)| face.italic == slant)
        // `min_by_key` keeps the first of equal keys.
        .min_by_key(|(_, face)| distance(wanted.weight, face.weight))
        .map(|(index, _)| index)
}

/// How far `weight` is from `desired` in CSS's preference order: a smaller key is
/// preferred. The first field ranks the band (exact, then the bands in the order the rule
/// tries them), the second orders faces inside a band.
fn distance(desired: u16, weight: u16) -> (u8, u16) {
    let (low, high) = NORMAL_WEIGHTS;
    if weight == desired {
        (0, 0)
    } else if (low..=high).contains(&desired) {
        if weight > desired && weight <= high {
            (1, weight - desired)
        } else if weight < desired {
            (2, desired - weight)
        } else {
            (3, weight - desired)
        }
    } else if desired > high {
        if weight > desired {
            (1, weight - desired)
        } else {
            (2, desired - weight)
        }
    } else if weight < desired {
        (1, desired - weight)
    } else {
        (2, weight - desired)
    }
}
