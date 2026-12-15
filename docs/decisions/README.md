# Decisions and stage IDs

Each file here is a short decision record: the context, the decision, why, and what the
code must keep doing. A file is named after the stage ID that code comments cite for
that decision (`PF-2.md` for `(PF-2)`), or after a short name when no stage ID exists.
The current behaviour itself is described in [../gpui/](../gpui/README.md); these
records explain why it is that way.

## Records

| Record                                  | Decision                                                                      |
| --------------------------------------- | ----------------------------------------------------------------------------- |
| [RETAINED-ELEMENT](RETAINED-ELEMENT.md) | One retained custom element with persistent layout draws each window          |
| [LIST-WINDOW](LIST-WINDOW.md)           | JS mounts only the List rows near the viewport, through coarse range requests |
| [FRAME-REQUEST](FRAME-REQUEST.md)       | Each frame-demand source requests at most one frame per drawn frame           |
| [PF-1](PF-1.md)                         | Pin the paint loop's inlining by attribute, not by codegen-unit luck          |
| [PF-2](PF-2.md)                         | Borrow the scroll state in `record_input`                                     |
| [PF-3](PF-3.md)                         | Spawn the caret-settings task from its own module                             |
| [PF-4](PF-4.md)                         | One codegen unit per module for dekto-gpui release builds                     |
| [PF-5](PF-5.md)                         | Every function starts on a 64-byte boundary                                   |
| [TL-5](TL-5.md)                         | Inactive-window style is a declared overlay, merged just above `style`        |
| [QUIT-1](QUIT-1.md)                     | Replace AppKit's quit Apple Event handler                                     |
| [QUIT-2](QUIT-2.md)                     | The app may ask before it closes, and the person can always quit anyway       |
| [MENU-FIX2](MENU-FIX2.md)               | Consume presses while the painted popover scope is stale                      |
| [POP-HIT](POP-HIT.md)                   | A passive popover records a plain occluding box                               |
| [TIP-T3](TIP-T3.md)                     | The tooltip is drawn outside the paint op list                                |
| [CARET-1](CARET-1.md)                   | The caret toggles at half opacity instead of ramping                          |
| [CAL-ENTRY](CAL-ENTRY.md)               | Focus-group entry is a group-level position                                   |
| [EMITTER-PROPS](EMITTER-PROPS.md)       | The op emitter maps every wire prop by hand, guarded by a per-prop test       |
| [LIMIT-PINS](LIMIT-PINS.md)             | TypeScript limits and wire defaults are pinned to their Rust declarations     |
| [WIRE-ENUMS](WIRE-ENUMS.md)             | Each wire enum's spellings are written once in Rust and pinned in TypeScript  |
| [LINT-REASONS](LINT-REASONS.md)         | A lint suppression carries its reason in the attribute                        |
| [APP-FETCH](APP-FETCH.md)               | Apps get a global `fetch`, served by a second HTTP crate, `dekto-net`         |
| [NET-STREAM](NET-STREAM.md)             | A response body is read piece by piece, and a quiet stream reads on           |
| [RECONCILER-PATCH](RECONCILER-PATCH.md) | dekto-cli patches react-reconciler 0.34.0 so a run of placements is linear    |
| [MW-1](MW-1.md)                         | Several native windows in one app, as roots of one tree                       |
| [FONTS-1](FONTS-1.md)                   | Dekto checks app fonts and renames them in memory before CoreText reads them  |
| [TYPED-MODULES](TYPED-MODULES.md)       | Native modules are typed from their Rust, and checked on their worker         |
| [DLG-1](DLG-1.md)                       | Picked files are handles with rights, in the table drops already use          |
| [TRAY-1](TRAY-1.md)                     | Status items: one main-root declaration, shown by process-owned native items  |
| [NTF-1](NTF-1.md)                       | Notifications use Dekto's own adapter, only inside a `.app`, from first use   |
| [PWD-1](PWD-1.md)                       | A password field is a TextInput that native masks, and no `Debug` shows text  |
| [HOT-1](HOT-1.md)                       | Fast Refresh runs changed modules again in the running engine, in dev only    |
| [CTL-1](CTL-1.md)                       | Focus and scroll requests ride the commit's batch; native does the rest       |
| [HUE-1](HUE-1.md)                       | Controls, colours and alerts look and act as a Mac's do by default            |
| [WEB-SOCKET](WEB-SOCKET.md)             | Dekto has its own WebSocket client: pure codec and handshake, no new package  |

## Stage IDs cited in code

Code comments and tests cite the stage that introduced a rule, such as `(CAL-GREY)` or
`CUA-3 C3-2`. Every stage ID cited in `crates/`, `packages/`, `examples/` or `scripts/`
is listed here with the doc that now holds its behaviour. Component docs also end with a
`Stage IDs:` line naming every stage they absorbed.

| Stage ID      | Where                                                                                                                                                                                                           |
| ------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| C3-1          | [date-picker](../gpui/components/date-picker.md)                                                                                                                                                                |
| C3-10         | [date-picker](../gpui/components/date-picker.md)                                                                                                                                                                |
| C3-11         | [combobox](../gpui/components/combobox.md)                                                                                                                                                                      |
| C3-12         | [combobox](../gpui/components/combobox.md)                                                                                                                                                                      |
| C3-13         | [combobox](../gpui/components/combobox.md)                                                                                                                                                                      |
| C3-2          | [combobox](../gpui/components/combobox.md), [date-picker](../gpui/components/date-picker.md)                                                                                                                    |
| C3-3          | [date-picker](../gpui/components/date-picker.md), [stepper](../gpui/components/stepper.md)                                                                                                                      |
| C3-4          | [date-picker](../gpui/components/date-picker.md)                                                                                                                                                                |
| C3-5          | [date-picker](../gpui/components/date-picker.md)                                                                                                                                                                |
| C3-6          | [date-picker](../gpui/components/date-picker.md)                                                                                                                                                                |
| C3-8          | [date-picker](../gpui/components/date-picker.md)                                                                                                                                                                |
| C3-9          | [date-picker](../gpui/components/date-picker.md)                                                                                                                                                                |
| C4-1          | [date-picker](../gpui/components/date-picker.md), [stepper](../gpui/components/stepper.md)                                                                                                                      |
| C4-2          | [date-picker](../gpui/components/date-picker.md)                                                                                                                                                                |
| C4-3          | [date-picker](../gpui/components/date-picker.md)                                                                                                                                                                |
| C4-4          | [date-picker](../gpui/components/date-picker.md)                                                                                                                                                                |
| C4-5          | [date-picker](../gpui/components/date-picker.md)                                                                                                                                                                |
| C4-6          | [date-picker](../gpui/components/date-picker.md)                                                                                                                                                                |
| C4-7          | [combobox](../gpui/components/combobox.md), [search-field](../gpui/components/search-field.md)                                                                                                                  |
| C4-8          | [combobox](../gpui/components/combobox.md)                                                                                                                                                                      |
| C5-1          | [combobox](../gpui/components/combobox.md), [popover](../gpui/components/popover.md)                                                                                                                            |
| C7-3          | [appearance](../gpui/components/appearance.md), [popover](../gpui/components/popover.md)                                                                                                                        |
| CAL-ENTRY     | [ADR CAL-ENTRY](CAL-ENTRY.md), [date-picker](../gpui/components/date-picker.md), [focus](../gpui/components/focus.md)                                                                                           |
| CAL-GREY      | [date-picker](../gpui/components/date-picker.md)                                                                                                                                                                |
| CARET-1       | [ADR CARET-1](CARET-1.md), [text-input](../gpui/components/text-input.md)                                                                                                                                       |
| CARET-1b      | [text-input](../gpui/components/text-input.md)                                                                                                                                                                  |
| CB-0          | [combobox](../gpui/components/combobox.md)                                                                                                                                                                      |
| CB-5          | [combobox](../gpui/components/combobox.md), [popover](../gpui/components/popover.md)                                                                                                                            |
| CB-6          | [combobox](../gpui/components/combobox.md)                                                                                                                                                                      |
| CB-FIX-1      | [combobox](../gpui/components/combobox.md)                                                                                                                                                                      |
| CB-FIX-2      | [combobox](../gpui/components/combobox.md)                                                                                                                                                                      |
| CB-FIX-3      | [combobox](../gpui/components/combobox.md)                                                                                                                                                                      |
| CB-FIX-4      | [combobox](../gpui/components/combobox.md), [search-field](../gpui/components/search-field.md), [text-input](../gpui/components/text-input.md)                                                                  |
| CB-FIX-5      | [combobox](../gpui/components/combobox.md), [popover](../gpui/components/popover.md)                                                                                                                            |
| CHEV-1        | [chevron](../gpui/components/chevron.md), [combobox](../gpui/components/combobox.md), [date-picker](../gpui/components/date-picker.md), [picker](../gpui/components/picker.md)                                  |
| CHEV-ALIGN    | [chevron](../gpui/components/chevron.md), [date-picker](../gpui/components/date-picker.md)                                                                                                                      |
| CTL-1         | [ADR CTL-1](CTL-1.md)                                                                                                                                                                                           |
| CUA-1         | [scroll-indicator](../gpui/components/scroll-indicator.md), [toolbar](../gpui/components/toolbar.md), [window](../gpui/components/window.md)                                                                    |
| CUA-2         | [combobox](../gpui/components/combobox.md), [date-picker](../gpui/components/date-picker.md)                                                                                                                    |
| CUA-3         | [chevron](../gpui/components/chevron.md), [combobox](../gpui/components/combobox.md), [date-picker](../gpui/components/date-picker.md), [stepper](../gpui/components/stepper.md)                                |
| CUA-4         | [combobox](../gpui/components/combobox.md), [date-picker](../gpui/components/date-picker.md), [search-field](../gpui/components/search-field.md), [stepper](../gpui/components/stepper.md)                      |
| CUA-5         | [combobox](../gpui/components/combobox.md), [date-picker](../gpui/components/date-picker.md), [picker](../gpui/components/picker.md), [popover](../gpui/components/popover.md)                                  |
| CUA-6         | [appearance](../gpui/components/appearance.md), [chevron](../gpui/components/chevron.md), [popover](../gpui/components/popover.md), [text-input](../gpui/components/text-input.md)                              |
| CUA-7         | [date-picker](../gpui/components/date-picker.md), [text-input](../gpui/components/text-input.md)                                                                                                                |
| DARK-POLISH   | [appearance](../gpui/components/appearance.md), [menu](../gpui/components/menu.md), [picker](../gpui/components/picker.md), [popover](../gpui/components/popover.md)                                            |
| DARK-TEXT-1   | [appearance](../gpui/components/appearance.md), [menu](../gpui/components/menu.md), [picker](../gpui/components/picker.md), [text](../gpui/components/text.md)                                                  |
| DARK-TEXT-2   | [appearance](../gpui/components/appearance.md)                                                                                                                                                                  |
| DLG-1         | [ADR DLG-1](DLG-1.md)                                                                                                                                                                                           |
| DND-F3        | [file-drop](../gpui/components/file-drop.md)                                                                                                                                                                    |
| DND-R4        | [reorder-dnd](../gpui/components/reorder-dnd.md)                                                                                                                                                                |
| DND-R5        | [reorder-dnd](../gpui/components/reorder-dnd.md)                                                                                                                                                                |
| DND-R6        | [reorder-dnd](../gpui/components/reorder-dnd.md)                                                                                                                                                                |
| DP-3          | [date-picker](../gpui/components/date-picker.md)                                                                                                                                                                |
| DP-4          | [date-picker](../gpui/components/date-picker.md)                                                                                                                                                                |
| DP-5          | [date-picker](../gpui/components/date-picker.md)                                                                                                                                                                |
| DP-7          | [focus](../gpui/components/focus.md)                                                                                                                                                                            |
| DP-8          | [date-picker](../gpui/components/date-picker.md)                                                                                                                                                                |
| DP-9a         | [date-picker](../gpui/components/date-picker.md)                                                                                                                                                                |
| DP-FIX-1      | [date-picker](../gpui/components/date-picker.md)                                                                                                                                                                |
| DP-FIX-2a     | [date-picker](../gpui/components/date-picker.md), [list-selection](../gpui/components/list-selection.md)                                                                                                        |
| DP-FIX-2b     | [date-picker](../gpui/components/date-picker.md)                                                                                                                                                                |
| DP-FIX-2c     | [date-picker](../gpui/components/date-picker.md)                                                                                                                                                                |
| DP-FIX-3      | [combobox](../gpui/components/combobox.md), [date-picker](../gpui/components/date-picker.md), [stepper](../gpui/components/stepper.md)                                                                          |
| DP-FIX-4      | [date-picker](../gpui/components/date-picker.md)                                                                                                                                                                |
| DP-FIX-6      | [date-picker](../gpui/components/date-picker.md)                                                                                                                                                                |
| DP-FIX-7      | [chevron](../gpui/components/chevron.md), [date-picker](../gpui/components/date-picker.md), [stepper](../gpui/components/stepper.md)                                                                            |
| FONTS-1       | [ADR FONTS-1](FONTS-1.md)                                                                                                                                                                                       |
| GALLERY-HEAP  | [host](../host.md)                                                                                                                                                                                              |
| HOT-1         | [ADR HOT-1](HOT-1.md)                                                                                                                                                                                           |
| HUE-1         | [ADR HUE-1](HUE-1.md), [alert](../gpui/components/alert.md), [colour pairs](../gpui/components/appearance.md#colour-pairs)                                                                                      |
| JSP-1         | [disclosure-group](../gpui/components/disclosure-group.md), [search-field](../gpui/components/search-field.md)                                                                                                  |
| LAYER-ORDER   | [window](../gpui/components/window.md)                                                                                                                                                                          |
| LC-12         | [ADR LIST-WINDOW](LIST-WINDOW.md), [list](../gpui/components/list.md)                                                                                                                                           |
| LC-6          | [ADR LIST-WINDOW](LIST-WINDOW.md), [list](../gpui/components/list.md)                                                                                                                                           |
| LS-5          | [list-selection](../gpui/components/list-selection.md)                                                                                                                                                          |
| LS-5b         | [list-selection](../gpui/components/list-selection.md)                                                                                                                                                          |
| LS-6          | [combobox](../gpui/components/combobox.md), [list-selection](../gpui/components/list-selection.md)                                                                                                              |
| MENU-S10      | [focus](../gpui/components/focus.md), [menu](../gpui/components/menu.md)                                                                                                                                        |
| MENU-S4       | [menu](../gpui/components/menu.md), [popover](../gpui/components/popover.md)                                                                                                                                    |
| MENU-S7       | [menu](../gpui/components/menu.md), [popover](../gpui/components/popover.md)                                                                                                                                    |
| MTI-5         | [text-input](../gpui/components/text-input.md), [workarounds](../gpui/workarounds.md)                                                                                                                           |
| MTI-6         | [text-input](../gpui/components/text-input.md), [workarounds](../gpui/workarounds.md)                                                                                                                           |
| MW-1          | [ADR MW-1](MW-1.md)                                                                                                                                                                                             |
| NP-1          | [combobox](../gpui/components/combobox.md), [date-picker](../gpui/components/date-picker.md)                                                                                                                    |
| NTF-1         | [ADR NTF-1](NTF-1.md)                                                                                                                                                                                           |
| O-A1          | [outline](../gpui/components/outline.md)                                                                                                                                                                        |
| O-N1          | [outline](../gpui/components/outline.md)                                                                                                                                                                        |
| O-N2          | [outline](../gpui/components/outline.md)                                                                                                                                                                        |
| PF-1          | [ADR PF-1](PF-1.md), [paint-loop](../gpui/components/paint-loop.md)                                                                                                                                             |
| PF-2          | [ADR PF-2](PF-2.md), [paint-loop](../gpui/components/paint-loop.md)                                                                                                                                             |
| PF-3          | [ADR PF-3](PF-3.md), [paint-loop](../gpui/components/paint-loop.md)                                                                                                                                             |
| PF-4          | [ADR PF-4](PF-4.md), [paint-loop](../gpui/components/paint-loop.md)                                                                                                                                             |
| PF-5          | [ADR PF-5](PF-5.md), [paint-loop](../gpui/components/paint-loop.md)                                                                                                                                             |
| PICK-P3a      | [picker](../gpui/components/picker.md)                                                                                                                                                                          |
| PICK-P3b      | [menu](../gpui/components/menu.md), [picker](../gpui/components/picker.md)                                                                                                                                      |
| PICKER-DARK   | [menu](../gpui/components/menu.md), [picker](../gpui/components/picker.md)                                                                                                                                      |
| PL-1          | Not a GPUI topic: the gallery retained-heap gate in the `dekto-js` memory tests (card 42's inline calendar mounted)                                                                                             |
| PWD-1         | [ADR PWD-1](PWD-1.md)                                                                                                                                                                                           |
| QUIT-1        | [ADR QUIT-1](QUIT-1.md), [alert](../gpui/components/alert.md), [window](../gpui/components/window.md)                                                                                                           |
| QUIT-2        | [ADR QUIT-2](QUIT-2.md)                                                                                                                                                                                         |
| R-GPUI-10     | [list](../gpui/components/list.md) (declined: the list math stays in dekto-gpui)                                                                                                                                |
| SC-1          | [scroll-indicator](../gpui/components/scroll-indicator.md)                                                                                                                                                      |
| SC-2          | [scroll-indicator](../gpui/components/scroll-indicator.md)                                                                                                                                                      |
| SCROLL-DESIGN | [list](../gpui/components/list.md)                                                                                                                                                                              |
| SEC-14a       | Not a GPUI topic: a hardening review whose findings are cited in `packages/dekto/src/style.typecheck.ts` (excess-property checks do not look inside a spread) and in the `dekto-js` memory tests (heap history) |
| SEC-2         | Not a GPUI topic: the reserved retained-tree metadata budget (`packages/dekto/src/protocol.ts`; limits in [protocol](../protocol.md))                                                                           |
| SEC-5b        | [sticky](../gpui/components/sticky.md), [workarounds](../gpui/workarounds.md)                                                                                                                                   |
| SEC-7M        | [sticky](../gpui/components/sticky.md)                                                                                                                                                                          |
| SEL-COLOR     | [appearance](../gpui/components/appearance.md), [list-selection](../gpui/components/list-selection.md)                                                                                                          |
| SEL-S1        | [selectable-text](../gpui/components/selectable-text.md)                                                                                                                                                        |
| SEL-S2        | [selectable-text](../gpui/components/selectable-text.md)                                                                                                                                                        |
| SEL-S6        | [selectable-text](../gpui/components/selectable-text.md)                                                                                                                                                        |
| SF-1          | [search-field](../gpui/components/search-field.md)                                                                                                                                                              |
| SH-0          | [sheet](../gpui/components/sheet.md)                                                                                                                                                                            |
| SH-3          | [sheet](../gpui/components/sheet.md)                                                                                                                                                                            |
| SH-4          | [sheet](../gpui/components/sheet.md)                                                                                                                                                                            |
| SH-7b         | [sheet](../gpui/components/sheet.md)                                                                                                                                                                            |
| ST-0          | [stepper](../gpui/components/stepper.md)                                                                                                                                                                        |
| ST-4          | [stepper](../gpui/components/stepper.md)                                                                                                                                                                        |
| ST-7          | [chevron](../gpui/components/chevron.md), [stepper](../gpui/components/stepper.md)                                                                                                                              |
| SV-5          | [split](../gpui/components/split.md)                                                                                                                                                                            |
| TB-0          | [list-selection](../gpui/components/list-selection.md), [scroll-indicator](../gpui/components/scroll-indicator.md), [table](../gpui/components/table.md)                                                        |
| TB-2          | [table](../gpui/components/table.md)                                                                                                                                                                            |
| TB-4          | [table](../gpui/components/table.md)                                                                                                                                                                            |
| TB-7b         | [table](../gpui/components/table.md)                                                                                                                                                                            |
| TB-8          | [table](../gpui/components/table.md)                                                                                                                                                                            |
| TB-9          | [split](../gpui/components/split.md), [table](../gpui/components/table.md)                                                                                                                                      |
| TI-1          | [combobox](../gpui/components/combobox.md), [date-picker](../gpui/components/date-picker.md), [search-field](../gpui/components/search-field.md), [text-input](../gpui/components/text-input.md)                |
| TIP-T3R2      | [tooltip](../gpui/components/tooltip.md)                                                                                                                                                                        |
| TL-0          | [popover](../gpui/components/popover.md), [toolbar](../gpui/components/toolbar.md), [window](../gpui/components/window.md)                                                                                      |
| TL-3          | [window](../gpui/components/window.md)                                                                                                                                                                          |
| TL-5          | [ADR TL-5](TL-5.md), [toolbar](../gpui/components/toolbar.md)                                                                                                                                                   |
| TRAY-1        | [ADR TRAY-1](TRAY-1.md)                                                                                                                                                                                         |
| TX-1          | [text](../gpui/components/text.md)                                                                                                                                                                              |
