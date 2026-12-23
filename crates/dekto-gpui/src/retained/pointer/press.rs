//! The press walk: every mouse button press-down the surface receives enters
//! [`Surface::press_down`], which hands it to the claimants of [`PRESS`] in order. The
//! order is behaviour: a claimant that ends the walk hides the press from every later
//! one, and the later ones that run see what the earlier ones did (focus moved, a
//! composition committed), so each claimant's place is explained on its [`Claimant`]
//! variant.
use crate::application::Surface;
use crate::retained::{
    LayerPress, first_click::command_alone, focus::LastInput, stepper::StepperPress, window_drag,
};
use dekto_core::Event;
use gpui::{App, Context, MouseButton, MouseDownEvent, Window};

/// One step of the press walk. [`PRESS`] gives the order.
#[derive(Clone, Copy)]
enum Claimant {
    /// A press outside the topmost popover asks it to close, and one on a popover's
    /// padding or before a new blocking layer has painted is absorbed; either ends the
    /// walk, for any button. First, because a layer's light dismiss sees the press
    /// before anything under it. A primary press here clears the text selection, and
    /// one that dismissed may go on to claim a window move, as a press that closes a
    /// transient `NSPopover` can (TL-0).
    Layer,
    /// A secondary press, or Control and the primary button as macOS treats it, asks
    /// for a context menu and ends the walk: it never presses, focuses or moves a caret.
    ContextMenu,
    /// Any other button that is not the primary one ends the walk and drains no events.
    OtherButton,
    /// A primary press on a `window_drag` View or the titlebar strip claims a window
    /// move and ends the walk. After the two button filters, so only a primary press
    /// without Control reaches it. Before every press step, so a claim takes no press,
    /// focus, caret, selection or drag, and leaves a composition alone, as a click on
    /// `AppKit`'s titlebar does.
    WindowMove,
    /// A first click on a control that `AppKit` gives none only brings the window forward, a
    /// Command-click in a calendar behind only gives it the focus, one behind on no control
    /// does nothing, and one on a column's title does nothing in any window; each ends the
    /// walk. After `WindowMove`, as a titlebar behind moves its window, and before every step
    /// that does something in the content. Only the Command-clicks run `Commit`.
    FirstClick,
    /// Commits the composition, then a date field's pending digits, and never ends the
    /// walk. `AppKit` offers the click to the input context first, so the input method
    /// may already have committed. Before every step that can move focus or a caret.
    Commit,
    /// A press on a divider band starts a divider drag and ends the walk: it focuses,
    /// presses, selects and arms nothing.
    Divider,
    /// A press on an outline disclosure slot focuses its list, posts the disclosure and
    /// ends the walk. After `Divider`, which takes any press on a band, and before
    /// `Press`, so a slot press marks no press and arms no gesture.
    Disclosure,
    /// A press on a Stepper takes it whole and ends the walk, before ancestor press
    /// activation and list gestures could begin. A date field's text press still
    /// presses its pressable ancestors, so a `calendarOverlay` anchor opens on release,
    /// but starts no input caret, text selection, slider, list or reorder gesture.
    Stepper,
    /// Presses the node a release would deliver to and moves focus. Never ends the
    /// walk. First of the ordinary steps, so a press focuses an input and places its
    /// caret in one gesture.
    Press,
    /// Places the focused input's caret, unless a Command-press leaves it, and claims its
    /// drag. Never ends the walk.
    Input,
    /// Starts a text selection on selectable Text, or clears the selection. Never ends
    /// the walk.
    Text,
    /// Jumps a slider's value to the pointer and claims its drag. Never ends the walk.
    /// After focus moved, so its `slide_start` follows the focus events.
    Slider,
    /// Applies the list selection policy to a row press. Never ends the walk.
    ListSelection,
    /// Arms a reorder press in a reorderable row. Never ends the walk. Last, so an
    /// input or slider keeps its drag.
    Reorder,
}

/// The claimants, in order; the first that ends the walk is the last to see the press.
const PRESS: [Claimant; 15] = [
    Claimant::Layer,
    Claimant::ContextMenu,
    Claimant::OtherButton,
    Claimant::WindowMove,
    Claimant::FirstClick,
    Claimant::Commit,
    Claimant::Divider,
    Claimant::Disclosure,
    Claimant::Stepper,
    Claimant::Press,
    Claimant::Input,
    Claimant::Text,
    Claimant::Slider,
    Claimant::ListSelection,
    Claimant::Reorder,
];

/// Whether a claimant ended the walk, and with what for JS.
enum Step {
    Next,
    /// Ends the walk; the surface's queued events are delivered.
    Done,
    /// Ends the walk with no events delivered: they stay queued for the next delivery.
    Quiet,
}

impl Surface {
    /// Arms the Stepper and tooltip wakes after pointer input, whose state either may
    /// have changed.
    pub(crate) fn arm_pointer_timers(&mut self, cx: &mut Context<Self>) {
        self.arm_stepper_timer(cx);
        self.arm_tooltip_timer(cx);
    }

    /// A button press-down. In order:
    ///
    /// 1. Any press ends a file drag (a real press means none is over the window, even
    ///    if its end never reached this surface), a reorder gesture (a secondary press
    ///    cancels a drag, a primary one means its release never arrived), a window-move
    ///    arm and a list-selection press, and hides the tooltip.
    /// 2. The [`PRESS`] claimants, until one ends the walk.
    /// 3. When none did: the date timer is re-armed, since the press committed any
    ///    pending digits.
    ///
    /// Returns the events to deliver once the surface's lease ends.
    pub(crate) fn press_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Event> {
        self.renderer.end_file_drag(self.tree(cx));
        self.renderer.cancel_reorder();
        self.renderer.tooltip_press();
        self.arm_pointer_timers(cx);
        cx.notify();
        if matches!(event.button, MouseButton::Left | MouseButton::Right) {
            self.renderer.focus.last_input = LastInput::Pointer;
        }
        self.renderer.disarm_window_drag();
        // Every early end of the walk cancelled it, and the list-selection step did first.
        self.renderer.cancel_selection_press();
        for claimant in PRESS {
            match self.run_claimant(claimant, event, window, cx) {
                Step::Next => {}
                Step::Done => return self.renderer.focus_events(),
                Step::Quiet => return Vec::new(),
            }
        }
        self.arm_date_timer(cx);
        cx.notify();
        self.renderer.focus_events()
    }

    /// Runs one claimant; returns whether it ended the walk.
    fn run_claimant(
        &mut self,
        claimant: Claimant,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Step {
        let position = event.position;
        let end_if = |ends: bool| if ends { Step::Done } else { Step::Next };
        match claimant {
            Claimant::Layer => self.layer_press(event, window, cx),
            Claimant::ContextMenu => {
                if event.button == MouseButton::Right
                    || (event.button == MouseButton::Left && event.modifiers.control)
                {
                    self.renderer.context_press(self.tree(cx), position);
                    return Step::Done;
                }
                Step::Next
            }
            Claimant::OtherButton => {
                if event.button == MouseButton::Left {
                    Step::Next
                } else {
                    Step::Quiet
                }
            }
            Claimant::WindowMove => {
                let press = window_drag::Press::new(self, window, event.click_count, false);
                end_if(
                    self.renderer
                        .claim_window_drag(self.tree(cx), position, press),
                )
            }
            Claimant::FirstClick => {
                let is_key = self.is_key;
                let refused = self
                    .renderer
                    .refuse_click(self.tree(cx), event, || is_key(window));
                if refused && command_alone(event.modifiers) {
                    // `AppKit` gives the control this click, so it commits as any other does.
                    self.run_claimant(Claimant::Commit, event, window, cx);
                }
                end_if(refused)
            }
            Claimant::Commit => {
                self.commit_composition(cx);
                // The steps that end the walk below still repaint the committed segment.
                if self.lease(cx, |renderer, core, _| renderer.press_date(&mut core.tree)) {
                    cx.notify();
                }
                Step::Next
            }
            Claimant::Divider => end_if(self.renderer.press_divider(self.tree(cx), position)),
            Claimant::Disclosure => end_if(self.renderer.press_disclosure(
                self.tree(cx),
                position,
                event.modifiers.alt,
            )),
            Claimant::Stepper => self.stepper_press(event, cx),
            Claimant::Press => {
                self.renderer.press(self.tree(cx), position);
                Step::Next
            }
            Claimant::Input => {
                let (clicks, modifiers) = (event.click_count, event.modifiers);
                if self.lease(cx, |renderer, core, _| {
                    let text = window.text_system();
                    renderer.press_input(&mut core.tree, position, clicks, modifiers, text)
                }) {
                    window.invalidate_character_coordinates();
                }
                Step::Next
            }
            Claimant::Text => {
                self.renderer.press_text(
                    self.tree(cx),
                    position,
                    event.click_count,
                    event.modifiers.shift,
                    window.text_system(),
                );
                Step::Next
            }
            Claimant::Slider => {
                self.lease(cx, |renderer, core, _| {
                    renderer.press_slider(&mut core.tree, position)
                });
                Step::Next
            }
            Claimant::ListSelection => {
                self.lease(cx, |renderer, core, _| {
                    renderer.press_list_selection(&mut core.tree, event);
                });
                Step::Next
            }
            Claimant::Reorder => {
                self.renderer.arm_reorder(self.tree(cx), position);
                Step::Next
            }
        }
    }

    /// [`Claimant::Layer`].
    fn layer_press(&mut self, event: &MouseDownEvent, window: &Window, cx: &App) -> Step {
        let Some(consumed) = self.renderer.consume_layer_press(event.position) else {
            return Step::Next;
        };
        let primary = event.button == MouseButton::Left && !event.modifiers.control;
        if primary {
            self.renderer.clear_text_selection();
        }
        if primary && consumed == LayerPress::Dismissed {
            let press = window_drag::Press::new(self, window, event.click_count, true);
            self.renderer
                .claim_window_drag(self.tree(cx), event.position, press);
        }
        Step::Done
    }

    /// [`Claimant::Stepper`].
    fn stepper_press(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) -> Step {
        let now = cx.background_executor().now();
        let stepper = self.lease(cx, |renderer, core, _| {
            let stepper = renderer.press_stepper(&mut core.tree, event.position, now);
            if stepper == StepperPress::DateText {
                renderer.press(&core.tree, event.position);
            }
            stepper
        });
        if stepper == StepperPress::None {
            return Step::Next;
        }
        self.arm_stepper_timer(cx);
        self.deliver_frame_output(cx);
        cx.notify();
        Step::Done
    }
}
