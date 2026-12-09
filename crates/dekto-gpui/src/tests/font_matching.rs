//! Which face of a declared family draws each weight and slant: the CSS font matching
//! rule as a pure function, against families of one to eight faces.
use crate::fonts::matching::{Traits, choose};

const fn upright(weight: u16) -> Traits {
    Traits {
        weight,
        italic: false,
    }
}

const fn italic(weight: u16) -> Traits {
    Traits {
        weight,
        italic: true,
    }
}

/// The weights `dekto_core::FontWeight` asks for.
const ASKED: [u16; 4] = [400, 500, 600, 700];

/// The face `choose` picks for every asked weight, upright then italic.
fn picks(faces: &[Traits]) -> [[Option<usize>; 4]; 2] {
    [false, true].map(|slant| {
        ASKED.map(|weight| {
            choose(
                faces,
                Traits {
                    weight,
                    italic: slant,
                },
            )
        })
    })
}

#[test]
fn an_empty_family_has_no_face() {
    assert_eq!(picks(&[]), [[None; 4]; 2]);
}

#[test]
fn one_face_draws_every_weight_and_slant() {
    assert_eq!(picks(&[upright(400)]), [[Some(0); 4]; 2]);
    assert_eq!(picks(&[italic(700)]), [[Some(0); 4]; 2]);
}

#[test]
fn an_exact_weight_wins() {
    let faces = [upright(700), upright(600), upright(500), upright(400)];
    assert_eq!(picks(&faces)[0], [Some(3), Some(2), Some(1), Some(0)]);
}

#[test]
fn normal_weights_try_heavier_up_to_500_then_lighter_then_heavier() {
    // 400 takes 450 (heavier, up to 500) before 300 (lighter) and 900.
    let faces = [upright(300), upright(450), upright(900)];
    assert_eq!(picks(&faces)[0], [Some(1), Some(1), Some(2), Some(2)]);
    // Nothing from 400 to 500: lighter ones descending, before anything above 500.
    let faces = [upright(200), upright(300), upright(600)];
    assert_eq!(picks(&faces)[0], [Some(1), Some(1), Some(2), Some(2)]);
    // Nothing lighter either: heavier ones ascending.
    let faces = [upright(800), upright(650)];
    assert_eq!(picks(&faces)[0], [Some(1), Some(1), Some(1), Some(0)]);
}

#[test]
fn weights_above_500_try_heavier_ascending_then_lighter_descending() {
    let faces = [upright(400), upright(500), upright(800), upright(900)];
    assert_eq!(picks(&faces)[0], [Some(0), Some(1), Some(2), Some(2)]);
    let faces = [upright(100), upright(400), upright(500)];
    assert_eq!(picks(&faces)[0], [Some(1), Some(2), Some(2), Some(2)]);
}

#[test]
fn weights_below_400_try_lighter_descending_then_heavier_ascending() {
    let lighter = Traits {
        weight: 300,
        italic: false,
    };
    assert_eq!(
        choose(&[upright(100), upright(200), upright(400)], lighter),
        Some(1)
    );
    assert_eq!(choose(&[upright(500), upright(400)], lighter), Some(1));
}

#[test]
fn slant_comes_before_weight_and_is_never_synthesized() {
    let faces = [upright(400), italic(700)];
    assert_eq!(
        picks(&faces),
        [[Some(0); 4], [Some(1); 4]],
        "a weight is never taken from the other slant while the wanted one has a face"
    );
    // No italic face: italic requests draw upright, and the reverse.
    let faces = [upright(400), upright(700)];
    assert_eq!(picks(&faces)[1], [Some(0), Some(0), Some(1), Some(1)]);
    let faces = [italic(400), italic(700)];
    assert_eq!(picks(&faces)[0], [Some(0), Some(0), Some(1), Some(1)]);
}

#[test]
fn every_slot_of_a_full_family_is_its_own_face() {
    let faces: Vec<Traits> = [false, true]
        .into_iter()
        .flat_map(|slant| {
            ASKED.map(|weight| Traits {
                weight,
                italic: slant,
            })
        })
        .collect();
    assert_eq!(
        picks(&faces),
        [
            [Some(0), Some(1), Some(2), Some(3)],
            [Some(4), Some(5), Some(6), Some(7)]
        ]
    );
}

#[test]
fn equal_faces_go_to_the_first() {
    assert_eq!(picks(&[upright(400), upright(400)]), [[Some(0); 4]; 2]);
}
