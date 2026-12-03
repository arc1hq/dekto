use super::*;

struct WordCase {
    text: &'static str,
    left: &'static [usize],
    right: &'static [usize],
    backspace: &'static [usize],
    delete: &'static [usize],
}

// Captured from NSTextView on macOS 26.5.1, also with isFieldEditor = true.
// Each column contains targets for every starting UTF-16 caret, including EOF.
const APPKIT_LATIN: &[WordCase] = &[
    WordCase {
        text: "alpha, beta",
        left: &[0, 0, 0, 0, 0, 0, 0, 0, 7, 7, 7, 7],
        right: &[5, 5, 5, 5, 5, 11, 11, 11, 11, 11, 11, 11],
        backspace: &[0, 0, 0, 0, 0, 0, 0, 0, 7, 7, 7, 7],
        delete: &[5, 5, 5, 5, 5, 11, 11, 11, 11, 11, 11, 11],
    },
    WordCase {
        text: "foo.bar",
        left: &[0, 0, 0, 0, 0, 0, 0, 0],
        right: &[7, 7, 7, 7, 7, 7, 7, 7],
        backspace: &[0, 0, 0, 0, 0, 0, 0, 0],
        delete: &[7, 7, 7, 7, 7, 7, 7, 7],
    },
    WordCase {
        text: "don't",
        left: &[0, 0, 0, 0, 0, 0],
        right: &[5, 5, 5, 5, 5, 5],
        backspace: &[0, 0, 0, 0, 0, 0],
        delete: &[5, 5, 5, 5, 5, 5],
    },
    WordCase {
        text: "3.14",
        left: &[0, 0, 0, 0, 0],
        right: &[4, 4, 4, 4, 4],
        backspace: &[0, 0, 1, 0, 0],
        delete: &[4, 4, 4, 4, 4],
    },
    WordCase {
        text: "e-mail",
        left: &[0, 0, 0, 2, 2, 2, 2],
        right: &[1, 6, 6, 6, 6, 6, 6],
        backspace: &[0, 0, 0, 2, 2, 2, 2],
        delete: &[1, 6, 6, 6, 6, 6, 6],
    },
    WordCase {
        text: "a.b/c",
        left: &[0, 0, 0, 0, 0, 4],
        right: &[3, 3, 3, 5, 5, 5],
        backspace: &[0, 0, 0, 0, 0, 4],
        delete: &[3, 3, 3, 5, 5, 5],
    },
    WordCase {
        text: "https://example.com/a-b?q=1",
        left: &[
            0, 0, 0, 0, 0, 0, 0, 0, 0, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 20, 20, 22, 22, 24, 24,
            26,
        ],
        right: &[
            5, 5, 5, 5, 5, 19, 19, 19, 19, 19, 19, 19, 19, 19, 19, 19, 19, 19, 19, 21, 21, 23, 23,
            25, 25, 27, 27, 27,
        ],
        backspace: &[
            0, 0, 0, 0, 0, 0, 0, 0, 0, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 20, 20, 22, 22, 24, 25,
            26,
        ],
        delete: &[
            5, 5, 5, 5, 5, 19, 19, 19, 19, 19, 19, 19, 19, 19, 19, 19, 19, 19, 19, 21, 21, 23, 23,
            25, 25, 26, 27, 27,
        ],
    },
    WordCase {
        text: "...",
        left: &[0, 0, 0, 0],
        right: &[3, 3, 3, 3],
        backspace: &[0, 0, 0, 0],
        delete: &[3, 3, 3, 3],
    },
    WordCase {
        text: "foo_bar",
        left: &[0, 0, 0, 0, 0, 0, 0, 0],
        right: &[7, 7, 7, 7, 7, 7, 7, 7],
        backspace: &[0, 0, 0, 0, 0, 0, 0, 0],
        delete: &[7, 7, 7, 7, 7, 7, 7, 7],
    },
    WordCase {
        text: "a’b",
        left: &[0, 0, 0, 0],
        right: &[3, 3, 3, 3],
        backspace: &[0, 0, 0, 0],
        delete: &[3, 3, 3, 3],
    },
    WordCase {
        text: "a:b",
        left: &[0, 0, 0, 2],
        right: &[1, 3, 3, 3],
        backspace: &[0, 0, 0, 2],
        delete: &[1, 3, 3, 3],
    },
    WordCase {
        text: "a+b",
        left: &[0, 0, 0, 2],
        right: &[1, 3, 3, 3],
        backspace: &[0, 0, 1, 2],
        delete: &[1, 2, 3, 3],
    },
    WordCase {
        text: "  alpha!!  ",
        left: &[0, 0, 0, 2, 2, 2, 2, 2, 2, 2, 2, 2],
        right: &[7, 7, 7, 7, 7, 7, 7, 11, 11, 11, 11, 11],
        backspace: &[0, 0, 0, 2, 2, 2, 2, 2, 2, 2, 2, 2],
        delete: &[7, 7, 7, 7, 7, 7, 7, 11, 11, 11, 11, 11],
    },
    WordCase {
        text: "12.34",
        left: &[0, 0, 0, 0, 0, 0],
        right: &[5, 5, 5, 5, 5, 5],
        backspace: &[0, 0, 0, 2, 0, 0],
        delete: &[5, 5, 5, 5, 5, 5],
    },
    WordCase {
        text: "1,234",
        left: &[0, 0, 0, 0, 0, 0],
        right: &[5, 5, 5, 5, 5, 5],
        backspace: &[0, 0, 0, 0, 0, 0],
        delete: &[5, 5, 5, 5, 5, 5],
    },
    WordCase {
        text: "12.3.45",
        left: &[0, 0, 0, 0, 0, 0, 0, 0],
        right: &[7, 7, 7, 7, 7, 7, 7, 7],
        backspace: &[0, 0, 0, 2, 0, 4, 0, 0],
        delete: &[7, 7, 7, 7, 7, 7, 7, 7],
    },
    WordCase {
        text: "a=b",
        left: &[0, 0, 0, 2],
        right: &[1, 3, 3, 3],
        backspace: &[0, 0, 1, 2],
        delete: &[1, 2, 3, 3],
    },
    WordCase {
        text: "a*b",
        left: &[0, 0, 0, 2],
        right: &[1, 3, 3, 3],
        backspace: &[0, 0, 0, 2],
        delete: &[1, 3, 3, 3],
    },
    WordCase {
        text: "a$b",
        left: &[0, 0, 0, 2],
        right: &[1, 3, 3, 3],
        backspace: &[0, 0, 1, 2],
        delete: &[1, 2, 3, 3],
    },
    WordCase {
        text: "a^b",
        left: &[0, 0, 0, 2],
        right: &[1, 3, 3, 3],
        backspace: &[0, 0, 1, 2],
        delete: &[1, 2, 3, 3],
    },
    WordCase {
        text: "a|b",
        left: &[0, 0, 0, 2],
        right: &[1, 3, 3, 3],
        backspace: &[0, 0, 1, 2],
        delete: &[1, 2, 3, 3],
    },
    WordCase {
        text: "a~b",
        left: &[0, 0, 0, 2],
        right: &[1, 3, 3, 3],
        backspace: &[0, 0, 1, 2],
        delete: &[1, 2, 3, 3],
    },
    WordCase {
        text: "a<b",
        left: &[0, 0, 0, 2],
        right: &[1, 3, 3, 3],
        backspace: &[0, 0, 1, 2],
        delete: &[1, 2, 3, 3],
    },
    WordCase {
        text: "1+2",
        left: &[0, 0, 0, 2],
        right: &[1, 3, 3, 3],
        backspace: &[0, 0, 1, 2],
        delete: &[1, 2, 3, 3],
    },
    WordCase {
        text: "x=123",
        left: &[0, 0, 0, 2, 2, 2],
        right: &[1, 5, 5, 5, 5, 5],
        backspace: &[0, 0, 1, 2, 2, 2],
        delete: &[1, 2, 5, 5, 5, 5],
    },
    WordCase {
        text: "1.2a",
        left: &[0, 0, 0, 0, 0],
        right: &[4, 4, 4, 4, 4],
        backspace: &[0, 0, 1, 0, 0],
        delete: &[4, 4, 4, 4, 4],
    },
    WordCase {
        text: "1.a",
        left: &[0, 0, 0, 2],
        right: &[1, 3, 3, 3],
        backspace: &[0, 0, 0, 2],
        delete: &[1, 3, 3, 3],
    },
    WordCase {
        text: "a.1",
        left: &[0, 0, 0, 2],
        right: &[1, 3, 3, 3],
        backspace: &[0, 0, 1, 1],
        delete: &[1, 3, 3, 3],
    },
    WordCase {
        text: "3,14",
        left: &[0, 0, 0, 0, 0],
        right: &[4, 4, 4, 4, 4],
        backspace: &[0, 0, 0, 0, 0],
        delete: &[4, 4, 4, 4, 4],
    },
    WordCase {
        text: "a`b",
        left: &[0, 0, 0, 2],
        right: &[1, 3, 3, 3],
        backspace: &[0, 0, 1, 2],
        delete: &[1, 2, 3, 3],
    },
    WordCase {
        text: "a>b",
        left: &[0, 0, 0, 2],
        right: &[1, 3, 3, 3],
        backspace: &[0, 0, 1, 2],
        delete: &[1, 2, 3, 3],
    },
];

fn selected_state(text: &str, position: usize) -> Result<EditState, EditError> {
    let mut state = EditState::new(text, None)?;
    state.apply(
        EditCommand::Select {
            anchor: Utf16Offset(position),
            head: Utf16Offset(position),
        },
        MAX_TEXT_BYTES,
    )?;
    Ok(state)
}

#[test]
fn word_commands_match_appkit_latin_table() -> Result<(), EditError> {
    for case in APPKIT_LATIN {
        for (forward, targets) in [(false, case.left), (true, case.right)] {
            assert_eq!(targets.len(), case.text.encode_utf16().count() + 1);
            for (position, &target) in targets.iter().enumerate() {
                let caret = utf16_to_utf8(case.text, Utf16Offset(position));
                let target = utf16_to_utf8(case.text, Utf16Offset(target));
                for extend in [false, true] {
                    let mut state = selected_state(case.text, position)?;
                    let movement = if forward {
                        EditCommand::MoveWordRight { extend }
                    } else {
                        EditCommand::MoveWordLeft { extend }
                    };
                    state.apply(movement, MAX_TEXT_BYTES)?;
                    assert_eq!(
                        state.selection(),
                        Selection {
                            anchor: if extend { caret } else { target },
                            head: target,
                        },
                        "{:?} at {position}, forward={forward}, extend={extend}",
                        case.text
                    );
                }
            }
        }
        for (forward, targets) in [(false, case.backspace), (true, case.delete)] {
            assert_eq!(targets.len(), case.text.encode_utf16().count() + 1);
            for (position, &target) in targets.iter().enumerate() {
                let caret = utf16_to_utf8(case.text, Utf16Offset(position));
                let target = utf16_to_utf8(case.text, Utf16Offset(target));
                let mut state = selected_state(case.text, position)?;
                state.apply(
                    if forward {
                        EditCommand::DeleteWord
                    } else {
                        EditCommand::BackspaceWord
                    },
                    MAX_TEXT_BYTES,
                )?;
                let start = caret.0.min(target.0);
                let end = caret.0.max(target.0);
                assert_eq!(
                    state.text(),
                    format!("{}{}", &case.text[..start], &case.text[end..]),
                    "{:?} at {position}, forward={forward}",
                    case.text
                );
                assert_eq!(state.selection(), Selection::caret(start));
            }
        }
    }
    Ok(())
}
