//! HUE-1 end to end: the window turns dark while JS is blocked, and an open sheet, popover,
//! menu and Picker are drawn in their Dark colours in that frame, with no batch from JS.
use super::{TestResult, stage::Stage, test_app};
use crate::Outcome;
use dekto_core::{
    AccessibilityRole, AccessibilityText, Color, ColorScheme, ColorValue, Kind, NodeId, NodeKind,
    Tree,
};

/// What `blocked_flip.js` shows, found by the labels it gives.
struct App {
    /// The Picker's button.
    button: NodeId,
    /// The layers: the Picker's list, the popover, the menu and the sheet.
    layers: Vec<(String, NodeId)>,
    /// The line between the menu's items.
    separator: Option<NodeId>,
}

/// State only JS can change.
#[derive(Debug, PartialEq)]
struct Frozen {
    revision: u64,
    nodes: usize,
    /// The ink of the Picker's chevrons, a plain colour that JS chooses.
    chevrons: Vec<ColorValue>,
}

fn find(tree: &Tree) -> Option<App> {
    let mut button = None;
    let mut separator = None;
    let mut layers = Vec::new();
    for node in tree.nodes() {
        let NodeKind::Element(Kind::View(props)) = node.kind() else {
            continue;
        };
        let Some(accessibility) = &props.accessibility else {
            continue;
        };
        let label = accessibility.label.as_ref().map(AccessibilityText::as_str);
        match label {
            Some(label) if props.layer.is_some() => layers.push((label.to_owned(), node.id())),
            Some("Picker") => button = Some(node.id()),
            None if accessibility.role == Some(AccessibilityRole::None) => {
                separator = Some(node.id());
            }
            Some(_) | None => {}
        }
    }
    layers.sort();
    Some(App {
        button: button?,
        layers,
        separator,
    })
}

/// How many layers are open.
fn layers(tree: &Tree) -> usize {
    find(tree).map_or(0, |app| app.layers.len())
}

fn frozen(tree: &Tree) -> Frozen {
    Frozen {
        revision: tree.revision(),
        nodes: tree.nodes().count(),
        chevrons: tree
            .nodes()
            .filter_map(|node| match node.kind() {
                NodeKind::Element(Kind::View(props)) => {
                    props.chevron.as_ref().map(|chevron| chevron.color)
                }
                NodeKind::Root | NodeKind::Element(_) => None,
            })
            .collect(),
    }
}

const fn gray(level: u8, alpha: u8) -> Color {
    Color {
        r: level,
        g: level,
        b: level,
        a: alpha,
    }
}

/// The colours the latest frame drew: the Picker's button, then each layer's panel by its
/// label, then the menu's separator.
fn drawn(stage: &mut Stage, app: &App) -> Vec<(String, Option<Color>)> {
    let mut nodes = vec![("Picker button".to_owned(), app.button)];
    nodes.extend(app.layers.iter().cloned());
    nodes.extend(app.separator.map(|node| ("separator".to_owned(), node)));
    nodes
        .into_iter()
        .map(|(name, node)| (name, stage.native.painted_background(node)))
        .collect()
}

/// What [`drawn`] returns for the colours of one appearance.
fn look(
    button: Color,
    panel: Color,
    sheet: Color,
    separator: Color,
) -> Vec<(String, Option<Color>)> {
    [
        ("Picker button", button),
        ("Menu", panel),
        ("Picker", panel),
        ("Popover", panel),
        ("Sheet", sheet),
        ("separator", separator),
    ]
    .map(|(name, color)| (name.to_owned(), Some(color)))
    .into()
}

#[test]
fn open_surfaces_turn_dark_while_js_is_blocked() -> TestResult {
    let mut stage = Stage::open()?;
    let held = stage.engines.hold_next();
    let session = stage.load_app(&test_app::bundle("blocked_flip.js")?);
    stage.wait(session, "loaded");
    stage.wait_tree("a Picker", |tree| find(tree).is_some());
    // Native installs a declared menu bar at most once in a while.
    stage.native.advance_clock(1_000);
    let button = stage.native.inspect(find).flatten().ok_or("no app")?.button;
    assert!(stage.native.click_node(button));
    stage.wait_tree("the Picker's list", |tree| layers(tree) == 1);
    assert!(stage.native.choose_menu_item("Open"));
    stage.wait_tree("every layer", |tree| layers(tree) == 4);
    // The last frame of the sheet's entrance.
    stage.native.advance_clock(1_000);
    assert_eq!(stage.native.next_frame(), 1);
    let app = stage.native.inspect(find).flatten().ok_or("no app")?;
    let light = look(
        gray(0, 20),
        gray(255, 255),
        gray(255, 255),
        Color::from([198, 198, 200, 255]),
    );
    assert_eq!(drawn(&mut stage, &app), light);

    // JS asks for Dark as its last call before it stalls, so native turns the window while
    // the JS thread is held.
    let before = stage.native.inspect(frozen).ok_or("no window")?;
    assert_eq!(before.chevrons, [ColorValue::from(gray(0, 216))]);
    assert!(stage.native.choose_menu_item("Turn dark"));
    held.wait();
    stage.native.settle();
    assert_eq!(stage.native.color_scheme(), ColorScheme::Dark);
    let dark = look(gray(255, 20), gray(25, 255), gray(30, 255), gray(57, 255));
    assert_eq!(drawn(&mut stage, &app), dark);
    // The sample of the new appearance waits in front of the blocked JS.
    stage.native.advance_clock(1_000);
    assert_eq!(drawn(&mut stage, &app), dark);
    assert_eq!(stage.native.inspect(frozen).ok_or("no window")?, before);
    assert!(!held.gave_up(), "JS is still blocked");

    // JS goes on and hears of it: the chevrons are all it has to send.
    held.release();
    stage.wait_tree("a batch", |tree| tree.revision() > before.revision);
    stage.native.advance_clock(1_000);
    let after = stage.native.inspect(frozen).ok_or("no window")?;
    assert_eq!(
        after,
        Frozen {
            revision: before.revision + 1,
            nodes: before.nodes,
            chevrons: vec![gray(255, 216).into()],
        }
    );
    assert_eq!(drawn(&mut stage, &app), dark);
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}
