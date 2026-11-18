# Button

`Button` (`packages/tansy/src/controls.ts`) composes one Pressable and one Text. Hover,
press and focus are native overlays declared once, so no JS interaction state or
per-frame callback is involved and interaction stays live while JS is busy.

## Props and look

The required string `title` is the visible text and default accessible name;
`aria-label` wins over `accessibilityLabel`, which wins over the title. Hint and tooltip
pass through. Role is fixed to `button`; the other props are `onPress`, `disabled` and
`color`. The accent defaults to #007AFF with white 13 pt text, radius 6 and padding 4
vertical, 12 horizontal. Hover and press darken the accent's RGB to 90% and 80%,
preserving alpha. A reserved transparent 2 pt border turns pale blue (#99caff) as the
focus ring without moving content. Disabled buttons use half opacity and the default
cursor, declare disabled, and drop press interest, focus and every interaction overlay,
so presses already queued have no handler. Equal declarations, replacement callbacks
included, emit no batch.

## Activation keys

These hold for every focused pressable (`Renderer::route_key` in `retained::focus`);
[menu](menu.md) items follow them.

- Enter activates on a non-repeat key-down. Holding Enter still delivers repeat
  `key_down` events to JS but posts no further `press`; pressing again after release
  activates again (test
  `tests::focus::held_enter_presses_once_and_preserves_repeat_key_events`). TextInput
  submit is separate: repeated Enter key-downs can still submit.
- Space starts the pressed state on key-down and posts `press` on release, on the same
  node.

Stage IDs: BUTTON, ENTER-REPEAT
