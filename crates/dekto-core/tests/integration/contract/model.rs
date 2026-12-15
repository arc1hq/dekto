use super::*;

#[derive(Clone)]
struct ModelNode {
    kind: Option<Kind>,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
}

#[derive(Clone)]
struct Model {
    nodes: BTreeMap<NodeId, ModelNode>,
    next: u64,
}

impl Model {
    fn new() -> Self {
        Self {
            nodes: BTreeMap::from([(
                id(0),
                ModelNode {
                    kind: None,
                    parent: None,
                    children: vec![],
                },
            )]),
            next: FIRST_NODE_ID,
        }
    }

    fn choose(
        &self,
        selection: usize,
        predicate: impl Fn(NodeId, &ModelNode) -> bool,
    ) -> Option<NodeId> {
        let ids: Vec<_> = self
            .nodes
            .iter()
            .filter(|(id, node)| predicate(**id, node))
            .map(|(id, _)| *id)
            .collect();
        ids.get(selection % ids.len().max(1)).copied()
    }

    fn create(&mut self, tag: u8) -> Op {
        let node = id(self.next);
        self.next += 1;
        let kind = match tag % 3 {
            0 => Kind::View(Props::default()),
            1 => Kind::Text(Props::default()),
            _ => Kind::Raw("初".into()),
        };
        self.nodes.insert(
            node,
            ModelNode {
                kind: Some(kind.clone()),
                parent: None,
                children: vec![],
            },
        );
        Op::Create { id: node, kind }
    }

    fn action(&mut self, tag: u8, selection: usize) -> Op {
        let Some(_existing) = self.choose(selection, |id, _| id.get() >= FIRST_NODE_ID) else {
            return self.create(tag);
        };
        match tag {
            0..=2 => self.create(tag),
            3 | 4 => {
                let Some(child) = self.choose(selection, |id, node| {
                    id.get() >= FIRST_NODE_ID && node.parent.is_none()
                }) else {
                    return self.create(tag);
                };
                let mut descendants = BTreeSet::new();
                let mut stack = vec![child];
                while let Some(node) = stack.pop() {
                    descendants.insert(node);
                    stack.extend(self.nodes[&node].children.iter().copied());
                }
                let child_kind = &self.nodes[&child].kind;
                let parent = self.choose(selection / 3, |id, node| {
                    !descendants.contains(&id)
                        && matches!(
                            (&node.kind, child_kind),
                            (
                                None | Some(Kind::View(_)),
                                Some(Kind::View(_) | Kind::Text(_))
                            ) | (Some(Kind::Text(_)), Some(Kind::Text(_) | Kind::Raw(_)))
                        )
                });
                let Some(parent) = parent else {
                    return self.create(tag);
                };
                let before = if tag == 4 {
                    self.nodes[&parent].children.first().copied()
                } else {
                    None
                };
                let children = &mut self.nodes.get_mut(&parent).unwrap().children;
                if before.is_some() {
                    children.insert(0, child);
                } else {
                    children.push(child);
                }
                self.nodes.get_mut(&child).unwrap().parent = Some(parent);
                before.map_or(Op::Append { parent, child }, |before| Op::Insert {
                    parent,
                    child,
                    before,
                })
            }
            5 => self.remove_action(selection, tag),
            6 => {
                let Some(node) = self.choose(selection, |id, node| {
                    id.get() >= FIRST_NODE_ID && node.parent.is_none()
                }) else {
                    return self.create(tag);
                };
                let mut stack = vec![node];
                while let Some(node) = stack.pop() {
                    stack.extend(self.nodes.remove(&node).unwrap().children);
                }
                Op::Destroy { id: node }
            }
            7 => self.text_action(selection, tag),
            _ => self.patch_action(selection, tag),
        }
    }

    fn patch_action(&mut self, selection: usize, tag: u8) -> Op {
        let Some(node) = self.choose(selection, |_, node| {
            matches!(node.kind, Some(Kind::View(_) | Kind::Text(_)))
        }) else {
            return self.create(tag);
        };
        let press = tag == 8;
        // Overlays are boxed only when set; patching them must roll back too.
        let overlay = Overlay::new(Style {
            opacity: Some(Opacity::new(0.5).unwrap()),
            ..Style::default()
        });
        if let Some(Kind::View(parent) | Kind::Text(parent)) =
            &mut self.nodes.get_mut(&node).unwrap().kind
        {
            parent.press = press;
            parent.hidden = press;
            parent.hover_style = if press {
                overlay.clone()
            } else {
                Overlay::default()
            };
        }
        Op::Patch {
            id: node,
            props: PropsPatch {
                hover_style: if press {
                    Patch::Set(overlay)
                } else {
                    Patch::Reset
                },
                hidden: Patch::Set(press),
                press: if press {
                    Patch::Set(true)
                } else {
                    Patch::Reset
                },
                ..PropsPatch::default()
            },
        }
    }

    fn remove_action(&mut self, selection: usize, tag: u8) -> Op {
        let Some(parent) = self.choose(selection / 3, |_, node| !node.children.is_empty()) else {
            return self.create(tag);
        };
        let children = &self.nodes[&parent].children;
        let position = match selection % 3 {
            0 => 0,
            1 => children.len() / 2,
            _ => children.len() - 1,
        };
        let child = children[position];
        self.nodes
            .get_mut(&parent)
            .unwrap()
            .children
            .retain(|id| *id != child);
        self.nodes.get_mut(&child).unwrap().parent = None;
        Op::Remove { parent, child }
    }

    fn text_action(&mut self, selection: usize, tag: u8) -> Op {
        let Some(node) = self.choose(selection, |_, node| matches!(node.kind, Some(Kind::Raw(_))))
        else {
            return self.create(tag);
        };
        let Some(Kind::Raw(held)) = &mut self.nodes.get_mut(&node).unwrap().kind else {
            unreachable!()
        };
        // Short texts, so that appends and replacements of one node often meet in a batch
        // and sometimes end where it began.
        match selection % 5 {
            0 => {
                *held = "初".into();
                Op::Text {
                    id: node,
                    text: held.clone(),
                }
            }
            1 => {
                *held = format!("updated {selection}");
                Op::Text {
                    id: node,
                    text: held.clone(),
                }
            }
            kind => {
                let text = ["", "é", " 😀"][kind - 2];
                held.push_str(text);
                Op::AppendText {
                    id: node,
                    text: text.into(),
                }
            }
        }
    }

    fn snapshot(&self) -> Value {
        json!(
            self.nodes
                .iter()
                .map(|(id, node)| {
                    json!({
                        "id": id,
                        "kind": node.kind,
                        "parent": node.parent,
                        "children": node.children,
                    })
                })
                .collect::<Vec<_>>()
        )
    }
}
proptest! {
    #![proptest_config(ProptestConfig {
        rng_seed: proptest::test_runner::RngSeed::Fixed(0x0074_616e_7379),
        failure_persistence: Some(Box::new(
            proptest::test_runner::FileFailurePersistence::Direct(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/integration/contract.proptest-regressions"
            ))
        )),
        ..ProptestConfig::default()
    })]

    #[test]
    fn model_transactions(
        width in 200usize..401,
        steps in prop::collection::vec(
            (
                prop::collection::vec((0u8..10, 0usize..100), 1..8),
                0u8..5
            ),
            1..80
        )
    ) {
        run_model(width, steps)?;
    }
}

type ModelSteps = Vec<(Vec<(u8, usize)>, u8)>;

fn run_model(width: usize, steps: ModelSteps) -> Result<(), TestCaseError> {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    let mut model = Model::new();
    let mut mirror = Mirror::new(&tree);
    let mut setup = Vec::new();
    for _ in 0..width {
        let create = model.create(0);
        let Op::Create { id: child, .. } = &create else {
            unreachable!()
        };
        let child = *child;
        model.nodes.get_mut(&id(0)).unwrap().children.push(child);
        model.nodes.get_mut(&child).unwrap().parent = Some(id(0));
        setup.push(create);
        setup.push(Op::Append {
            parent: id(0),
            child,
        });
    }
    let changes = tree.apply(batch(setup)).unwrap();
    mirror.update(&tree, &changes);
    mirror.assert_matches(&tree);
    let mut retired = BTreeSet::new();
    for (actions, invalid) in steps {
        let before = tree.clone();
        let mut next = model.clone();
        let mut ops: Vec<_> = actions
            .into_iter()
            .map(|(tag, selection)| next.action(tag, selection))
            .collect();
        if invalid == 1 {
            for offset in 0..257 {
                let node = id(next.next + offset);
                ops.push(Op::Create {
                    id: node,
                    kind: Kind::View(Props::default()),
                });
                ops.push(Op::Append {
                    parent: if offset == 0 {
                        id(0)
                    } else {
                        id(next.next + offset - 1)
                    },
                    child: node,
                });
            }
        }
        if invalid == 0 {
            ops.push(Op::Destroy { id: id(MAX_ID) });
        }
        let result = tree.apply(batch(ops));
        if invalid <= 1 {
            prop_assert!(result.is_err());
            prop_assert_eq!(&tree, &before);
        } else {
            mirror.update(&tree, &result.unwrap());
            for node in FIRST_NODE_ID..next.next {
                if !next.nodes.contains_key(&id(node)) {
                    retired.insert(id(node));
                }
            }
            model = next;
        }
        mirror.assert_matches(&tree);
        prop_assert_eq!(snapshot(&tree), model.snapshot());
        for node in &retired {
            prop_assert!(tree.get(*node).is_none());
        }
        invariants(&tree);
    }
    Ok(())
}
