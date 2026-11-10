//! Retained-tree microbenchmarks; cargo bench --bench tree. No timing assertions.
use std::{
    hint::black_box,
    time::{Duration, Instant},
};
use tansy_core::{
    ApplyError, Batch, FIRST_NODE_ID, Kind, NodeId, Op, PROTOCOL_VERSION, Props, Tree,
};

fn id(node: u64) -> Result<NodeId, Box<dyn std::error::Error>> {
    Ok(NodeId::new(node)?)
}

fn mount_batch(count: u64) -> Result<Batch, Box<dyn std::error::Error>> {
    let mut ops = Vec::new();
    for node in FIRST_NODE_ID..FIRST_NODE_ID + count - 1 {
        ops.push(Op::Create {
            id: id(node)?,
            kind: if node == FIRST_NODE_ID {
                Kind::Text(Props::default())
            } else {
                Kind::Raw("x".into())
            },
        });
        ops.push(Op::Append {
            parent: id(if node == FIRST_NODE_ID {
                0
            } else {
                FIRST_NODE_ID
            })?,
            child: id(node)?,
        });
    }
    Ok(Batch {
        version: PROTOCOL_VERSION,
        ops,
    })
}

type Apply = fn(&mut Tree, Batch) -> Result<(), ApplyError>;

fn apply_report(tree: &mut Tree, batch: Batch) -> Result<(), ApplyError> {
    black_box(tree.apply(batch)?);
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let apply: Apply = apply_report;
    for count in [2_000, 5_000, 20_000] {
        let mut elapsed = Duration::ZERO;
        for _ in 0..100 {
            let mut tree = Tree::new();
            tree.add_root(id(0)?)?;
            let batch = mount_batch(count)?;
            let start = Instant::now();
            apply(&mut tree, black_box(batch))?;
            elapsed += start.elapsed();
            black_box(&tree);
        }
        println!(
            "mount apply {count} nodes: {:?}/iteration (100 iterations, excludes batch construction and tree drop)",
            elapsed / 100
        );
        let mut tree = Tree::new();
        tree.add_root(id(0)?)?;
        apply(&mut tree, mount_batch(count)?)?;
        let start = Instant::now();
        for iteration in 0..100_000 {
            apply(
                &mut tree,
                Batch {
                    version: PROTOCOL_VERSION,
                    ops: vec![Op::Text {
                        id: id(FIRST_NODE_ID + 1)?,
                        text: if iteration % 2 == 0 { "y" } else { "x" }.into(),
                    }],
                },
            )?;
            black_box(&tree);
        }
        println!(
            "one-op text update: {:?}/iteration (100,000 iterations, includes batch construction)",
            start.elapsed() / 100_000
        );
        let start = Instant::now();
        for _ in 0..10_000 {
            let mut count = 0;
            for root in tree.roots() {
                for node in root.walk() {
                    black_box(node.kind());
                    count += 1;
                }
            }
            black_box(count);
        }
        println!(
            "DFS {count} nodes: {:?}/iteration (10,000 iterations)",
            start.elapsed() / 10_000
        );
    }
    wide_benchmarks(apply)?;
    depth_benchmarks(apply)?;
    destroy_benchmark(apply)?;
    Ok(())
}

fn wide_benchmarks(apply: Apply) -> Result<(), Box<dyn std::error::Error>> {
    for count in [2_000u64, 20_000] {
        for workload in ["remove_front", "remove_back", "insert_front", "reverse"] {
            let mut elapsed = Duration::ZERO;
            let iterations = 10;
            let mut operation_count = 0;
            for _ in 0..iterations {
                let mut tree = Tree::new();
                tree.add_root(id(0)?)?;
                let mut setup = Vec::new();
                for offset in 0..if workload == "insert_front" {
                    count + 1
                } else {
                    count
                } {
                    setup.push(Op::Create {
                        id: id(FIRST_NODE_ID + offset)?,
                        kind: Kind::View(Props::default()),
                    });
                    if workload != "insert_front" || offset == 0 {
                        setup.push(Op::Append {
                            parent: id(0)?,
                            child: id(FIRST_NODE_ID + offset)?,
                        });
                    }
                }
                apply(
                    &mut tree,
                    Batch {
                        version: PROTOCOL_VERSION,
                        ops: setup,
                    },
                )?;
                let mut ops = Vec::new();
                match workload {
                    "remove_front" | "remove_back" => {
                        for offset in 0..count {
                            let offset = if workload == "remove_back" {
                                count - 1 - offset
                            } else {
                                offset
                            };
                            ops.push(Op::Remove {
                                parent: id(0)?,
                                child: id(FIRST_NODE_ID + offset)?,
                            });
                        }
                    }
                    "insert_front" => {
                        for offset in 1..=count {
                            ops.push(Op::Insert {
                                parent: id(0)?,
                                child: id(FIRST_NODE_ID + offset)?,
                                before: id(FIRST_NODE_ID + offset - 1)?,
                            });
                        }
                    }
                    _ => {
                        for offset in 1..count {
                            ops.push(Op::Remove {
                                parent: id(0)?,
                                child: id(FIRST_NODE_ID + offset)?,
                            });
                            ops.push(Op::Insert {
                                parent: id(0)?,
                                child: id(FIRST_NODE_ID + offset)?,
                                before: id(FIRST_NODE_ID + offset - 1)?,
                            });
                        }
                    }
                }
                operation_count = ops.len();
                let start = Instant::now();
                apply(
                    &mut tree,
                    black_box(Batch {
                        version: PROTOCOL_VERSION,
                        ops,
                    }),
                )?;
                elapsed += start.elapsed();
                black_box(tree);
            }
            let mean = elapsed / iterations;
            println!(
                "{workload} {count} children: {mean:?}, {} ns/op ({operation_count} ops)",
                mean.as_nanos() / operation_count as u128
            );
        }
    }
    Ok(())
}

fn depth_benchmarks(apply: Apply) -> Result<(), Box<dyn std::error::Error>> {
    for (name, depth, leaves, detached) in [
        ("detached mount", 1_u64, 19_998_u64, true),
        ("rooted mount", 1, 19_998, false),
        ("depth 256 chain", 256, 0, false),
        ("depth 250 with 20000 leaves", 250, 20_000, false),
    ] {
        let mut elapsed = Duration::ZERO;
        for _ in 0..100 {
            let mut tree = Tree::new();
            tree.add_root(id(0)?)?;
            let mut ops = Vec::new();
            for offset in 0..depth + leaves {
                let node = FIRST_NODE_ID + offset;
                ops.push(Op::Create {
                    id: id(node)?,
                    kind: Kind::View(Props::default()),
                });
                if offset != 0 || !detached {
                    ops.push(Op::Append {
                        parent: id(if offset == 0 {
                            0
                        } else if offset < depth {
                            node - 1
                        } else {
                            FIRST_NODE_ID + depth - 1
                        })?,
                        child: id(node)?,
                    });
                }
            }
            if detached {
                ops.push(Op::Append {
                    parent: id(0)?,
                    child: id(FIRST_NODE_ID)?,
                });
            }
            let start = Instant::now();
            apply(
                &mut tree,
                black_box(Batch {
                    version: PROTOCOL_VERSION,
                    ops,
                }),
            )?;
            elapsed += start.elapsed();
            black_box(&tree);
        }
        println!("{name}: {:?}/iteration (100 iterations)", elapsed / 100);
    }
    Ok(())
}

fn destroy_benchmark(apply: Apply) -> Result<(), Box<dyn std::error::Error>> {
    let mut elapsed = Duration::ZERO;
    for _ in 0..100 {
        let mut tree = Tree::new();
        tree.add_root(id(0)?)?;
        apply(&mut tree, mount_batch(20_000)?)?;
        apply(
            &mut tree,
            Batch {
                version: PROTOCOL_VERSION,
                ops: vec![Op::Remove {
                    parent: id(0)?,
                    child: id(FIRST_NODE_ID)?,
                }],
            },
        )?;
        let start = Instant::now();
        apply(
            &mut tree,
            black_box(Batch {
                version: PROTOCOL_VERSION,
                ops: vec![Op::Destroy {
                    id: id(FIRST_NODE_ID)?,
                }],
            }),
        )?;
        elapsed += start.elapsed();
        black_box(&tree);
    }
    println!(
        "destroy 19999 nodes: {:?}/iteration (100 iterations)",
        elapsed / 100
    );
    Ok(())
}
