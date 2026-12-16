# PWD-1: A password field is a TextInput that native masks

## Context

Apps need a field for a password or an API key: `<input type="password">` on the web,
`secureTextEntry` in React Native. AppKit's own is `NSSecureTextField`. A probe of it
and of its field editor, off screen, read:

| Asked                                                  | Secure field                             | Plain field |
| ------------------------------------------------------ | ---------------------------------------- | ----------- |
| Accessibility role and subrole                         | `AXTextField`, `AXSecureTextField`       | not read    |
| Accessibility value and character count, with text set | empty, 0                                 | not read    |
| `allowedInputSourceLocales`                            | `NSAllRomanInputSourcesLocaleIdentifier` | none        |
| Word selection at offset 3 of `ab cd`                  | the whole text                           | `cd`        |
| `moveWordLeft:` and `deleteWordBackward:` from the end | one character                            | one word    |
| Copy and Cut enabled with a selection                  | no                                       | yes         |

Dekto's TextInput is drawn by native from text native owns, so the text is shown before
JS learns of it. A derived `Debug` on any type that holds that text also prints it.

## Decision

- **One flag on the existing input.** `text_input` gains the optional wire field
  `secure` (v69), default `false`, which may change at any time. The public prop is
  `secureTextEntry` on a single-line `TextInput`, so "Show password" is a state change
  and not a remount. Text, selection, undo history and edit revision survive a toggle.
- **Single-line only.** `secure` with `multiline` or `combobox`, at create or after a
  patch, is the apply error `input_mode`. A field never falls back to showing its text.
- **Native masks.** It paints one bullet per grapheme cluster, the one `NSSecureTextField`
  draws in the same font ([which](../gpui/components/text-input.md#the-bullet), hue-5b) and
  off macOS U+2022, and
  computes the caret, the selection, clicks and scrolling from the bullets. `onChangeText`
  still carries the real text.
- **Word commands act on one grapheme.** In a secure input a word move is the
  one-grapheme move and a word delete is the one-grapheme delete, undo grouping
  included. `Tree::edit_input` swaps the command, so keys, menus and platform text
  services all get it.
- **The text leaves only through the app.** Copy and Cut do nothing. The platform's text
  reads get no text. The accessibility node is always a secure text field with an empty
  value, whatever role the app declares, and a secure input adds nothing to the name of a
  row or Switch. Paste and an assistive text set work as in any input.
- **System protection while it has focus.** While an editable secure input is the focus of
  the key window of a running session, only Roman input sources are offered and secure event
  input is on, so other processes cannot read the keys. One process-wide owner holds both
  and releases them on blur, on unmount, when the window stops being key and when the
  session ends, without asking JS. The two Carbon calls are the only reason
  `secure_input/macos.rs` may use `unsafe`.
- **`Debug` shows byte lengths, for every input.** The types below do not know whether
  their field is secure, so none prints text, secure or not: `EditCommand`, `EditState`
  and its history, `ReplacedState`, `TextChange`, `InputStateRequest`, `TextInputProps`
  and `TextInputPatch`. Clipboard and link payloads follow the same rule
  (`crates/dekto-core/src/host_api.rs`).

## Why

- **Masking in JS cannot work.** A keystroke is drawn before JS runs, so a JS mask would
  flash the text, and a controlled input would receive its own bullets as text.
- **A wire field is unavoidable.** Native must know before it draws, and an op refuses
  unknown keys, so no existing field can carry the flag.
- **A word boundary is information.** Option-Left that stops at a space, or a delete that
  takes one word, shows where the words of a hidden text are.
- **The swap is in the tree, not in the key map.** A route added later cannot forget it.
- **A length in `Debug` is enough** to debug an edit. One redacted type is not: the same
  text passes through the command, the live state, the undo history, the event and the
  controlled request.

## Consequences

- A new type that holds an input's text gets a hand-written `Debug`. The ones above
  destructure `Self`, so a new field does not compile until it is classified.
  `crates/dekto-core/tests/integration/input_debug.rs` checks each type through the
  values that contain it.
- A failed assertion on these types shows lengths, not texts. Compare `text()` when the
  text matters.
- An editing command added for words gets its one-grapheme form in
  `EditCommand::masked`.
- The public prop came last, after native painted the bullets, masked the accessibility
  tree and held secure event input, so no build offered a password field that shows its
  text. [host-apis.md](../host-apis.md#password-and-key-fields) is its guide.
- What Dekto cannot hide: text the app logs, shows or puts in an error message, and the
  key names in `onKeyDown`, which the app receives on purpose. The text is in the JS heap
  as well, so native does not claim to erase it from memory.
- A bundle can hold secure event input by keeping a secure input focused, only while its
  own window is key. It learns nothing a plain input would not tell it, so this needs no
  packager switch.
- Out of v1: password AutoFill and Keychain, a choice of mask character, showing the last
  typed character, and a Caps Lock sign.
- Units: pwd-2 (this record, `Debug`, wire 69 and the core rules), pwd-3 (painting,
  geometry, Copy and Cut), pwd-4 (accessibility), pwd-5 (input sources and secure event
  input), pwd-6 (the public prop and the gallery).
