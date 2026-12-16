# SearchField

`SearchField` (`packages/dekto/src/search-field.ts`) is a single-line search input like
NSSearchField: a TextInput with `accessibilityRole: "searchbox"`, a decorative magnifier
and a clear button, inside a bezel with round ends. It is JS only; editing, caret, focus ring
and inks are the native [text input](text-input.md)'s, and the magnifier is a native
[mark](chevron.md).

## Behaviour

It is controlled with `value` or uncontrolled with `defaultValue`; the mode is fixed at
mount, and changing it or passing both throws a `TypeError`. `placeholder` defaults to
"Search". Enter calls `onSubmit(text)` and does not change the text; the field always declares
`submit`, so it never reaches a [default button](focus.md#the-default-button). Escape clears
non-empty text, except while an input method is composing, when it cancels the marked
text instead. A clear calls `onChangeText("")`, then `onClear()`; empty or non-editable
fields do not clear. The clear button shows while the text is non-empty and the field is
editable. It is labelled "Clear search", is outside Tab order, and keeps the field's
focus when pressed. Apps own any debouncing. `ref` and `autoFocus` act on the TextInput
([refs](../../refs-and-layout.md#focus)).

## Frame and bezel

`style` is split the way [ComboBox](combobox.md#geometry) splits it: the placement keys
(`width`, `minWidth`, `maxWidth`, `flex*`, `alignSelf`, margins, `position` and
offsets) and `hidden` go on an outer box, the layout frame, and every other key styles
the rounded bezel inside it. The bezel has −1 margins on all sides, so it draws 1 pt outside the frame.
Its default `height` is 26, so the frame is 24; a `style.height` is the drawn bezel's.
The bezel stays the TextInput's parent, so the native text-field ring surrounds it.

AppKit measurements come from an offscreen NSSearchField drawn at 4× in Light and Dark
(macOS 26.5.1; both give the same geometry). At regular size, `fittingSize` and
`sizeToFit` height is 24, the same as NSComboBox's and NSTextField's; at small size with
the small system font it is 22, but Dekto exposes no control size. The bezel line draws
from 1 pt outside the frame, so it is 26 pt tall; forced to a 22 pt frame, AppKit draws
a 24 pt bezel. From the drawn left edge, at regular size:

| Part                             | AppKit                                                | Dekto                                                                             |
| -------------------------------- | ----------------------------------------------------- | --------------------------------------------------------------------------------- |
| Magnifier ink                    | 12.5 × 12.5 pt from x 8.5                             | the `search` [mark](chevron.md#template), 12.5 pt square, from 1 + 7.5            |
| Text pen (value and placeholder) | x 25 (`searchTextRect` 22 + 2 in the frame)           | 1 + 7.5 + 12.5 + 4 gap                                                            |
| Cap-height centre                | 0.25 to 0.375 pt below the bezel centre               | input centred, `top: 0.5` (as ComboBox)                                           |
| Cancel ink                       | 13 × 13 pt, ending 6.5 pt inside the drawn right edge | `⊗` at 16 pt: 12.75 pt ink, ending 1.5 pt inside a 16 pt button, `paddingRight` 4 |

The `⊗`'s numbers are CoreText's, which matched an on-screen capture. The magnifier's View
declares no size, so it takes the mark's, and the text starts where it did with the emoji
this replaced (hue-11c). In the 24 pt frame the mark starts 6 pt from the top, as AppKit's
does, by a top margin of half a point: centred without it, it would start at 5.75, which a
2x screen rounds to 5.5 (desk-23 saw that).

Other bezel values: radius 13, half the drawn height, since `NSSearchField`'s ends are round
(outer corner 13 pt, off screen on macOS 27.2; a text field's and ComboBox's is 6.375),
padding-left 7.5, padding-right 4, children 4 pt apart. A field with a larger `height` needs a
`borderRadius` of half of it to keep round ends. The focus ring follows the bezel: 13 + 2.75 is
held at 15, half the ring's height, where AppKit's reads 15.25 on screen. The input is 24 pt
tall with a 0.5 pt `top` inset and 13 pt text. The clear button is 16 × 20 pt.

## Appearance

| Part               | Light                             | Dark                            |
| ------------------ | --------------------------------- | ------------------------------- |
| Bezel fill         | `#ffffff` (255)                   | `#1e1e1e` (30)                  |
| Bezel line         | `#ebebeb` (235)                   | `#313131` (49: white at 22/255) |
| Magnifier          | `#7f7f7f`                         | `#979797`                       |
| Clear glyph        | `#737378`                         | `#a0a0a5`                       |
| Value, placeholder | native label and placeholder inks | same                            |

The fill is the name `"textBackground"` and the line, the magnifier and the clear glyph are pairs, so native
turns a mounted field without JS. The bezel is an opaque `NSColor.textBackgroundColor` fill. Its Light line is black at
23/255 off screen and 235 on it (desk-23, macOS 27.2; ComboBox keeps the 243 of CUA-3); in
Dark it is white at 22/255, 49 on the 30 fill (offscreen probe; desk-23 read AppKit's at
41 on a darker fill of 23, which no field of Dekto has). The
input declares no colour, so the value and placeholder follow the native inks in either
appearance, as an NSSearchField's do. The magnifier has the inks desk-23 read on the screen
beside AppKit's, where off screen it reads 117 in Light and 159 in Dark, key or not. The
clear glyph's ink is not measured.

## Bundle size

SearchField adds at most the `searchField` entry of `packages/dekto/src/bundle-budgets.json`
(gzip bytes) to the public entry and nothing to a bundle that does not use it
(`search-field.test.ts`).

Stage IDs: SF-1, JSP-1, CB-FIX-4, CUA-4, CUA-5, C4-7, TI-1, DARK-POLISH, hue-11c
