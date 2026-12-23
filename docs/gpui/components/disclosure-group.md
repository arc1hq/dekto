# DisclosureGroup

`DisclosureGroup` (`packages/dekto/src/disclosure.ts`) is JS-only: a Pressable header
over retained `hidden` content, with no wire type of its own.

`title` takes text or a React node (give a node an `accessibilityLabel`). Plain text, a
string, a number or an array of them such as `["Files (", count, ")"]`, goes into one Text
(controls-1); before, only a lone string did, and a number stopped the app. `expanded`
with `onExpandedChange` controls expansion; `defaultExpanded` (false) makes it
uncontrolled; combining the two throws. `onExpandedChange` reports the requested boolean
in either mode. `disabled` removes header press and focus and fades the header by the shared disabled
opacity, so an unset title draws in AppKit's disabled control ink
([appearance](appearance.md#disabled-controls)). `style`,
`headerStyle` and `contentStyle` style the group and its two wrappers. `markStyle`
styles the ▸/▾ mark Text, named like RadioGroup's `labelStyle`; unset, the mark sends no
style and follows the system label colour, so an app that draws its own light surface in
Dark sets a colour there, as on its title.

[The system's focus ring](focus.md#the-focus-ring) goes round the whole header. The header is one button with `focusable: "keyboard"`, an accessibility-hidden text mark and declared
`accessibilityState.expanded`; pointer, Space, Enter and assistive activation use the
native press path ([button](button.md#activation-keys)). Children always mount, even
when initially collapsed, and only the content wrapper's `hidden` changes, so React
state and native input text survive. There is no lazy prop: one lifetime keeps state
preservation predictable. Animated height is out of scope. The pinned AccessKit macOS
adapter does not map `expanded`, so VoiceOver does not announce expanded or collapsed.

Stage IDs: DISC-1, JSP-1
