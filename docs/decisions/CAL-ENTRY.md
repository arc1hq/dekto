# CAL-ENTRY: focus-group entry is a group-level position

## Context

Native Tab entry into a focus group read only `selected` and `checked` on its members.
To keep Tab out of a paged calendar's grey days, CAL-GREY moved the calendar's
`selected` declaration to a stand-in day while the grid was paged. The tree and the
accessibility mirror then said a non-value day was selected (C5-4; CUA-6 C6-3 found it
was not exposed as AXSelected on screen), and the value's grey cell lost its accent
while the grid held focus.

## Decision

Protocol v52 adds the View-only `focus_entry` on a focus group: the position of one of
its direct children. Entry tries that cell's stop first and otherwise runs the
selection rule unchanged. The calendar declares it on the grid while paged, and
`selected` stays on the value.

## Why

The alternative was a per-cell boolean. A cell flag cannot keep an undeclared group's
entry cost unchanged: the selected value can come before the entry cell in tree order
(a leading grey day), so a merged walk could no longer stop at the first selected cell,
and every group with an early selection would scan to its end. A position on the group
is read before any walk, needs no Pressable forwarding and adds nothing to the per-node
walk loop. JS knows the position, because the calendar's cells are its 42 direct
children in grid order. The shared validation and op-emitter patch cost every app 11 to
26 B gzip.

## Consequences

- The declaration is positional and counts direct children only, hidden ones and ones
  without a stop included.
- A group without `focus_entry` must visit exactly the nodes the selection walk visits
  (`tests::focus_entry::an_undeclared_group_costs_exactly_the_selection_walk_and_a_declared_one_its_position`).
- A declared entry costs one visit per sibling hop, linear in the position.
- A change sets the existing `NodeChange::focus_group` bit, which has no spare bit to
  split.
- The rule lives in [focus](../gpui/components/focus.md#declared-entry-cell); the
  calendar's use of it in
  [date picker](../gpui/components/date-picker.md#focus-never-rests-on-a-grey-day).
