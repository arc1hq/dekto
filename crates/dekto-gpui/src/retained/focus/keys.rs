//! The key router: every keystroke the surface receives enters [`Renderer::route_key`],
//! which hands a key-down to the handlers of [`NAVIGATION`] and then [`VALUE`], in that
//! order. The order is behaviour: an earlier handler that consumes a key hides it from
//! every later one, so each handler's place is explained on its [`Handler`] variant.
use super::{LastInput, activates};
use crate::retained::{Pending, Renderer, interaction::Effect};
use dekto_core::{Event, EventKind, Key, Modifiers, NodeId, Tree};

/// No Control, Option, Command or Function modifier; Shift may be held. The chord rule
/// of every key handler that leaves shortcuts alone. GPUI reports no Function modifier
/// for arrows and page keys on macOS.
pub(in crate::retained) fn plain(modifiers: Modifiers) -> bool {
    !(modifiers.control || modifiers.alt || modifiers.platform || modifiers.function)
}

/// Separates the JS key name from the text used only by native type-ahead.
#[derive(Clone, Copy)]
struct KeyInput<'a> {
    name: &'a str,
    text: &'a str,
    modifiers: Modifiers,
}

/// A key-down as every handler sees it.
#[derive(Clone, Copy)]
struct KeyDown<'a> {
    name: &'a str,
    text: &'a str,
    modifiers: Modifiers,
    repeat: bool,
    /// The focus target when the key went down, before any handler moved focus. The
    /// value handlers read the current target instead, as they always have.
    target: Option<NodeId>,
}

/// One key-down handler. [`NAVIGATION`] and [`VALUE`] give the order.
#[derive(Clone, Copy)]
enum Handler {
    /// An open combobox popup's list takes Up/Down, Escape and Enter while its input
    /// keeps focus. First, so Escape closes the popup rather than the blocking layer
    /// beneath it, and Up/Down never reach a menu or group around the input.
    Combobox,
    /// Escape, or Command-period, posts `request_close` to the topmost blocking layer
    /// and consumes the key, which reserves it ahead of app menu shortcuts and of every
    /// control inside the layer. Skipped during a pointer reorder press, whose Escape
    /// ends the press instead.
    LayerCancel,
    /// A printable key in the topmost menu searches its items. Before Activation, so a
    /// Space that continues a search never presses the focused item.
    MenuTypeAhead,
    /// Up/Down in the topmost menu, and Home/End unless an editing control in it has
    /// focus, move the menu's highlight. The menu owns them before any field, list or
    /// group inside it.
    MenuArrows,
    /// A focused date field owns its segment keys (arrows, Tab between segments, digits,
    /// Backspace) before reorder, list and group navigation, so Left/Right move its
    /// segment and Up/Down step it. One emptiness test while the tree has no date leaf.
    DateField,
    /// Option-arrow on a focused row of a reorderable list moves the row. Before
    /// Outline: a focused outline list that is itself a row of a horizontal
    /// reorderable list moves on Option-Left/Right, and the outline never sees them.
    /// No later handler takes an Option-arrow (`ListSelection` and `Group` refuse
    /// Option).
    KeyboardReorder,
    /// Left/Right on a focused outline list expand and collapse rows before list
    /// selection sees them. One flag test unless a selectable list has focus.
    Outline,
    /// Arrows, Home/End, page keys and Command-A move a focused selectable list's
    /// cursor, selection or scroll, before group navigation could move focus out of
    /// the list. One flag test unless a selectable list has focus.
    ListSelection,
    /// Arrows, Home and End move focus within the nearest focus group or grid around the
    /// target. The last navigation handler, so every control and list above has had its
    /// claim on the arrow.
    Group,
    /// Tab and Shift-Tab traverse the focus scope; a menu keeps focus inside itself, so
    /// there Tab does nothing. Never consumes the key.
    Tab,
    /// Enter presses the scope's default button (HUE-1), unless the focused node does more
    /// with it than be pressed. After every handler that consumes an Enter of its own (a
    /// combobox popup), and before Activation, because on the Mac Return is the default
    /// button's also while another button has the focus. Consumes the key it presses with,
    /// so that Activation never presses a second control for it, and the key it keeps from
    /// Activation while that button is disabled.
    DefaultButton,
    /// Enter, or Space on its release, presses the focused pressable control. After
    /// every handler that may give Enter or Space another meaning (combobox Enter, menu
    /// type-ahead Space, a date field, the default button). Never consumes the key.
    Activation,
    /// Arrows, page keys, Home and End adjust a focused Slider. In [`VALUE`]: it sees a
    /// key only when no navigation handler consumed it, so a key that moved focus onto a
    /// slider never also adjusts it, and JS sees `key_down` before the value it caused.
    /// Never consumes the key.
    Slider,
    /// Up/Down step a focused Stepper. It does not check the mode, but `DateField`
    /// consumes a focused, enabled date Stepper's plain Up/Down first (and a disabled
    /// Stepper cannot take focus), so in practice only numeric Steppers step here.
    /// Never consumes the key.
    Stepper,
}

/// Handlers that may consume a key-down, in order; the first that consumes it ends the
/// walk. Runs after the key's own `key_down` event is queued.
const NAVIGATION: [Handler; 12] = [
    Handler::Combobox,
    Handler::LayerCancel,
    Handler::MenuTypeAhead,
    Handler::MenuArrows,
    Handler::DateField,
    Handler::KeyboardReorder,
    Handler::Outline,
    Handler::ListSelection,
    Handler::Group,
    Handler::Tab,
    Handler::DefaultButton,
    Handler::Activation,
];

/// Value handlers, in order, for a key-down no navigation handler consumed. They run
/// after a pointer reorder press has had its say about the key, each acts only on its
/// own control kind, and both run.
const VALUE: [Handler; 2] = [Handler::Slider, Handler::Stepper];

impl Renderer {
    /// Processes a native keystroke; returns whether native navigation consumed it.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn key(
        &mut self,
        tree: &mut Tree,
        name: &str,
        modifiers: Modifiers,
        down: bool,
        repeat: bool,
    ) -> bool {
        self.route_key(
            tree,
            KeyInput {
                name,
                text: name,
                modifiers,
            },
            down,
            repeat,
        )
    }

    /// Uses typed text for menu search while preserving key names for JS and defaults.
    pub(crate) fn key_with_character(
        &mut self,
        tree: &mut Tree,
        keystroke: &gpui::Keystroke,
        modifiers: Modifiers,
        down: bool,
        repeat: bool,
    ) -> bool {
        self.route_key(
            tree,
            KeyInput {
                name: &keystroke.key,
                text: keystroke.key_char.as_deref().unwrap_or(&keystroke.key),
                modifiers,
            },
            down,
            repeat,
        )
    }

    /// Every key, down or up. Returns whether a navigation handler consumed it. In order:
    ///
    /// 1. A key-down queues the focused node's `key_down` and marks keyboard modality; a
    ///    key-up queues `key_up` to the node that took the key-down and ends a Space
    ///    press, and nothing else runs.
    /// 2. The [`NAVIGATION`] handlers, until one consumes the key.
    /// 3. During a pointer reorder press, a plain Escape ends the press and counts as
    ///    consumed, and a key that moved focus ends it (`reorder_key`).
    /// 4. The [`VALUE`] handlers, when nothing consumed the key.
    /// 5. The surface's key dispatch then arms the stepper timer and, when nothing here
    ///    consumed the key, gives it to the `TextInput` focused when it went down, or
    ///    else to Copy and Select All on the text selection. That stage needs the
    ///    window and the clipboard, so it stays with the surface.
    fn route_key(
        &mut self,
        tree: &mut Tree,
        input: KeyInput<'_>,
        down: bool,
        repeat: bool,
    ) -> bool {
        let target = self.focus.target;
        let consumed = if self.reordering() {
            self.reorder_key(tree, input, down, repeat)
        } else {
            self.route_navigation(tree, input, down, repeat)
        };
        if down && !consumed {
            let key = KeyDown {
                name: input.name,
                text: input.text,
                modifiers: input.modifiers,
                repeat,
                target,
            };
            for handler in VALUE {
                self.handle(tree, handler, key);
            }
        }
        consumed
    }

    /// A key during a reorder press. A plain Escape key-down ends the session before the
    /// modal `request_close` rule sees it, and the key events still reach the focused
    /// node as for every consumed key; a key that moves focus ends the gesture.
    #[cold]
    #[inline(never)]
    fn reorder_key(
        &mut self,
        tree: &mut Tree,
        input: KeyInput<'_>,
        down: bool,
        repeat: bool,
    ) -> bool {
        let focused = self.focus.target;
        let escape = down && input.name == "escape" && plain(input.modifiers);
        if escape {
            // Route before cancelling, so the modal rule skips this session's Escape.
            self.route_navigation(tree, input, down, repeat);
            self.cancel_reorder();
            return true;
        }
        let consumed = self.route_navigation(tree, input, down, repeat);
        if self.focus.target != focused {
            self.cancel_reorder();
        }
        consumed
    }

    /// Steps 1 and 2 of `route_key`.
    fn route_navigation(
        &mut self,
        tree: &mut Tree,
        input: KeyInput<'_>,
        down: bool,
        repeat: bool,
    ) -> bool {
        let KeyInput {
            name,
            text,
            modifiers,
        } = input;
        let key = Key::new(name.to_owned()).ok();
        if !down {
            self.key_up(tree, name, key, modifiers);
            return false;
        }
        self.focus.last_input = LastInput::Keyboard;
        let target = self.focus.target;
        if key.is_some()
            && !repeat
            && let Some(node) = target
        {
            self.focus.keys.insert(name.to_owned(), node);
        }
        if let Some(node) = target {
            self.change_focus(tree, target, true);
            if let Some(key) = key {
                self.focus.events.push(Event {
                    node,
                    kind: EventKind::KeyDown {
                        key,
                        modifiers,
                        repeat,
                    },
                });
            }
        }
        let key_down = KeyDown {
            name,
            text,
            modifiers,
            repeat,
            target,
        };
        for handler in NAVIGATION {
            if self.handle(tree, handler, key_down) {
                return true;
            }
        }
        false
    }

    /// Runs one handler; returns whether it consumed the key.
    fn handle(&mut self, tree: &mut Tree, handler: Handler, key: KeyDown<'_>) -> bool {
        let KeyDown {
            name,
            text,
            modifiers,
            repeat,
            target,
        } = key;
        match handler {
            Handler::Combobox => {
                self.comboboxes.link.is_some() && self.combobox_key(tree, name, modifiers, repeat)
            }
            Handler::LayerCancel => self.layer_cancel_key(name, modifiers, repeat),
            Handler::MenuTypeAhead => self.menu_type_ahead(tree, text, modifiers),
            Handler::MenuArrows => self.menu_arrow_key(tree, name, target),
            Handler::DateField => {
                !self.date_fields.is_empty() && self.route_date_key(tree, name, text, modifiers)
            }
            Handler::KeyboardReorder => self.keyboard_reorder(tree, name, modifiers),
            Handler::Outline => {
                self.focus.selectable_list && self.key_outline(tree, name, modifiers)
            }
            Handler::ListSelection => {
                self.focus.selectable_list && self.key_list_selection(tree, name, modifiers)
            }
            Handler::Group => self.group_key(tree, name, modifiers),
            Handler::Tab => {
                if name == "tab" && self.menu_scope().is_none() {
                    self.tab(tree, modifiers.shift);
                }
                false
            }
            Handler::DefaultButton => {
                self.default_button_key(tree, name, modifiers, repeat, target)
            }
            Handler::Activation => {
                self.activation_key(tree, name, repeat, target);
                false
            }
            Handler::Slider => {
                self.slider_key(tree, name, modifiers);
                false
            }
            Handler::Stepper => {
                self.stepper_key(tree, name, modifiers);
                false
            }
        }
    }

    fn layer_cancel_key(&mut self, name: &str, modifiers: Modifiers, repeat: bool) -> bool {
        if layer_cancel(name, modifiers)
            && !repeat
            && !self.reordering()
            && let Some(node) = self.layers.topmost_blocking
        {
            self.focus.post(Event {
                node,
                kind: EventKind::RequestClose,
            });
            return true;
        }
        false
    }

    /// Enter activates `target` at once; Space presses it, and its key-up activates.
    fn activation_key(&mut self, tree: &Tree, name: &str, repeat: bool, target: Option<NodeId>) {
        if repeat {
            return;
        }
        let Some(node) = target.filter(|&id| tree.get(id).is_some_and(activates)) else {
            return;
        };
        if name == "enter" {
            self.focus.events.push(Event {
                node,
                kind: Self::activation(tree, node),
            });
        } else if name == "space" {
            self.focus.space = Some(node);
            self.keyboard_pressed(tree);
        }
    }

    fn key_up(&mut self, tree: &Tree, name: &str, key: Option<Key>, modifiers: Modifiers) {
        if let Some(key) = key
            && let Some(node) = self
                .focus
                .keys
                .remove(name)
                .filter(|&id| self.eligible(tree, id))
        {
            self.focus.events.push(Event {
                node,
                kind: EventKind::KeyUp { key, modifiers },
            });
        }
        if name == "space" {
            if let Some(node) =
                self.focus.space.take().filter(|&id| {
                    self.focus.target == Some(id) && tree.get(id).is_some_and(activates)
                })
            {
                self.focus.events.push(Event {
                    node,
                    kind: Self::activation(tree, node),
                });
            }
            self.keyboard_pressed(tree);
        }
    }

    fn keyboard_pressed(&mut self, tree: &Tree) {
        let mut pending = Pending::default();
        let mut effect = Effect::default();
        self.set_pressed(
            tree,
            self.pointer.press.or(self.focus.space),
            &mut pending,
            &mut effect,
        );
        self.settle(tree, &pending, &mut effect);
    }
}

/// The platform cancel bindings share modifier rules across every blocking layer:
/// a plain Escape, or Command-period with no Control, Option or Function.
fn layer_cancel(name: &str, modifiers: Modifiers) -> bool {
    match name {
        "escape" => plain(modifiers),
        "." => {
            modifiers.platform
                && plain(Modifiers {
                    platform: false,
                    ..modifiers
                })
        }
        _ => false,
    }
}
