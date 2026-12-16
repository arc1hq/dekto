//! Random trees of Views, lists, splits, scrollers, tables and leaves whose nodes come, go,
//! hide, change windows and change what they are, against renderers that mount what is left
//! of them at once.
use super::*;
use crate::retained::DerivedNode;

/// The window roots, and the IDs the tree starts with.
const ROOTS: [u64; 2] = [0, WINDOW];
const FIRST_NODE: u64 = 65_536;
/// Each panic that a test of `changes` reduces from a window move, a scroller that becomes a
/// list or a split that leaves one was reached by several of these.
const SEEDS: std::ops::Range<u64> = 0..40;
/// The seeds of the first ten thousand that found more: a scroller that becomes a windowed
/// list below what arrives from another window (193, 668, 1827), a View that becomes a list
/// above what leaves for one (3135, 3165) and an offset judged by an estimate (2286).
const FOUND: [u64; 6] = [193, 668, 1827, 2286, 3135, 3165];
/// The seeds of `Wide` that found more: a View in a measured row that becomes a list (228)
/// and a list that goes to its start while its measured row shrinks (6602).
const FOUND_WIDE: [u64; 2] = [228, 6602];
const STEPS: u32 = 80;

/// The changes a run draws from. Those of `Wide` came later, and would give every seed
/// above another meaning.
#[derive(Clone, Copy, PartialEq)]
enum Reach {
    Narrow,
    /// Lists and scrollers of either axis, windowed lists whose first row is a header that
    /// sticks, and children that come before others.
    Wide,
}

/// What a node is in the batch under construction. Only a View holds nodes the test moves,
/// apart from text in text: a table keeps the header and the rows it is created with.
#[derive(Clone, Copy, PartialEq)]
enum Content {
    View(Use),
    Text,
    Input,
    Stepper,
    Table,
}

/// What a View does with its children.
#[derive(Clone, Copy, PartialEq)]
enum Use {
    Plain,
    List,
    Windowed,
    Split,
    Scroller,
}

/// The tree a bundle has built, and the batch it is building on it.
struct Scene {
    reach: Reach,
    tree: Tree,
    next: u64,
    contents: BTreeMap<u64, Content>,
    parents: BTreeMap<u64, u64>,
    /// The revision and count each windowed list last declared, zero before the first.
    rows: BTreeMap<u64, (u64, u32)>,
    /// The nodes whose children the batch changes.
    parted: BTreeSet<u64>,
    /// The panes the batch has a command for, which takes one for each.
    commanded: BTreeSet<u64>,
    ops: Vec<Op>,
}

impl Scene {
    fn new(reach: Reach) -> Self {
        let mut scene = Self {
            reach,
            tree: rooted_tree(),
            next: FIRST_NODE,
            contents: BTreeMap::new(),
            parents: BTreeMap::new(),
            rows: BTreeMap::new(),
            parted: BTreeSet::new(),
            commanded: BTreeSet::new(),
            ops: vec![open_window()],
        };
        for _ in 0..3 {
            let outer = scene.create(Content::View(Use::Plain));
            scene.attach(ROOTS[0], outer);
            for _ in 0..3 {
                let inner = scene.create(Content::View(Use::Plain));
                scene.attach(outer, inner);
            }
        }
        scene
    }

    fn create(&mut self, content: Content) -> u64 {
        let node = self.next;
        self.next += TABLE_NODES;
        let props = styled(Style {
            width: Some(Length::Percent(number(80.0))),
            height: Some(points(45.0)),
            // A percentage is nothing in a row measured along its width, and a list does not
            // look again at a measured row of no extent.
            min_width: (self.reach == Reach::Wide).then_some(points(20.0)),
            shrink: Some(number(0.0)),
            ..Style::default()
        });
        match content {
            // Every View is a pane, so that a command can give it a size in any split.
            Content::View(_) => self.ops.push(view(
                node,
                Props {
                    view: pane().into(),
                    ..props
                },
            )),
            Content::Table => self.ops.extend(table(node)),
            Content::Input => self.ops.push(input(node, props)),
            Content::Stepper => self.ops.push(stepper(node, props)),
            Content::Text => self.ops.extend([
                text(node, Props::default()),
                raw(node + 1, "text"),
                append(node, node + 1),
            ]),
        }
        self.contents.insert(node, content);
        node
    }

    fn attach(&mut self, parent: u64, node: u64) {
        let mut siblings = self.parents.iter().filter(|&(_, &other)| other == parent);
        let before = siblings.next().map(|(&sibling, _)| id(sibling));
        self.ops.push(match before {
            Some(before) if self.reach == Reach::Wide && node.is_multiple_of(2) => Op::Insert {
                parent: id(parent),
                child: id(node),
                before,
            },
            _ => append(parent, node),
        });
        self.parents.insert(node, parent);
        self.parted.insert(parent);
    }

    fn detach(&mut self, node: u64) {
        if let Some(parent) = self.parents.remove(&node) {
            self.parted.insert(parent);
            self.ops.push(fixtures::remove(parent, node));
        }
    }

    fn below(&self, node: u64, ancestor: u64) -> bool {
        std::iter::successors(Some(node), |node| self.parents.get(node).copied())
            .any(|node| node == ancestor)
    }

    /// Attaches detached `node` to a window root or a node that may hold it, mostly one
    /// that is no root.
    fn place(&mut self, random: &mut Random, node: u64) {
        let parents: Vec<u64> = self
            .contents
            .iter()
            .filter(|&(&parent, &content)| {
                let holds = match content {
                    Content::View(_) => true,
                    Content::Text => self.contents[&node] == Content::Text,
                    Content::Input | Content::Stepper | Content::Table => false,
                };
                holds && !self.below(parent, node)
            })
            .map(|(&parent, _)| parent)
            .collect();
        let parent = if parents.is_empty() || random.below(5) == 0 {
            pick(random, &ROOTS)
        } else {
            pick(random, &parents)
        };
        self.attach(parent, node);
    }

    fn destroy(&mut self, node: u64) {
        self.detach(node);
        self.ops.push(Op::Destroy { id: id(node) });
        let gone: Vec<u64> = self
            .contents
            .keys()
            .copied()
            .filter(|&other| self.below(other, node))
            .collect();
        for node in gone {
            self.contents.remove(&node);
            self.rows.remove(&node);
            self.parents.remove(&node);
        }
    }

    /// Makes View `node` a list of some kind, a split, a scroller or a plain View, and
    /// starts its scrolling again.
    fn change(&mut self, random: &mut Random, node: u64) {
        let used = [
            Use::Plain,
            Use::List,
            Use::List,
            Use::Windowed,
            Use::Windowed,
            Use::Split,
            Use::Split,
            Use::Scroller,
        ];
        let used = pick(random, &used);
        let (measured, sticks) = (random.below(3) == 0, random.below(2) == 0);
        self.contents.insert(node, Content::View(used));
        if used == Use::Windowed {
            self.rows.entry(node).or_insert((0, 0));
        } else {
            self.rows.remove(&node);
        }
        let mut config = windowed(measured);
        config.windowed = used == Use::Windowed;
        config.stick_to_end = sticks;
        let mut axes = Scroll::Vertical;
        if self.reach == Reach::Wide {
            if random.below(3) == 0 {
                config.axis = ListAxis::Horizontal;
                axes = Scroll::Horizontal;
            }
            if config.windowed && random.below(2) == 0 {
                let header = ListRowMetadata::new(0, ListRowKind::Header, true);
                config.row_metadata =
                    ListMetadata::new(&[header.expect("a header")]).expect("one entry");
            }
        }
        self.ops.push(keep(
            node,
            match used {
                Use::Plain => Kept::Plain,
                Use::List | Use::Windowed => Kept::List(config),
                Use::Split => Kept::Split,
                Use::Scroller => Kept::Scroller(axes),
            },
        ));
    }

    fn step(&mut self, random: &mut Random) {
        let nodes: Vec<u64> = self.contents.keys().copied().collect();
        if nodes.len() < 8 {
            let node = self.create(Content::View(Use::Plain));
            return self.place(random, node);
        }
        let node = pick(random, &nodes);
        match random.below(17) {
            0 if nodes.len() < 30 => {
                let content = [
                    Content::View(Use::Plain),
                    Content::View(Use::Plain),
                    Content::View(Use::Plain),
                    Content::Text,
                    Content::Input,
                    Content::Stepper,
                    Content::Table,
                ];
                let node = self.create(pick(random, &content));
                self.place(random, node);
            }
            1..=2 => self.detach(node),
            3..=6 => {
                self.detach(node);
                self.place(random, node);
            }
            7 => self.destroy(node),
            8..=10 => self.ops.push(hide(node, random.below(3) != 0)),
            11 => self.collapse(random, node),
            _ if matches!(self.contents[&node], Content::View(_)) => self.change(random, node),
            _ => {}
        }
    }

    /// Collapses or restores View `node`, which shows only in a split.
    fn collapse(&mut self, random: &mut Random, node: u64) {
        if matches!(self.contents[&node], Content::View(_)) && self.commanded.insert(node) {
            let collapsed = Some(random.below(3) != 0);
            self.ops.push(command(node, None, collapsed));
        }
    }

    /// Asks one node that scrolls to go somewhere, with a travel if it may have one.
    fn request(&mut self, random: &mut Random) {
        let nodes: Vec<u64> = self.contents.keys().copied().collect();
        if nodes.is_empty() {
            return;
        }
        let node = pick(random, &nodes);
        let Content::View(used) = self.contents[&node] else {
            return;
        };
        let animated = match used {
            Use::Plain | Use::Split => return,
            Use::List | Use::Windowed => false,
            Use::Scroller => random.below(2) == 0,
        };
        self.ops.push(scroll(node, ScrollTarget::End, animated));
    }

    /// A batch of up to five steps, sometimes of none.
    fn batch(&mut self, random: &mut Random) -> Vec<Op> {
        for _ in 0..random.below(6) {
            self.step(random);
        }
        self.declare_rows();
        self.request(random);
        self.commanded.clear();
        let ops = std::mem::take(&mut self.ops);
        self.tree
            .apply(batch(ops.clone()))
            .unwrap_or_else(|error| panic!("{error}: {ops:?}"));
        ops
    }

    /// Declares the rows of each windowed list that is new or whose children change: all of
    /// them mounted, and two more that are not.
    fn declare_rows(&mut self) {
        let parted = std::mem::take(&mut self.parted);
        for (&list, (revision, count)) in &mut self.rows {
            if *revision > 0 && !parted.contains(&list) {
                continue;
            }
            let children = self.parents.values().filter(|&&parent| parent == list);
            let mounted = u32::try_from(children.count()).expect("few rows");
            *revision += 1;
            let replaced = std::mem::replace(count, mounted + 2);
            self.ops
                .push(rows(list, *revision, mounted, replaced, *count));
        }
    }

    /// Every scroller and list, at the start again.
    fn rewind(&self) -> Vec<Op> {
        let start = ScrollTarget::Offset(ScrollOffset::new(0.0).expect("the start"));
        self.tree
            .nodes()
            .filter(|node| {
                crate::retained::props(*node)
                    .is_some_and(|props| props.list.is_some() || props.scroll != Scroll::None)
            })
            .map(|node| scroll(node.id().get(), start, false))
            .chain(self.panes())
            .collect()
    }

    /// Gives every pane one size, and the collapsed state it has: a pane keeps the size
    /// its last split gave it, which a tree mounted at once cannot know.
    fn panes(&self) -> impl Iterator<Item = Op> {
        self.tree.nodes().filter_map(|node| {
            crate::retained::props(node)?.split_pane?;
            let state = self.tree.pane_state(node.id()).expect("a declared pane");
            Some(command(
                node.id().get(),
                Some(number(20.0)),
                Some(state.collapsed),
            ))
        })
    }

    /// One batch that builds the tree as it is now.
    fn mount(&self) -> Vec<Op> {
        let mut nodes: Vec<_> = self.tree.nodes().collect();
        nodes.sort_by_key(|node| node.id());
        let mut ops = vec![open_window()];
        for node in &nodes {
            if let NodeKind::Element(kind) = node.kind() {
                ops.push(Op::Create {
                    id: node.id(),
                    kind: kind.clone(),
                });
            }
        }
        for node in &nodes {
            let children = node.children().map(|child| child.id().get());
            ops.extend(children.map(|child| append(node.id().get(), child)));
        }
        for (&list, &(_, count)) in &self.rows {
            ops.push(rows(list, 1, count - 2, 0, count));
        }
        ops.extend(self.panes());
        ops
    }
}

fn pick<T: Copy>(random: &mut Random, items: &[T]) -> T {
    items[random.below(u32::try_from(items.len()).expect("few items")) as usize]
}

/// `ops` in as few words as tell them apart.
fn brief(ops: &[Op]) -> String {
    let words = ops.iter().map(|op| match op {
        Op::Create { id, kind } => {
            let kind = match kind {
                Kind::View(props) if props.table.is_some() => "table",
                Kind::View(_) => "view",
                Kind::TextInput(_) => "input",
                Kind::Stepper(_) => "stepper",
                _ => "text",
            };
            format!("{kind} {}", id.get())
        }
        Op::Append { parent, child } => format!("{} into {}", child.get(), parent.get()),
        Op::Remove { parent, child } => format!("{} out of {}", child.get(), parent.get()),
        Op::Destroy { id } => format!("destroy {}", id.get()),
        Op::ListRows(rows) => format!("{} rows of {}", rows.count(), rows.id().get()),
        Op::SetSplitPane(pane) => format!("{} collapsed {:?}", pane.id().get(), pane.collapsed()),
        Op::ScrollList(request) => format!("{} scrolls to {:?}", request.id.get(), request.target),
        Op::Patch { id, props } => {
            let kind = match props.list.as_deref() {
                Some(Patch::Set(config)) => match (config.windowed, config.extent) {
                    (false, ListExtent::Fixed(_)) => "list",
                    (false, ListExtent::Estimated(_)) => "measured",
                    (true, ListExtent::Fixed(_)) => "windowed",
                    (true, ListExtent::Estimated(_)) => "measured windowed",
                },
                Some(_) if props.scroll != Patch::Reset => "scroller",
                Some(_) if props.view.split != Patch::Reset => "split",
                Some(_) => "view",
                None if props.hidden == Patch::Set(true) => "hide",
                None => "show",
            };
            format!("{} {kind}", id.get())
        }
        _ => "other".into(),
    });
    words.collect::<Vec<_>>().join(", ")
}

/// Whether the box of `node` depends on more than the tree: it is in a split that holds a
/// leaf. A pane keeps the size its last split gave it, and a command resets it only for a
/// View.
fn sized_by_history(node: NodeRef<'_>) -> bool {
    std::iter::successors(node.parent(), |node| node.parent()).any(|node| {
        crate::retained::props(node).is_some_and(|props| props.split.is_some())
            && node.children().any(|pane| {
                crate::retained::props(pane).is_none_or(|props| props.split_pane.is_none())
            })
    })
}

/// What a window derives for each attached node of the tree and where it painted it; nothing
/// for a node [`sized_by_history`], as a list's box decides the rows it derives too.
type Drawn = BTreeMap<u64, Option<(Option<DerivedNode>, Option<Bounds<gpui::Pixels>>)>>;

/// What both windows derive and draw once their measured rows have settled.
fn drawn(main: &mut TestWindow, tree: &Tree) -> [Drawn; 2] {
    let mut beside = main.beside(WINDOW);
    [main, &mut beside].map(|window| {
        settle(&mut window.cx);
        let derived = window.read(|surface| surface.renderer.derived());
        let mut derived: BTreeMap<_, _> = derived.into_iter().map(|node| (node.id, node)).collect();
        // Either window may hold a detached node, which was mounted in one of them once.
        tree.nodes()
            .filter(|node| {
                std::iter::successors(Some(*node), |node| node.parent())
                    .any(|node| matches!(node.kind(), NodeKind::Root))
            })
            .map(|node| {
                let id = node.id().get();
                let drawn = (derived.remove(&node.id()), window.painted(id));
                (id, (!sized_by_history(node)).then_some(drawn))
            })
            .collect()
    })
}

/// One seed's run. A failure names the seed, the step and the batch it happened in.
fn run(seed: u64, reach: Reach) {
    let mut random = Random(0x6c73_7431 + seed);
    let mut scene = Scene::new(reach);
    let first = scene.batch(&mut random);
    let mut main = TestWindow::committed(first).expect("accepted");
    for step in 0..STEPS {
        let ops = scene.batch(&mut random);
        let shown = format!("seed {seed}, step {step}: {}", brief(&ops));
        // A panic inside the renderer does not say which batch it was.
        let attempt = std::panic::AssertUnwindSafe(|| main.commit(ops));
        match std::panic::catch_unwind(attempt) {
            Ok(outcome) => outcome.expect(&shown),
            Err(panic) => {
                eprintln!("{shown}");
                std::panic::resume_unwind(panic);
            }
        }
        for window in [&mut main.beside(WINDOW), &mut main] {
            assert_linked(window, &shown);
            if random.below(3) == 0 {
                window.wheel(point(px(40.0), px(40.0)), -30.0);
            }
        }
        if step % 8 == 7 {
            main.commit(scene.rewind()).expect("accepted");
            let mut fresh = TestWindow::committed(scene.mount()).expect("accepted");
            // A list that stays at its end opens there.
            fresh.commit(scene.rewind()).expect("accepted");
            let expected = drawn(&mut fresh, &scene.tree);
            let drawn = drawn(&mut main, &scene.tree);
            for (window, expected) in drawn.iter().zip(&expected) {
                for (node, drawn) in window {
                    let expected = &expected[node];
                    assert!(
                        drawn == expected,
                        "{node} is {drawn:?}, not {expected:?}, after {shown}"
                    );
                }
            }
        }
    }
}

#[test]
fn random_commits_leave_what_a_fresh_mount_builds() {
    for seed in SEEDS.chain(FOUND) {
        run(seed, Reach::Narrow);
    }
    for seed in SEEDS.chain(FOUND_WIDE) {
        run(seed, Reach::Wide);
    }
}
