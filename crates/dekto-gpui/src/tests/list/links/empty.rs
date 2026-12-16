//! Rows that take no room, and the commits that give them some: what a list then shows is
//! what it shows of rows that had their room from the start.
use super::*;
use dekto_core::{AspectRatio, Edges};

const ROWS: u64 = OUTER + 100;
const CONTENTS: u64 = OUTER + 200;

/// What gives a row room that had none.
#[derive(Clone, Copy, Debug)]
enum Gets {
    Child,
    ShownChild,
    Style,
    /// The list gets wider, and a row more than its padding.
    Width,
}

/// One list of 20-point rows with `empty` rows of no extent after the first `before`.
#[derive(Clone, Copy, Debug)]
struct Case {
    windowed: bool,
    horizontal: bool,
    sticks: bool,
    before: u64,
    empty: u64,
    after: u64,
    gets: Gets,
}

impl Case {
    fn config(self) -> ListConfig {
        ListConfig {
            windowed: self.windowed,
            axis: if self.horizontal {
                ListAxis::Horizontal
            } else {
                ListAxis::Vertical
            },
            stick_to_end: self.sticks,
            ..windowed(true)
        }
    }

    /// The batch that mounts the list with its empty rows.
    fn mount(self) -> Vec<Op> {
        let count = self.before + self.empty + self.after;
        let props = Props {
            list: Some(Box::new(self.config())),
            ..styled(sized(160.0, 160.0))
        };
        let mut ops = vec![view(OUTER, props), append(0, OUTER)];
        for row in 0..count {
            let empty = self.is_empty(row);
            let style = match self.gets {
                _ if !empty => sized(20.0, 20.0),
                Gets::Width => {
                    let mut padding = Edges::all(number(0.0));
                    if self.horizontal {
                        (padding.top, padding.bottom) = (number(80.0), number(80.0));
                    } else {
                        (padding.left, padding.right) = (number(80.0), number(80.0));
                    }
                    Style {
                        padding: Some(padding),
                        ..Style::default()
                    }
                }
                Gets::Child | Gets::ShownChild | Gets::Style => Style::default(),
            };
            ops.extend([view(ROWS + row, styled(style)), append(OUTER, ROWS + row)]);
        }
        for row in self.before..self.before + self.empty {
            let content = match self.gets {
                Gets::ShownChild => hidden(styled(Self::content())),
                Gets::Width => {
                    let full = Some(Length::Percent(number(100.0)));
                    let side = if self.horizontal {
                        Style {
                            height: full,
                            ..Style::default()
                        }
                    } else {
                        Style {
                            width: full,
                            ..Style::default()
                        }
                    };
                    styled(Style {
                        aspect_ratio: Some(AspectRatio::new(1.0).expect("a ratio")),
                        ..side
                    })
                }
                Gets::Child | Gets::Style => continue,
            };
            let node = CONTENTS + row;
            ops.extend([view(node, content), append(ROWS + row, node)]);
        }
        if self.windowed {
            let count = u32::try_from(count).expect("few rows");
            ops.push(rows(OUTER, 1, count, 0, count));
        }
        ops
    }

    fn is_empty(self, row: u64) -> bool {
        (self.before..self.before + self.empty).contains(&row)
    }

    fn content() -> Style {
        Style {
            shrink: Some(number(0.0)),
            ..sized(30.0, 30.0)
        }
    }

    /// The batch that gives every empty row its room.
    fn change(self) -> Vec<Op> {
        if matches!(self.gets, Gets::Width) {
            return vec![restyle(OUTER, sized(200.0, 200.0))];
        }
        (self.before..self.before + self.empty)
            .flat_map(|row| match self.gets {
                Gets::Child => vec![
                    view(CONTENTS + row, styled(Self::content())),
                    append(ROWS + row, CONTENTS + row),
                ],
                Gets::ShownChild => vec![hide(CONTENTS + row, false)],
                Gets::Style | Gets::Width => vec![restyle(ROWS + row, Self::content())],
            })
            .collect()
    }

    /// Where each row and what is in it is painted.
    fn painted(self, window: &mut TestWindow) -> Vec<Option<Bounds<gpui::Pixels>>> {
        settle(&mut window.cx);
        let count = self.before + self.empty + self.after;
        (0..count)
            .flat_map(|row| [ROWS + row, CONTENTS + row])
            .map(|node| window.painted(node))
            .collect()
    }
}

#[test]
fn an_empty_row_takes_its_room_once_it_has_some() {
    for kind in 0..8 {
        let [windowed, horizontal, sticks] = [1, 2, 4].map(|bit| kind & bit != 0);
        for gets in [Gets::Child, Gets::ShownChild, Gets::Style, Gets::Width] {
            for (before, empty, after) in [(0, 1, 0), (0, 3, 2), (2, 1, 2), (9, 2, 0), (9, 1, 9)] {
                let case = Case {
                    windowed,
                    horizontal,
                    sticks,
                    before,
                    empty,
                    after,
                    gets,
                };
                let mut window = TestWindow::committed(case.mount()).expect("accepted");
                settle(&mut window.cx);
                window.commit(case.change()).expect("accepted");
                let mut full = case.mount();
                full.extend(case.change());
                let mut fresh = TestWindow::committed(full).expect("accepted");
                for at in ["", ", then at its end"] {
                    assert_eq!(
                        case.painted(&mut window),
                        case.painted(&mut fresh),
                        "{case:?}{at}"
                    );
                    for window in [&mut window, &mut fresh] {
                        window
                            .commit(vec![scroll(OUTER, ScrollTarget::End, false)])
                            .expect("accepted");
                    }
                }
            }
        }
    }
}
