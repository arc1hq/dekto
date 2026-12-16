# Focus

The shared native focus mechanism, in `retained/focus.rs` (`Renderer::pointer_focus`),
`retained/focus/traversal.rs` (`Renderer::group_entry`), `retained/focus/group.rs`
(`Renderer::group_key`, `Renderer::grid_destination`), the key router in
`retained/focus/keys.rs`, the default button in `retained/focus/default_button.rs`, the
commit's focus requests in `retained/focus_request.rs`,
`retained/a11y/actions.rs` (`accessibility_click`) and the accessibility snapshot in
`retained/a11y.rs`, whose semantics tests are in `retained/a11y/semantics_tests.rs`.
A component's own focus look and keys stay in its doc, for example
[date picker](date-picker.md) and [stepper](stepper.md).

## Focus groups are one Tab stop

A View with `focus_group` is one native Tab stop. Entry picks, in this order:

1. The declared entry cell, if the group declares `focus_entry` and that cell has a
   stop (see [Declared entry cell](#declared-entry-cell)).
2. The first eligible stop that declares `checked: true` or `selected: true`, in
   forward tree order. Shift+Tab uses forward order here too.
3. Otherwise the first member for Tab and the last member for Shift+Tab.
4. An empty group is skipped, or focuses itself when its own `focusable` is true.

Hidden subtrees, closed layers, natively concealed nodes (a collapsed split pane, a
toolbar member hidden by overflow) and unfocusable members are skipped. A focus target
that native layout conceals is cleared, except that a toolbar overflow decision hands it
to the bar's » or back to its last item ([toolbar](toolbar.md#overflow)). `Toolbar`'s »
is a focusable `button`, the last cell of the bar's manual group, so Left and Right reach
it from the last shown item and Enter or Space opens its menu (Enter only where no
[default button](#the-default-button) takes it). A nested group is
one stop whose own selection is resolved only when entry reaches it. Tab from any
member leaves its outermost group within the current blocking scope, with no JS
round trip. One link walk serves nodes and group stops alike. Modal initial focus, tab-popover initial focus and pending
List-row search use the same entry rule; menu navigation keeps its own node walk, and
pointer and accessibility focus can still target single members.

Entry visits mounted nodes only, so it cannot find a checked member in an unmounted
List row. The selection scan and the fallback scan each visit a group's stops at most
once, nested groups are resolved only during fallback, start normalisation walks the
ancestors once, and leaving a group skips its subtree. Entry is therefore linear in
the mounted subtree size; `tests::focus_group::thousand_member_entry_and_exit_have_linear_visit_counts`
bounds it over 1,000 members.

## Declared entry cell

A group View may declare `focus_entry` (protocol v52), the position of one of its
direct children. Hidden children and children with no stop still count as positions.
`declared_entry` tries that cell first, for Tab and Shift+Tab alike, and takes its stop
the way a grid takes a cell's stop (`cell_stop`): the cell itself, a nested group's
entry, or the first stop inside it in forward pre-order. A position past the last
child, or a cell with no stop (hidden, unfocusable, closed, passive), yields nothing,
and the selection rule decides unchanged. Every entry path uses it: Tab, Shift+Tab, a
scope that is itself a group, modal initial focus, and an arrow onto a nested group.

`group_entry` reads the declaration once per entry. An undeclared group costs no extra
visit; a declared one costs one visit per sibling hop plus the cell's stop walk, linear
in the position. `tests::focus_entry::an_undeclared_group_costs_exactly_the_selection_walk_and_a_declared_one_its_position`
pins 2 visits for a 1,000-member group selected first and 1,001 for one selected last.
Plain sibling Tab (`tab_from`, `next`, `previous`, `can_focus`) never reaches
`group_entry`.

A change to `focus_entry` sets the existing `NodeChange::focus_group` bit, because the
32-byte change record has no free bit. Its consumers, the cached accessibility snapshot
rebuild and the selected-style ownership of the group's cells (re-owned once, O(cells)),
never run per frame and invalidate neither layout nor paint. The calendar is the one
user. Why it is a group-level position and not a per-cell flag:
[CAL-ENTRY](../../decisions/CAL-ENTRY.md).

## Arrow keys and automatic activation

Declared groups take Left/Right for `horizontal`, Up/Down for `vertical`, and all four
for `both`. Home/End go to the first or last eligible stop in every orientation.
Repeated key-downs navigate and Shift takes part; Control, Alt, platform and function
modifiers bypass group navigation. A key on an axis the group does not accept bubbles to
the first accepting ancestor group within the blocking scope. A nested group is one stop
and resolves its own entry when an arrow lands on it. TextInput, Slider and Stepper keep
their editing keys (`is_editing_control`), and menu type-ahead and menu navigation run
first. Arrows wrap only when the group declares `wrap`; at a no-wrap edge the key is
consumed without a move or an activation. A move sets focus-visible and requests scroll
reveal.

With `activation: "automatic"` a move posts exactly key_down(old), blur(old),
focus(new), press(new). The press is posted only when the destination is pressable and
is not an editing control; on a toolbar's » it is `toolbar_overflow`, as at every press
site ([toolbar](toolbar.md#overflow)). Key-up keeps the original key-down
target. The consumed-key branch skips Slider and input defaults and stops GPUI
propagation, so a group key that lands on a Slider cannot also adjust its value.

Navigation and activation need no JS responder. One ancestor walk plus one stop scan
(nested entry scans are disjoint) keeps per-key work linear.
`render_timing --group-keys-only` (Home/End) and `--group-tab-only` (entry and exit)
time production dispatch at 10, 100 and 1,000 members; the timings are informational
and the test visit counts are the bound.

## Grid groups

A `focus_group` with `columns` (protocol v47) is a grid, always with orientation
`both`. Its cells are the group's direct children, counted as positions even when
hidden or without a stop. `group_key` keeps the node its walk up to the group came
from, which is the current cell. `grid_destination` handles the four arrows; Home/End
fall through to `group_destination` unchanged.

The target is `columns` cells away for Up/Down and one cell for Left/Right, reached by
sibling steps and probed with `cell_stop`. A target past the grid's ends consumes the
key without a move, because the cells between would be a sideways move in the row
(Mar 3 Up would land on Mar 1). A target inside the grid with no stop walks back towards
the current cell and takes the first cell that has one, as AppKit clamps (DP-0); if
none has one, the key is still consumed and focus stays. Only Left/Right from the first
or last cell wrap, and only with `wrap` (`grid_wrap`).

Every sibling step and probe is counted in `focus.visits`.
`tests::focus_group::grid_navigation_visits_are_linear_in_columns` bounds a key at
4 × (`columns` + depth) visits over 1,000 cells, sparse grids included.
`render_timing --calendar-keys-only` (`gate_grid_key`) gates the same bound (depth 3)
and one drawn frame per key on a 42-cell grid and on 1,000-cell grids of 7 and 100
columns.

## Focus-group accessibility

A published node with `focus_group.orientation` `"horizontal"` or `"vertical"` carries
that AccessKit orientation; `"both"` and an absent group leave it unset. This runs on
the common realised and estimated node semantics path, so it covers groups in List rows
outside the layout window. The focus declaration infers no accessibility role. A
focus-group-only patch invalidates the snapshot through `NodeChange::focus_group` in
the renderer's live-change invalidation and does no style conversion, paint, layout write or text work; replacing or resetting the
orientation rebuilds the snapshot, so no old orientation survives in the quiet-frame
cache (`retained::a11y` test `focus_group_only_patches_rebuild_only_the_cached_snapshot`).

The pinned macOS adapter (`accesskit_macos-0.26.3/src/node.rs`) maps RadioGroup to
AXRadioGroup (line 147), RadioButton to AXRadioButton (57), TabList to AXTabGroup (166)
and Tab to AXRadioButton (165) with subrole AXTabButton (276). AXValue reads `toggled`
for a radio's checked state (324–326) and `selected` for a tab (327–331). Orientation
maps to AXOrientation (610–619); `accesskit_consumer-0.38.0/src/node.rs:570–578`
supplies horizontal for a TabList with no orientation, so a TabList under `both` reads
horizontal and other roles read unknown. The adapter reads neither `position_in_set`,
`size_of_set` nor the `radio_group` relation, and Dekto publishes none of them.

Radio and tab items must declare their accessible labels: the consumer does not derive
them from contents. `retained::a11y::semantics_tests` test
`focus_groups_publish_radio_checked_and_tab_selected_through_the_consumer` covers both
role pairs, all three orientations, checked or selected state and child order.

## Focus requests

A commit's `focus` ops ([CTL-1](../../decisions/CTL-1.md)) arrive in
`ChangeSet::focuses`, in op order and only for this window's elements.
`Renderer::settle_commit_focus` carries them out where `Renderer::apply` settles layer
focus, after the whole batch, and moves focus at most once:

1. Start from the layer rule's choice if a blocking layer opened or closed, else from the
   current target.
2. `fold` carries out the requests in order. `focused: true` gives focus to its target if
   that is eligible. `focused: false` takes it from its target if that has it. `fold`
   reads from the back, because only the last eligible `focused: true` and the blurs
   after it can matter, and judges each element at most once.
3. If any request took effect, `move_focus` makes the one change. If none did, the layer
   rule's choice is applied as without requests.

A commit without requests takes `settle_modal_focus`, as before.

| Target                                                                      | Result                                           |
| --------------------------------------------------------------------------- | ------------------------------------------------ |
| Hidden, under a hidden ancestor, or detached                                | ignored                                          |
| Not `focusable`, a disabled Stepper, or inline Text                         | ignored                                          |
| A passive popover or anything inside one; a toolbar item overflow concealed | ignored                                          |
| Behind an open modal, sheet or blocking popover                             | ignored; focus stays in the layer                |
| In a closed or closing modal or sheet                                       | ignored                                          |
| Shown or made focusable later in the same batch                             | focused                                          |
| In another window                                                           | that window's focus changes; no window is raised |
| Destroyed in the same batch                                                 | core drops the request                           |

A refused request is silent. Eligibility is Tab's: `eligible` plus no passive popover on
the ancestor path, which `eligible` does not see because Tab never descends into one.

- **Layers.** A request in the commit that opens a layer (`autoFocus`) replaces the
  layer's own choice before any event is posted, so JS sees one blur and one focus. The
  layer saved its return target before that, so closing it restores focus as ever. A
  request in the closing commit replaces the returned focus.
- **Focus-visible.** The new target keeps the look of the focus it replaces. With nothing
  focused, it shows only if the last input was a key. A text field shows its ring, and a
  text area its `focusStyle`, anyway. Asking for the element that focus was going to anyway
  changes nothing about its look.
- **Reveal.** The target scrolls into view in every scroll ancestor, also when it had
  focus already. An ancestor View that the same commit asks to scroll stays where that
  request puts it ([scroll-view.md](scroll-view.md#requests-and-reveals)).
- **List holds.** A list that is still settling a programmatic scroll goes on, unless the
  target is inside it. Every other focus change ends all holds. When one commit scrolls a
  list and requests focus for one of its rows, the scroll starts no hold
  (`WaitingScroll::holds`), so that row ends up in view.
- **Tab.** A request that takes effect replaces a Tab that waits for its row. A date field
  it focuses starts at its first segment, also when that Tab was a Shift-Tab.
- **Composition.** `settle_history` runs after every commit, so a request that takes focus
  from a field, `secure` or not, commits its marked text and ends the platform session,
  as Tab does.
- **Pointer.** A press held on a passive popover keeps focus against pointer rules only. A
  requested blur still happens.
- **Windows.** In a window that is not key the target changes and its ring waits for
  activation.

The events of one commit reach JS in this order: text, slider and selection replies, then
`request_close` of a popover the commit invalidated, then `blur`, then the `request_close`
of a combobox popup the blur closed, then `focus`, then the `change_text` of a composition
the blur ended. A second window's events come after the main window's.

## Assistive press focuses its target

An AccessKit Click on a `press` node that can take focus (focusable, shown, in the
current focus scope) moves focus to it before the press is queued.
`accessibility_click` calls the pointer path itself, `Renderer::pointer_focus`, with
the target as the hit, so eligibility, the single blur and focus pair, and leaving
focus-visible off are the pointer's own rules. The blur and focus events queue before
`press` in the same ordered queue, so when JS opens a popover from that press,
`prepare_modal_focus` records the pressed node as the return target and closing returns
focus there (`tests::accessibility::click_opening_a_menu_makes_its_trigger_the_return_focus_target`,
the MENU-S10 defect).

A `focusable: "keyboard"` target is focused as well, though the pointer would leave the
focus alone. `accessibility_click` sees `PointerFocus::Keep` and moves the focus itself.
Picker's trigger is such a node, and without this MENU-S10 would be back: an assistive
press on one Picker with focus on another would return to the wrong one
(`tests::accessibility::click_opening_a_menu_returns_focus_to_a_keyboard_only_trigger`).

A `press` node that cannot take focus leaves focus where it is. A TextInput takes
keyboard-visible focus with reveal. Slider and Stepper Click is not a press.
Revalidation (`actionable`) is unchanged. The Click does not set the last input to
Pointer (`focus.last_input`), so a newly opened menu's initial focus still follows what
the user last did.

## Primary presses without a focus destination

`pointer_focus_target` walks up from the hit and answers one of three things:
`PointerFocus::Take` for the first eligible `focusable: true` node, `Keep` when it meets an
eligible `"keyboard"` node first, and `Unclaimed` at the root. Only `Take` moves the focus.

`"keyboard"` ([HUE-1](../../decisions/HUE-1.md)) is what Dekto's button-like controls
declare: Button, Checkbox, Switch, RadioGroup, SegmentedControl, Tabs' bar, Picker's trigger,
DisclosureGroup's header, and Toolbar's items and ». A click on one leaves the caret in the
field, so a sheet, menu or popover that it opens returns the focus to the field
(`tests::sheet_focus::a_sheet_opened_by_a_click_on_a_keyboard_only_button_returns_focus_to_the_field`).
The walk ends at the node, so a Button in a focusable row does not focus the row. Every other
reader of `focusable` asks `Focusable::takes_focus`, which is true for both values. The tests
are in `tests/keyboard_focusable.rs`.

When nothing takes the focus, a
primary press keeps both the current focus target and its focus-visible state. Empty
background, hover-only Views and unfocusable press targets therefore emit no Blur or
Focus and do not restyle the retained focus. The last input still becomes Pointer, and
pending Tab traversal and focus reveal are cancelled.

Two native selection gestures take the responder explicitly, and an eligible hit
ancestor wins over both. A valid selectable-Text start clears retained focus, so Text
Copy, Select All and active emphasis work; invalid or occluded Text hits never take the
responder. It does so inside a `"keyboard"` node too: ⌘C must reach the selection the user
sees, not a field. Dekto's own controls have `press`, which starts no selection.
A selectable-list row or background found only by geometry focuses its
eligible list when the hit is `Unclaimed`; an ineligible list keeps the prior focus. A press
on a `"keyboard"` node in a row still selects the row.

Modal restoration, explicit accessibility Blur, focus invalidation, context presses,
popover dismissal and divider drags keep their own rules. Presses still settle
composition before dispatch, also one that keeps the focus, so `onPress` reads the settled
text (`tests::composition::a_press_on_a_keyboard_only_button_commits_the_mark_and_keeps_the_focus`).
A SearchField cancel press keeps the field's focus and
edit routing ([search field](search-field.md)). Apps that relied on a background click
to blur and commit an edit must use an explicit commit action, a blur by
[focus request](#focus-requests), or move focus to an eligible responder; there is no
wire prop for this.

## The default button

Enter presses a Button with `isDefault` also while another control has the focus, and Space
presses the focused one, as AppKit has it; the order is in
[protocol](../../protocol.md#default-button) ([HUE-1](../../decisions/HUE-1.md)).
`Handler::DefaultButton` comes right before `Handler::Activation` in the key router and consumes
the key it presses with, so the focused control gets no press. It consumes the key as well when a
default button is shown but none can be pressed: a Return that saves and so disables OK must not
cancel the sheet when it is struck again. It does so only for a focused node that Activation would
press. Without any default button the key goes on to Activation. The handler has to ask about some
claims itself (`keeps_enter`), because the handlers before it consume no such Enter:

| Claim                            | Why the router does not show it                                  |
| -------------------------------- | ---------------------------------------------------------------- |
| A field's line break or `submit` | The surface edits after the router ([text input](text-input.md)) |
| A composition                    | The input method ends it outside the router                      |
| A list's `onRowAction`           | JS calls it on the `key_down`                                    |
| A date field's calendar          | JS opens it on the `key_down`                                    |
| A menu item, a link              | Activation, which comes later, presses it                        |

Of the controls that Enter only presses, the last row names those that keep it
(`keeps_its_press`). Enter takes a menu's highlighted item, and Space there may belong to
type-ahead. Enter is the key of a declared `link`. A day of `DateCalendar` does not keep it: the
calendar's JS ignores the press a Return causes, and allows for a Return that causes none
([date picker](date-picker.md#keys-and-edge-paging)).

So a focused list keeps Enter once it has a cursor, also when it has no `onRowAction`, and a
focused date field always does. A list without a cursor has nothing to act on, and the button is
pressed.

`Focus::default_actions` holds the window's nodes that declare `default_action`. It is kept at
commit, from the change flag that created nodes report as well, and when a subtree is adopted
from another window. A window with none pays one emptiness test for an Enter. Otherwise one
walk over the scope finds the first button that can be pressed, or that there is only a disabled
one, and every node it reads counts in `focus_visits`. A disabled one is a View with
`default_action` and no `press`, which is what Dekto's Button sends. One that only declares itself
disabled to assistive technology but has `press` is pressed, as it is when it is focused. A hidden
one counts for nothing.
The tests are in `tests/default_button.rs`.

## The focus ring

The system's ring goes round the box of a View that declares `focus_ring`
([protocol](../../protocol.md#focus-ring)), so a control is ringed as `NSButton` is and reserves
no border for it. `paint::focus_ring::ring_target` finds that box once a frame, from the focused
node `F`, and stops at the first that answers:

1. No ring while `Focus::shows_ring_on(F)` is false: nothing focused, a click moved the focus
   there, or the window is not key. A click does show it on a text field and on a
   [day of a calendar](#after-a-click). None either while `F` has a nonempty `focus_style`, which is
   the app's own look. `F` is never behind an open sheet, which takes the focus from the page.
2. `F` is a text field: its own box, with the field's numbers
   ([text-input.md](text-input.md#focus-ring)). A multiline one has none.
3. `F` itself, when it declares `focus_ring`: a Button, a segment, a Picker, a toolbar item.
4. `F`'s first child, unless that takes the focus itself: a Checkbox's box, a Switch's track, beside
   a label that has no ring. A Button that comes first in a focusable card is no mark of the card.
5. `F`'s parent, when that is a focus group: the group, or the group's own parent. A
   DateCalendar's days are the members, and the View round their grid is AppKit's whole frame.

So at most five nodes are read, never a list of children, and the paint loop keeps the one
comparison per node it had for text fields. Slider and Stepper draw the same ring round their own
parts.

| Ring    | Outside the box | Inside it | Corner radius    | Who                                    |
| ------- | --------------- | --------- | ---------------- | -------------------------------------- |
| Control | 3 pt            | 0.5 pt    | The box's + 3    | `focus_ring`, a Slider's knob, Stepper |
| Field   | 2 pt            | 1.5 pt    | The box's + 2.75 | Text fields                            |

- **Colour.** `keyboardFocusIndicatorColor`, the system's accent-tinted colour at its own alpha,
  in every control and whatever its `color` is.
- **At a clip edge.** Where the box touches its clip (a ScrollView's edge, an
  `overflow: "hidden"` box, the window) the ring has no room outside. Each side of it that would
  be cut moves in to the clip, keeping its 3.5 pt, so the ring stays whole. A box that is itself
  cut has its ring cut with it.
- **Cost.** The ring is paint. A focus change by key sends no batch and lays nothing out, and
  costs no more with the ring than without.
- **Order.** The ring is painted after the box's children and border, under the ancestors' clip
  and below later siblings.

### After a click

AppKit rings what a click made first responder only where that is a text field or an
NSDatePicker's calendar; a click on an NSButton, NSSlider or NSStepper draws no ring (desk-23,
macOS 27.2). `shows_focus_after_a_click` says the same of the focused node, and
`Focus::shown_after_click` keeps the answer, which a focus change and every commit renew. Until
hue-12 it knew text fields only, so a click on a DateCalendar's day drew nothing.

A day of a calendar is a member of a focus group that has the role of a grid and is ringed as a
whole, by the group's `focus_ring` or its parent's (`paint::is_calendar_day`). DateCalendar
declares all of that already, so the rule needs no word on the wire. A grid whose cells have rings
of their own, and any other group, show nothing after a click. The overlay calendar of a compact
DatePicker never takes the focus, so it never has a ring.

The tests are in `tests/field_ring.rs` and `tests/focus_ring.rs`.

## Invariants

- An Enter presses at most one node: the default button, or else the focused one. While the
  default button is disabled it is neither, except for what keeps the key.
- No focus-group key, entry or activation waits on JS or reads unmounted List rows.
- Entry is linear in the mounted subtree; a declared entry is linear in its position.
- A grid key costs O(`columns`) visits, never a scan of the group.
- No group keeps state between keys: no remembered member, map or member vector.
- Tab never activates.
- One commit changes focus at most once per window, however many requests it carries.

Not verified on screen: VoiceOver and Accessibility Inspector acceptance of group
roles, orientation and labels (SEG-6), and a real VoiceOver AXPress (the tests drive
`application::accessibility_action`). Focus requests with VoiceOver, with a real input
method and in a second window (CTL-1). Return in a Dekto sheet while another button
than the default one has the focus (HUE-1).

Stage IDs: AX-PRESS-FOCUS, CTL-1, HUE-1, SEG-2, SEG-3, SEG-4, SEG-6, CAL-ENTRY, DP-0, DP-7, MENU-S10
