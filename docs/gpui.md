# GPUI reference has moved

This file used to be the GPUI upgrade map and a log of every rendering stage. Its
content now lives in:

- [gpui/README.md](gpui/README.md): the pin and citation convention, the GPUI API
  inventory, the ordered pin-upgrade checklist and the verification limits.
- [gpui/workarounds.md](gpui/workarounds.md): the numbered GPUI workarounds. "§N" and
  "workaround N" citations refer to its numbered items, which kept their numbers.
- [gpui/components/](gpui/README.md#components): one reference doc per component.
- [decisions/](decisions/README.md): short decision records, and a table of every stage
  ID cited in code with the doc that now holds it.

Stage narration, timing tables and pasted reports were dropped; they remain in git
history. To find where a former section of this file went:

| Former section                                                                            | Now in                                                                                             |
| ----------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------- |
| GPUI surface and pin upgrades                                                             | [README.md](gpui/README.md)                                                                        |
| Pin and citation convention                                                               | [README.md](gpui/README.md)                                                                        |
| API inventory                                                                             | [README.md](gpui/README.md)                                                                        |
| Workarounds and private behavior                                                          | [workarounds.md](gpui/workarounds.md)                                                              |
| Ordered pin-upgrade checklist                                                             | [README.md](gpui/README.md)                                                                        |
| Verification limits                                                                       | [README.md](gpui/README.md)                                                                        |
| macOS Reduce motion                                                                       | [components/appearance.md](gpui/components/appearance.md)                                          |
| Slider paint and pointer drag                                                             | [components/slider.md](gpui/components/slider.md)                                                  |
| Slider keys and accessibility                                                             | [components/slider.md](gpui/components/slider.md)                                                  |
| Native sticky boundary queries (SEC-4)                                                    | [components/sticky.md](gpui/components/sticky.md)                                                  |
| Fixed sticky realization and placement (SEC-5)                                            | [components/sticky.md](gpui/components/sticky.md)                                                  |
| Measured sticky realization and placement (SEC-6)                                         | [components/sticky.md](gpui/components/sticky.md)                                                  |
| Per-list placement invalidation (LBP-4)                                                   | [components/list.md](gpui/components/list.md)                                                      |
| Fixed sticky painting and input (SEC-7)                                                   | [components/sticky.md](gpui/components/sticky.md)                                                  |
| Section accessibility publication (SEC-12)                                                | [components/sticky.md](gpui/components/sticky.md)                                                  |
| Sticky-aware Tab and focus reveal (SEC-8)                                                 | [components/sticky.md](gpui/components/sticky.md)                                                  |
| Sticky section release probes (SEC-13b)                                                   | [components/sticky.md](gpui/components/sticky.md)                                                  |
| Popover layout and placement (MENU-S2)                                                    | [components/popover.md](gpui/components/popover.md)                                                |
| Enter auto-repeat (ENTER-REPEAT)                                                          | [components/button.md](gpui/components/button.md)                                                  |
| Popover blocking and light dismissal (MENU-S3)                                            | [components/popover.md](gpui/components/popover.md)                                                |
| Tooltip accessibility (TIP-T4)                                                            | [components/tooltip.md](gpui/components/tooltip.md)                                                |
| Combobox and declared value publication (PICK-P3a)                                        | [components/picker.md](gpui/components/picker.md)                                                  |
| Popover focus and menu navigation (MENU-S4)                                               | [components/popover.md](gpui/components/popover.md), [components/menu.md](gpui/components/menu.md) |
| Menu type-ahead (MENU-S5)                                                                 | [components/menu.md](gpui/components/menu.md)                                                      |
| Menu initial focus on the checked item (PICK-P3b)                                         | [components/menu.md](gpui/components/menu.md)                                                      |
| Menu gallery and fresh mount probe (MENU-S9)                                              | [components/menu.md](gpui/components/menu.md)                                                      |
| Controls retain their keys inside menus (MENU-S4b)                                        | [components/menu.md](gpui/components/menu.md)                                                      |
| Picker gallery and CPU probes (PICK-P5)                                                   | [components/picker.md](gpui/components/picker.md)                                                  |
| Menu regression fixes (MENU-FIX)                                                          | [components/menu.md](gpui/components/menu.md)                                                      |
| Context-menu input (MENU-S6)                                                              | [components/menu.md](gpui/components/menu.md)                                                      |
| Popover accessibility (MENU-S7)                                                           | [components/popover.md](gpui/components/popover.md)                                                |
| Assistive press focuses its target (AX-PRESS-FOCUS)                                       | [components/focus.md](gpui/components/focus.md)                                                    |
| Closed Picker type-select (PICK-P7)                                                       | [components/picker.md](gpui/components/picker.md)                                                  |
| Native tooltip ownership and timing (TIP-T2)                                              | [components/tooltip.md](gpui/components/tooltip.md)                                                |
| Numeric accessibility values (PB-1, protocol v26)                                         | [components/progress-bar.md](gpui/components/progress-bar.md)                                      |
| Committed menu scope and ordered anchors (MENU-FIX2)                                      | [components/popover.md](gpui/components/popover.md), [components/menu.md](gpui/components/menu.md) |
| ProgressBar component (PB-2)                                                              | [components/progress-bar.md](gpui/components/progress-bar.md)                                      |
| Selectable Text pure units and geometry (SEL-S2)                                          | [components/selectable-text.md](gpui/components/selectable-text.md)                                |
| Public native alerts (AL-3)                                                               | [components/alert.md](gpui/components/alert.md)                                                    |
| Native alert presentation (AL-2, protocol v28)                                            | [components/alert.md](gpui/components/alert.md)                                                    |
| Button component (BUTTON)                                                                 | [components/button.md](gpui/components/button.md)                                                  |
| Cancelled presses (AL-2b)                                                                 | [components/alert.md](gpui/components/alert.md)                                                    |
| Default app menu bar, Quit and Hide (MB-M0a)                                              | [components/menu-bar.md](gpui/components/menu-bar.md)                                              |
| Quit and window close with an alert sheet up (AL-5)                                       | [components/alert.md](gpui/components/alert.md)                                                    |
| Programmatic list scrolling (SC2, protocol v29)                                           | [components/list.md](gpui/components/list.md)                                                      |
| Edit menu routed to the focused TextInput (MB-M0b)                                        | [components/menu-bar.md](gpui/components/menu-bar.md)                                              |
| Window menu and native About sheet (MB-M0c)                                               | [components/menu-bar.md](gpui/components/menu-bar.md)                                              |
| Selectable Text gestures (SEL-S3)                                                         | [components/selectable-text.md](gpui/components/selectable-text.md)                                |
| JS menu declarations and window titles (MB-M2, protocol v30)                              | [components/menu-bar.md](gpui/components/menu-bar.md)                                              |
| Imperative list-scroll benchmark (SC5)                                                    | [components/list.md](gpui/components/list.md)                                                      |
| Menu bar review fixes (MB-FIX, amended v30)                                               | [components/menu-bar.md](gpui/components/menu-bar.md)                                              |
| Native window environment (H2a, protocol v31)                                             | [components/services.md](gpui/components/services.md)                                              |
| Tooltip shaping, placement and paint (TIP-T3)                                             | [components/tooltip.md](gpui/components/tooltip.md)                                                |
| Engine environment attachment (H2b, protocol v31)                                         | [components/services.md](gpui/components/services.md)                                              |
| Tooltip layers, lists and declaration costs (TIP-T5)                                      | [components/tooltip.md](gpui/components/tooltip.md)                                                |
| Selectable Text selection paint (SEL-S4)                                                  | [components/selectable-text.md](gpui/components/selectable-text.md)                                |
| Tooltip ownership and memo corrections (TIP-FIX)                                          | [components/tooltip.md](gpui/components/tooltip.md)                                                |
| Explicit Clipboard and Linking services (H3b, protocol v31)                               | [components/services.md](gpui/components/services.md)                                              |
| Selectable Text keys, clipboard and Edit menu (SEL-S5)                                    | [components/selectable-text.md](gpui/components/selectable-text.md)                                |
| Native Linking (H4b, protocol v31)                                                        | [components/services.md](gpui/components/services.md)                                              |
| Focus group accessibility (SEG-4, protocol v32)                                           | [components/focus.md](gpui/components/focus.md)                                                    |
| Native Tab entry into declared focus groups (SEG-2)                                       | [components/focus.md](gpui/components/focus.md)                                                    |
| Native focus-group arrows and automatic activation (SEG-3)                                | [components/focus.md](gpui/components/focus.md)                                                    |
| Selectable Text autoscroll, lists and costs (SEL-S6)                                      | [components/selectable-text.md](gpui/components/selectable-text.md)                                |
| Selectable Text review fixes (SEL-FIX)                                                    | [components/selectable-text.md](gpui/components/selectable-text.md)                                |
| Accessibility live regions (DND-A8, protocol v33)                                         | [components/reorder-dnd.md](gpui/components/reorder-dnd.md)                                        |
| Drag-and-drop declarations (protocol v33)                                                 | [components/reorder-dnd.md](gpui/components/reorder-dnd.md)                                        |
| File drags from other apps (DND-F2, protocol v33)                                         | [components/file-drop.md](gpui/components/file-drop.md)                                            |
| Per-frame allocations of a shown selection (SEL-ALLOC)                                    | [components/selectable-text.md](gpui/components/selectable-text.md)                                |
| Dropped-file payloads and image authority (DND-F3)                                        | [components/file-drop.md](gpui/components/file-drop.md)                                            |
| Keyboard reorder announcements (DND-FIX-J)                                                | [components/reorder-dnd.md](gpui/components/reorder-dnd.md)                                        |
| Reordering list rows by pointer (DND-R4, protocol v33)                                    | [components/reorder-dnd.md](gpui/components/reorder-dnd.md)                                        |
| Native file-drag recovery (DND-FIX-N)                                                     | [components/file-drop.md](gpui/components/file-drop.md)                                            |
| Keyboard list reorder (DND-K7)                                                            | [components/reorder-dnd.md](gpui/components/reorder-dnd.md)                                        |
| Reorder drag preview (DND-R5, protocol v33)                                               | [components/reorder-dnd.md](gpui/components/reorder-dnd.md)                                        |
| Reorder auto-scroll (DND-R6)                                                              | [components/reorder-dnd.md](gpui/components/reorder-dnd.md)                                        |
| Reorder review fixes (DND-FIX-K)                                                          | [components/reorder-dnd.md](gpui/components/reorder-dnd.md)                                        |
| System selection colours (SEL-COLOR)                                                      | [components/appearance.md](gpui/components/appearance.md)                                          |
| Popover component (POP-1)                                                                 | [components/popover.md](gpui/components/popover.md)                                                |
| DisclosureGroup component (DISC-1)                                                        | [components/disclosure-group.md](gpui/components/disclosure-group.md)                              |
| Tabs component (LS-8, protocol v34)                                                       | [components/tabs.md](gpui/components/tabs.md)                                                      |
| Native pointer list selection (LS-3, protocol v34)                                        | [components/list-selection.md](gpui/components/list-selection.md)                                  |
| Keyboard list selection (LS-4, protocol v34)                                              | [components/list-selection.md](gpui/components/list-selection.md)                                  |
| List selection accessibility (LS-6, protocol v34)                                         | [components/list-selection.md](gpui/components/list-selection.md)                                  |
| Reorder preview follow-ups (DND-R5b)                                                      | [components/reorder-dnd.md](gpui/components/reorder-dnd.md)                                        |
| SplitView component (SV-6, protocol v35)                                                  | [components/split.md](gpui/components/split.md)                                                    |
| Split pane layout (SV-3)                                                                  | [components/split.md](gpui/components/split.md)                                                    |
| Split dividers and drags (SV-4)                                                           | [components/split.md](gpui/components/split.md)                                                    |
| Primary presses without a focus destination                                               | [components/focus.md](gpui/components/focus.md)                                                    |
| Split events and accessibility (SV-5)                                                     | [components/split.md](gpui/components/split.md)                                                    |
| Outline structural keyboard intents (O-N1, protocol v36)                                  | [components/outline.md](gpui/components/outline.md)                                                |
| Outline accessibility schema (O-A1, protocol v36)                                         | [components/outline.md](gpui/components/outline.md)                                                |
| Redraw requests at native state changes                                                   | [components/paint-loop.md](gpui/components/paint-loop.md)                                          |
| Native list selection paint (LS-5, protocol v34)                                          | [components/list-selection.md](gpui/components/list-selection.md)                                  |
| Node-keyed hashing on the list commit path (GPUI-NODEHASH)                                | [components/list.md](gpui/components/list.md)                                                      |
| Sheet lifecycle and blocking (SH-2)                                                       | [components/sheet.md](gpui/components/sheet.md)                                                    |
| Sheet layout, placement and paint (SH-3)                                                  | [components/sheet.md](gpui/components/sheet.md)                                                    |
| Sheet accessibility and the Close Window gate (SH-4)                                      | [components/sheet.md](gpui/components/sheet.md)                                                    |
| Sheet close button (SH-5)                                                                 | [components/sheet.md](gpui/components/sheet.md)                                                    |
| Outline gutter, disclosure triangles and their pointer slot (O-N2, protocol v37)          | [components/outline.md](gpui/components/outline.md)                                                |
| Root layer order at commit (LAYER-ORDER)                                                  | [components/window.md](gpui/components/window.md)                                                  |
| Sheet on-screen follow-ups (SH-8)                                                         | [components/sheet.md](gpui/components/sheet.md)                                                    |
| Native Stepper input and repeat ownership                                                 | [components/stepper.md](gpui/components/stepper.md)                                                |
| Stepper accessibility (ST-5)                                                              | [components/stepper.md](gpui/components/stepper.md)                                                |
| Native Stepper geometry and paint (ST-4)                                                  | [components/stepper.md](gpui/components/stepper.md)                                                |
| Table column mirror (TB-2)                                                                | [components/table.md](gpui/components/table.md)                                                    |
| Table accessibility (TB-5)                                                                | [components/table.md](gpui/components/table.md)                                                    |
| Text line limits (TX-1, protocol v41)                                                     | [components/text.md](gpui/components/text.md)                                                      |
| Split drag rule and divider inset (TB-9, protocol v42)                                    | [components/split.md](gpui/components/split.md)                                                    |
| Native titlebar launch option                                                             | [components/window.md](gpui/components/window.md)                                                  |
| Window-drag press claim (TL-3)                                                            | [components/window.md](gpui/components/window.md)                                                  |
| Passive popovers                                                                          | [components/popover.md](gpui/components/popover.md)                                                |
| Combobox keys                                                                             | [components/combobox.md](gpui/components/combobox.md)                                              |
| Toolbar in the gallery                                                                    | [components/toolbar.md](gpui/components/toolbar.md)                                                |
| Combobox pointer                                                                          | [components/combobox.md](gpui/components/combobox.md)                                              |
| Combobox accessibility                                                                    | [components/combobox.md](gpui/components/combobox.md)                                              |
| ComboBox (JS)                                                                             | [components/combobox.md](gpui/components/combobox.md)                                              |
| SearchField (JS): frame and bezel (SF-1)                                                  | [components/search-field.md](gpui/components/search-field.md)                                      |
| Text-field focus ring (TI-1)                                                              | [components/text-input.md](gpui/components/text-input.md)                                          |
| Disabled controls and window drag (TL-9)                                                  | [components/window.md](gpui/components/window.md)                                                  |
| Date field paint                                                                          | [components/date-picker.md](gpui/components/date-picker.md)                                        |
| Grid focus groups                                                                         | [components/focus.md](gpui/components/focus.md)                                                    |
| Date field keys                                                                           | [components/date-picker.md](gpui/components/date-picker.md)                                        |
| Date calendar                                                                             | [components/date-picker.md](gpui/components/date-picker.md)                                        |
| Date field accessibility                                                                  | [components/date-picker.md](gpui/components/date-picker.md)                                        |
| DatePicker costs                                                                          | [components/date-picker.md](gpui/components/date-picker.md)                                        |
| Paint-loop regression PF-1                                                                | [decisions/PF-1.md](decisions/PF-1.md), [components/paint-loop.md](gpui/components/paint-loop.md)  |
| Overlay scroll indicators hide at rest (SC-1)                                             | [components/scroll-indicator.md](gpui/components/scroll-indicator.md)                              |
| Native chevron mark (CHEV-1, protocol v50)                                                | [components/chevron.md](gpui/components/chevron.md)                                                |
| Initial window activation (INACT-1)                                                       | [components/window.md](gpui/components/window.md)                                                  |
| Default text ink (DARK-TEXT-1, protocol v51)                                              | [components/text.md](gpui/components/text.md)                                                      |
| No scroller flash when a scroll area first appears (SC-2)                                 | [components/scroll-indicator.md](gpui/components/scroll-indicator.md)                              |
| Window background follows the appearance (DARK-TEXT-2)                                    | [components/appearance.md](gpui/components/appearance.md)                                          |
| Quit Apple Event hook (QUIT-1)                                                            | [components/window.md](gpui/components/window.md)                                                  |
| A passive popover occludes what lies under it (POP-HIT, CUA-5 C5-1)                       | [components/popover.md](gpui/components/popover.md)                                                |
| Date-arrow chevrons carry NSDatePicker's ink (DP-FIX-7)                                   | [components/date-picker.md](gpui/components/date-picker.md)                                        |
| Calendar focus never rests on a grey day (CAL-GREY)                                       | [components/date-picker.md](gpui/components/date-picker.md)                                        |
| TextInput value ink is the label colour; the gallery follows the appearance (DARK-TEXT-3) | [components/text-input.md](gpui/components/text-input.md)                                          |
| Paint-loop regression PF-2                                                                | [decisions/PF-2.md](decisions/PF-2.md), [components/paint-loop.md](gpui/components/paint-loop.md)  |
| TextInput insertion point and native blink (CARET-1)                                      | [components/text-input.md](gpui/components/text-input.md)                                          |
| Chevron boxes on AppKit's pixel positions (CHEV-ALIGN)                                    | [components/chevron.md](gpui/components/chevron.md)                                                |
| Declared focus-group entry (CAL-ENTRY, protocol v52)                                      | [components/focus.md](gpui/components/focus.md)                                                    |
| Picker and Menu follow the appearance (PICKER-DARK)                                       | [components/picker.md](gpui/components/picker.md), [components/menu.md](gpui/components/menu.md)   |
| Dark fills and inks, second pass (DARK-POLISH)                                            | [components/appearance.md](gpui/components/appearance.md)                                          |
| Toolbar inactive dimming (TL-5, protocol v53)                                             | [components/toolbar.md](gpui/components/toolbar.md)                                                |
| Paint-loop regression PF-3                                                                | [decisions/PF-3.md](decisions/PF-3.md), [components/paint-loop.md](gpui/components/paint-loop.md)  |
