//! Splits in list rows: the split that is a row and the one inside it, in every kind of list.
use super::super::commit_requests::list;
use super::*;
use dekto_core::{
    EstimatedItemExtent, ItemExtent, ListConfig, ListExtent, ListRowsRequest, ListRun, ListSplice,
    Overscan,
};

const LIST: u64 = 66_000;

/// The points a list shows along its rows.
const VIEWPORT: f64 = 200.0;

/// One kind of list, and where in its rows the splits are.
#[derive(Clone, Copy, Debug)]
struct Kept {
    /// Whether the list measures its rows, starting from a wrong estimate.
    measured: bool,
    windowed: bool,
    /// Whether a split is in a View that is the row, instead of the row itself.
    inside: bool,
}

/// Every kind of list with both places for its splits.
fn kinds() -> Vec<Kept> {
    let both = [false, true];
    both.into_iter()
        .flat_map(|measured| both.map(|windowed| (measured, windowed)))
        .flat_map(|(measured, windowed)| {
            both.map(|inside| Kept {
                measured,
                windowed,
                inside,
            })
        })
        .collect()
}

/// The split of row `index`. Its panes have the IDs after it.
fn split_in(index: u64) -> u64 {
    67_000 + 100 * index
}

/// Pane `pane` of the split in row `index`.
fn pane_in(index: u64, pane: u64) -> u64 {
    split_in(index) + 1 + pane
}

impl Kept {
    fn config(self, extent: f64) -> ListConfig {
        ListConfig {
            windowed: self.windowed,
            extent: if self.measured {
                ListExtent::Estimated(EstimatedItemExtent::new(extent / 2.0).expect("estimate"))
            } else {
                ListExtent::Fixed(ItemExtent::new(extent).expect("extent"))
            },
            overscan: Some(Overscan::new(0.0).expect("overscan")),
            ..list()
        }
    }

    /// A list `width` wide of `count` rows, each `extent` long and with a split `declared`
    /// that has `panes`, then `more`.
    fn rows(
        self,
        config: ListConfig,
        width: f64,
        count: u32,
        declared: &Props,
        panes: &[Props],
    ) -> Vec<Op> {
        let mut ops = vec![
            view(
                LIST,
                Props {
                    list: Some(Box::new(config)),
                    ..styled(sized(width, VIEWPORT))
                },
            ),
            append(0, LIST),
        ];
        for index in 0..u64::from(count) {
            let split = split_in(index);
            ops.push(view(split, declared.clone()));
            for (pane, props) in (0_u64..).zip(panes) {
                let node = pane_in(index, pane);
                ops.extend([view(node, props.clone()), append(split, node)]);
            }
            if self.inside {
                let row = split + 99;
                ops.extend([view(row, Props::default()), append(row, split)]);
                ops.push(append(LIST, row));
            } else {
                ops.push(append(LIST, split));
            }
        }
        if self.windowed {
            let run = ListRun { start: 0, count };
            let splice = ListSplice {
                at: 0,
                remove: 0,
                insert: count,
            };
            let request =
                ListRowsRequest::new(id(LIST), 1, count, Box::new([run]), Box::new([splice]));
            ops.push(Op::ListRows(Box::new(request.expect("valid rows"))));
        }
        ops
    }
}

fn row_split(width: f64, height: f64) -> Props {
    split(Direction::Row, width, height)
}

#[test]
fn a_split_that_is_a_row_keeps_its_direction_and_thickness() -> TestResult {
    for kept in kinds().into_iter().filter(|kept| !kept.inside) {
        let mut thick = row_split(301.0, 40.0);
        let mut declared = thick.split.expect("a split");
        declared.thickness = SplitThickness::new(9.0)?;
        thick.view = ViewDeclarations {
            split: Some(declared),
            ..ViewDeclarations::default()
        }
        .into();
        let panes = [plain(40.0), plain(40.0)].map(|pane| Props {
            style: sized(40.0, 40.0).into(),
            ..pane
        });
        let mut app = TestAppContext::single();
        let ops = kept.rows(kept.config(40.0), 301.0, 3, &thick, &panes);
        let mut window = Window::new(&mut app, ops)?;
        for index in 0..3 {
            let [first, second] = [0, 1].map(|pane| window.painted(pane_in(index, pane)));
            let (first, second) = (first.expect("painted"), second.expect("painted"));
            assert_eq!(first.top(), second.top(), "{kept:?}");
            assert_eq!(second.left() - first.right(), px(9.0), "{kept:?}");
        }
    }
    Ok(())
}
