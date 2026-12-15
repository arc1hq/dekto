//! Which alerts are Dekto's own, which button each key answers and where the keyboard
//! focus starts (HUE-1). `dekto-gpui-platform-status-menu` reads the same from the `NSAlert`
//! the rules build.

use crate::prompt::alert::{Key, first_focus, is_needed, keys};
use crate::prompt::{Focus, PromptButton, Spec};
use gpui::PromptLevel;

fn spec(buttons: &[PromptButton], focus: Focus) -> Spec {
    Spec {
        level: PromptLevel::Warning,
        title: "Title".into(),
        detail: None,
        buttons: buttons.to_vec(),
        focus,
    }
}

fn other() -> PromptButton {
    PromptButton::Other("Other".into())
}

fn preferred() -> PromptButton {
    PromptButton::Preferred("Preferred".into())
}

fn cancel() -> PromptButton {
    PromptButton::Cancel("Cancel".into())
}

fn destructive() -> PromptButton {
    PromptButton::Destructive("Destructive".into())
}

#[test]
fn only_what_gpui_cannot_show_is_an_alert_of_dektos_own() {
    for (buttons, own) in [
        (vec![other()], false),
        (vec![other(), cancel()], false),
        (vec![cancel(), other(), other()], false),
        (vec![destructive()], true),
        (vec![cancel(), other(), destructive()], true),
        (vec![preferred(), cancel()], true),
        (vec![other(), preferred()], true),
    ] {
        assert_eq!(is_needed(&spec(&buttons, Focus::Gpui)), own, "{buttons:?}");
        assert!(is_needed(&spec(&buttons, Focus::Cancel)), "{buttons:?}");
    }
}

/// One row: the buttons, the key of each and the button the focus starts on.
type Row = (Vec<PromptButton>, Vec<Key>, Option<usize>);

#[test]
fn return_never_answers_a_destructive_button_and_the_focus_never_starts_on_one() {
    use Key::{Escape, OfTitle, Return};
    let rows: [Row; 19] = [
        // Without the two new kinds: GPUI's rule, as every alert had it.
        (vec![other()], vec![Return], None),
        (vec![cancel()], vec![Escape], None),
        (vec![other(), cancel()], vec![Return, Escape], None),
        (vec![cancel(), other()], vec![Escape, OfTitle], Some(1)),
        (
            vec![other(), other(), cancel()],
            vec![Return, OfTitle, Escape],
            Some(1),
        ),
        // Preferred: Return moves, and the focus does not.
        (vec![preferred(), cancel()], vec![Return, Escape], None),
        (vec![cancel(), preferred()], vec![Escape, Return], Some(1)),
        (vec![other(), preferred()], vec![OfTitle, Return], Some(1)),
        (vec![preferred(), other()], vec![Return, OfTitle], Some(1)),
        (
            vec![other(), preferred(), cancel()],
            vec![OfTitle, Return, Escape],
            Some(1),
        ),
        // Destructive, with Cancel to go to.
        (
            vec![destructive(), cancel()],
            vec![OfTitle, Escape],
            Some(1),
        ),
        (
            vec![cancel(), destructive()],
            vec![Escape, OfTitle],
            Some(0),
        ),
        (
            vec![other(), destructive(), cancel()],
            vec![Return, OfTitle, Escape],
            Some(2),
        ),
        (
            vec![preferred(), destructive(), cancel()],
            vec![Return, OfTitle, Escape],
            Some(2),
        ),
        // Without Cancel: the first button that is not destructive.
        (
            vec![destructive(), other()],
            vec![OfTitle, OfTitle],
            Some(1),
        ),
        (vec![other(), destructive()], vec![Return, OfTitle], Some(0)),
        (
            vec![destructive(), preferred(), destructive()],
            vec![OfTitle, Return, OfTitle],
            Some(1),
        ),
        // Nothing else to start on: left to `AppKit`.
        (vec![destructive()], vec![OfTitle], None),
        (
            vec![destructive(), destructive()],
            vec![OfTitle, OfTitle],
            None,
        ),
    ];
    for (buttons, expected, focused) in rows {
        assert_eq!(keys(&buttons).collect::<Vec<_>>(), expected, "{buttons:?}");
        let first = first_focus(&spec(&buttons, Focus::Gpui));
        assert_eq!(first, focused, "{buttons:?}");
        // A question nobody asked for starts on Cancel, whatever else it has.
        assert_eq!(
            first_focus(&spec(&buttons, Focus::Cancel)),
            buttons.iter().position(PromptButton::is_cancel),
            "{buttons:?}"
        );
    }
}
