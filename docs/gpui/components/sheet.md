# Sheet

A `Sheet` is an in-window, window-modal panel: a root layer that Dekto draws itself,
centred over a grey wash, as macOS 26 draws an alert sheet. It is not an AppKit sheet.
The JS component is `packages/dekto/src/sheet.ts`. Native placement and the backdrop
are `dekto_gpui::retained::sheet` (`place`, `clip`, `backdrop`, `SHEET_MARGIN`), the
size cap `retained::layout::sheet_style`, the cold paint path
`retained::paint::layers::place_sheet`, and motion `retained::animation`. Native AppKit alerts
are a separate component ([alert](alert.md)).

## Lifecycle and blocking

A sheet shares the modal visual lifetime executor and the topmost blocking scope with
modals. Entry starts on first draw and completes after 250 ms ease-out; exit starts at
apply with a 200 ms ease-in deadline. The surface timer posts `dismiss` without drawing
and notifies the surface to remove the exit image. Reduce motion snaps, reopening
cancels the dismissal, detach and destroy cancel the lifetime, and mounting closed
emits neither lifecycle event. Focus closes at apply and follows the shared
initial-focus, Tab-wrapping and return-chain rules ([focus](focus.md)). A closed sheet
invalidates popover anchors and is excluded from visibility and focus traversal.

Escape and ⌘. cancel the topmost blocking layer after its focused node's key-down, by
the cancel-key rule in [protocol](../../protocol.md#layers) (`focus::layer_cancel`);
a reorder session suppresses it. Outside presses and window deactivation do not request
a sheet's dismissal.

### Reduce motion without activation

`commit::refresh_layer_motion`, a free function over the session's tree and the window's
motion preference that runs inside the commit's session lease, reads the Reduce motion
preference at most once per batch, before the modal clock is prepared and renderer changes apply, when the batch
creates, re-declares, attaches or detaches a layer whose final declaration has entry
or exit motion: a sheet, or a modal with `fade` or `slide`. Closing counts, so an exit
never arms from a stale flag; re-attaching an open layer counts, because it starts a
new entry with an unchanged declaration. A modal with `none`, a popover (menus and
Picker lists included), the native tooltip and a batch that touches no animated layer
cause no read. No render path reads AppKit. Window activation remains the refresh
point for style transitions and ActivityIndicator ([appearance](appearance.md)).

## Layout and placement

The sheet layer View is the panel. Its default fill (`packages/dekto/src/sheet.ts`) is the
name `"windowBackground"`, white in Light and `#1e1e1e` (30) in Dark, so native turns it:
desk-1 captured an AppKit sheet on screen in Dark over a 30 window (macOS 26.5, 2x) at 30,
where Dekto's had been 43. Unset text draws in the label ink, 221 on it, about 12:1. The
panel has a 1 pt border and padding 19 in both appearances, so content sits 20 pt in from
the edge. The border is `#4b4b4b` (75) in Dark, AppKit's rim as desk-2 read it inside the
sheet's edge (2 device pixels of 75 inside a 1 px line of 2, which Dekto does not draw), and
clear in Light, where no capture of an AppKit sheet exists. The point is there in Light too,
because native changes colours with the appearance and no layout. An app `style` wins: its
`padding` adds to the border, `borderWidth: 0` removes the border, and a `borderColor` alone
draws it in both appearances. `layout::sheet_style` takes it out of the root's
flex flow like a popover (absolute, auto insets, zero margin, no grow or shrink, auto
basis, no `align_self`) and caps the maximum size to the window minus `SHEET_MARGIN`
(20 points) on every side. A declared width, height and minimum are honoured; a
declared maximum (a percentage resolves against the window) is lowered to the cap;
declared margins, insets and position are ignored. The cap uses the window size the
frame lays out at, which `Renderer::prepare_sheet_layout` records before styles are
converted. A size change restyles every sheet, so a resize costs the one compute the
new size needs anyway. `SHEET_MARGIN` is an in-window policy, not a measured native
value: the measured native sheet never reached a window edge.

Placement follows the measurement of macOS 26 sheets, not a titlebar attachment.
`sheet::place` centres the laid-out border box in the window content area on both
axes, never closer than the margin to the top or left edge, rounded to whole device
pixels. It runs every frame from the current layout, so a resize re-places the panel
in that frame with no JS and no continuation frame. A panel whose declared minimum
exceeds the cap starts at the margin. The subtree paints and takes hits inside the
window minus the margins (`sheet::clip`, pushed at the layer), so an oversize panel, or
content overflowing a capped one, is clipped there.

## Paint and hits

Sheets take the cold root-layer path shared with popovers and modals
([window](window.md#root-layer-order)). For a drawn sheet, `place_sheet` records, in
order: a full-window backdrop quad in the appearance's wash at alpha
`wash alpha × backdrop sample` (nothing at zero); the full-window input barrier
(`HitIndex::sheet_backdrop`); the panel, as a pinned visit at the placed origin. The
pinned path moves painted bounds, hits and descendant geometry together, so Lists,
sticky headers, anchors and focus reveal see the placed panel. There is no exterior
shadow, because the measured native sheet has none. `record_node` has no sheet call or
branch.

The barrier is a region with its own role (the `Backdrop` hit role) that occludes every
region and wheel container below it. Hover, presses and context-menu presses resolve on
it to nothing: outside the panel the cursor is the arrow, and a press posts no event,
moves no focus, requests no close and opens no menu. A sheet's motion sample therefore
never asks the per-node loop for the modal occluder (`ModalSample::occludes` is false
for sheets).

### Wash colour

The wash is cached in `SelectionColors::sheet_backdrop`, resolved from GPUI's
`Window::appearance` with the native selection colours; its appearance subscription
notifies on a wash change alone, and nothing per node or per frame calls the platform.
Light is `#aaaaaa` at alpha 0.6, an exact match of the measured native wash. Dark is grey 20
at alpha 0.6: nine Dark colours under an AppKit sheet on macOS 27.2 fit
`after = 0.4 × before + 12` to within one level (30 to 24, 47 to 30, 81 to 44, 170 to 80,
hue-11). It was black at 0.55 before, a fit through the origin of the macOS 26 samples, which
took a window of 30 to 14. An app that stopped because of an error draws its notice over the
same wash.

### The page behind it

AppKit gives a presented sheet the key window, so every control behind it draws its look for a
window that is not key, and the wash goes over that. Dekto's window stays key, so the renderer
keeps the look apart from the state. `Layers::front_sheet` is the last open sheet in root child
order that is not declared hidden, with the root layers after it, which
`Renderer::refresh_layers` finds in the scan it makes anyway. What is neither in that sheet nor in
one of those layers is behind it (`FrontSheet::covers`):

- a page, and a sheet or popover that comes before the front sheet, take the look;
- the sheet, and a menu or popover opened from it, do not;
- a modal has no AppKit counterpart and changes nothing.

Three things read it. `Renderer::activity` selects `inactive_style` for the nodes in
`Layers::covered`, the declaring ones behind the sheet, which `Renderer::settle_covered` keeps at
commit: when the front sheet changes it looks at every node that declares the overlay and
restyles those whose place changed; while the sheet stays, a commit pays only for the nodes it
creates and moves. A window without an open sheet pays one test. The marks native paints itself
(a Slider's fill, a Stepper's, date field's and `chevron` View's ink) read the paint walk's
`inactive` flag, which starts true under a front sheet and which `place_sheet` clears on
reaching it, as layers are painted last and in order.

The look changes at the commit that opens or closes the sheet, so the colours are back while the
wash still fades, when the focus is. Everything that decides what a key, a drag, a tooltip or a
secure field does reads `focus.inactive`, the window's own state, which a sheet does not touch.

### The title bar

AppKit's wash covers the window with its title bar, under the window buttons. A standard title
bar lies above Dekto's content, so it is washed with a view of its own (hue-11f): 255 reads 204
and, in Dark, 38 reads 27, the title dims with it, and the buttons keep their look.

- **What it shows** is what the frame laid over the page. `place_sheet` folds each backdrop it
  records into one colour and alpha (`sheet::stack`, so a sheet over a sheet counts twice), and
  `SurfaceElement::paint` hands the result to `TitlebarWash::follow`. Once the app
  stopped, `Surface::page_wash` stacks the notice's wash on it (hue-13). The bar has
  no clock, timer or fade of its own. A bar the content lies under (a transparent title bar) has
  the page's wash already and gets none.
- **The view** (`appkit::titlebar`) is a subview of the window buttons' `superview`, just below the
  lowest button, so it lies over the title, a toolbar and tabs. It lets every click, drag and double
  click through (`hitTest:` answers nil) and is no accessibility element. Its fill is opaque in the
  window's own colour space, because GPUI's Metal layer is not colour matched, and the alpha is the
  view's, so a fade redraws nothing.
  It is there only while it is needed. Before the first frame that washes the bar it is put in
  place and drawn with an alpha of 0 (`TitlebarWash::seat`: in the link's update that starts a fade,
  or in the turn that changes the wash at one stroke). When a wash ends, the frame sets the alpha to
  0 and a later turn of the main thread takes the view out (`TitlebarWash::leave`), which draws no
  frame. So a frame in the transaction only changes the view's alpha. One that added the view itself
  left the bar undimmed on a screen until something else drew, as AppKit may be past drawing its
  views while Core Animation commits (hue-15).
- **Its place is checked in every painted frame while a wash shows.** AppKit takes its title out and
  puts it back below the close button, so over the wash, when the appearance changes. The next
  frame puts the wash over it again.
- **No hierarchy is taken for granted.** The bar must be as wide as its window and lie above the
  content (`covers_titlebar`), or nothing is added: a window without buttons, or a macOS release
  that builds its bar another way, shows the bar as AppKit draws it.
- **It is gone** with the first frame after the sheet's exit. The view is looked for and not kept, so
  the first frame of the next session takes away what a session that ended with a sheet open left.

**One picture (hue-14).** The bar's change goes out with the Core Animation transaction that ends the
main thread's turn. A frame GPUI draws in an update of its display link is presented by itself, one
or two pictures later, so the bar ran a step of the fade ahead of the page. A frame `AppKit` asks for
(`displayLayer:`) is presented inside the transaction
([workarounds §18](../workarounds.md#18-a-frame-in-one-transaction-with-the-title-bar)). While the
wash changes, and only then, Dekto has AppKit ask:

- **A fade** waits for the link's next update (`TitlebarWash::next_frame`), which paces it as before
  and draws nothing, and flags GPUI's view there. AppKit displays the view as the turn ends: one
  frame for each update, drawn once.
- **A wash that changes at one stroke** flags the view with the change (`Surface::draw_with_bar`,
  `TitlebarWash::present`): under Reduce Motion, at the end of an exit, with a sheet hidden or
  destroyed, with the stopped notice, and at both ends of a replaced session.
- **Whether a frame is in the transaction is read** from its layer, never assumed. When the wash
  changes in one that is not, the bar gets it one frame later, as the page is late too. That leaves
  about half a step of the fade between them, and not always. So it is where GPUI holds frames 33 ms
  apart: in a window that is not key, in Low Power Mode and on a hot machine. It would put off the
  frame AppKit asks for, so a fade there asks for none (`Route::holds_back`) and runs on the link's
  frames, at the pace it always had.

A frame that leaves the wash as it is takes the way every frame took, with no flag and no platform
call beyond the wash given again.

**Not the same as AppKit:** a close button that is disabled behind a sheet lets what is under it
through, and here that is the washed bar. In Light it reads 209 and AppKit's 242, the value of a
disabled button on a bar that is not washed. The zoom button lets about a sixth through. Keeping
them apart would need holes of the buttons' shape in the wash, which AppKit does not tell.

## Motion

Motion is opacity and backdrop only: the panel fades with `opacity = shown`, the wash
with `backdrop = shown`, with no translation, and fade frames do no layout compute and
no restyle. There is no scale animation because the pinned GPUI cannot scale a painted
subtree: `Quad` and `PolychromeSprite` have no transform
(`crates/gpui/src/scene.rs:535-544`, `scene.rs:749-758`), `Window::paint_glyph`
inserts every glyph sprite with `TransformationMatrix::unit()`
(`crates/gpui/src/window.rs:5132`, `:5142`), and only `paint_svg` takes a
transformation (`window.rs:5235-5241`). Scaling text would need a reshape every frame.
`render_timing --sheet-only` draws a mid-entry fade frame and a quiet frame of a 300 by
200 sheet over 5,000 siblings, and fails unless they draw a partial and a full
backdrop.

## Initial focus

A sheet's initial focus on a TextInput, an editing destination that keeps
keyboard-visible focus with reveal ([focus](focus.md)), is marked focus-visible instead
of inheriting the opener's hidden focus visibility, as an AppKit `NSTextField` in a
sheet shows its ring without a keyboard event. Initial focus on buttons, modal layers
and popovers is unchanged.

## Default button

Return presses the first Button with `isDefault` in the topmost open sheet, also while another
button, or a field without an `onSubmit`, has the focus
([what comes before it](../../protocol.md#default-button)). While that button is disabled, Return
presses no other one, so a second Return does not cancel a sheet that is saving. In a sheet without
a default button Return presses the focused button, and the page's default button stays out of reach
behind it. From the commit that closes the sheet the page's own button answers again, during the
fade as well, as focus does. No Return closes a sheet by itself: the button's `onPress` does. A
sheet of buttons only starts the focus on the first of them. Return is still the default button's,
and Space presses the focused one.

## Accessibility

The sheet layer publishes `Role::Dialog` with the modal flag, through the same code as
modals; a declared `dialog` or `alertdialog` role wins and keeps the flag. Bounds are
the placed panel's border box: `a11y::Snapshot::queue_layer` (the root-layer path
popovers use) queues a sheet at the root's child origin moved by `sheet::place`, with
its subtree clipped to `sheet::clip`, exactly as paint does. Both read the current
layout and the window size it used, never the motion sample, so a sheet mid-fade
publishes its final rectangle, descendants publish at their placed positions, and an
oversize panel publishes the part inside the margins. Every input is in the snapshot cache key (layout generation, surface bounds,
scale), so sheets need no per-frame record like popovers' anchor check. While the sheet
is the topmost blocking layer, the root publishes only it and the shown layers after it
(the modal rule). A closed sheet is concealed at apply, so the page returns at
`open: false` and dismissal alone changes nothing published.

Development builds warn "Sheet: set accessibilityLabel so assistive technology can name
the sheet" for an unlabelled sheet layer; production strips the warning.

## Close Window gate

`Renderer::sheet_presented(tree)` is true while some rooted sheet layer that is not
declared hidden is open, or is closed and still in its exit fade (`dismiss` not yet
posted). It is O(root layers) and reads only committed layer state and the motion
deadlines, on the GPUI thread. `Surface::window_items` withdraws Close Window (⌘W)
while it holds, read at render. Restoring at `dismiss` rather than at `open: false`
follows AppKit, where the window cannot close until the sheet has ended and been
ordered out; during the exit fade the wash still covers the window.

The rule is "a sheet is presented", not "the topmost blocking layer is a sheet": a
Picker menu or an Alert opened inside a sheet keeps ⌘W withdrawn, as an attached sheet
does in AppKit, and a modal or popover alone does not withdraw it. About, Minimize, Zoom
and the Edit menu are unaffected (a sheet's text fields keep Cut, Copy and Paste). The
opening commit, the closing commit and the dismissal timer each notify the surface, so
the next render refreshes the item; Close Window's action also rechecks the committed
renderer state and the alert flag when it runs, for a sheet-opening commit not yet
rendered.

## Close button

The same `Surface::window_items` update reconciles the window's red close button with
`sheet_presented`, even without an application menu. It starts enabled, is disabled
once at presentation and restored once at dismissal (after the exit fade). Quiet and
fade frames make no platform call for it. A hidden sheet, a modal or a popover alone leaves
it enabled; a Picker or modal above a sheet does not release it; overlapping sheet
lifetimes do not flicker. `appkit::close_button_enabled` finds the window by identity,
does nothing for GPUI test windows, changes only
`standardWindowButton(CloseButton).setEnabled` (never the yellow or green control) and
never runs from layout, prepaint or paint.

While `sheet_open` holds, AppKit owns the button through its real NSAlert sheet (the app's
alert, About or [Dekto's own alert](alert.md#dektos-own-alert)) or file panel
([file dialog](file-dialog.md)): Dekto makes no chrome call and forgets its
remembered value. The first render after the alert or panel ends reconciles again,
because AppKit may have re-enabled it: disabled if a Dekto sheet remains, enabled if none
does, so a sheet that opens or finishes dismissing under the alert or panel cannot
override AppKit's control. Window removal and Quit follow
[alert](alert.md#window-close-and-quit) and need no enabled write: the Surface and its
native window are disposed together and never reused, and a new Surface starts enabled.
What a click on the main window's button does is decided when it is clicked: it quits, or
asks the app first ([window](window.md#asking-before-a-quit)).

## Invariants

- A surface with no sheets takes no sheet path in any frame (`Sheets::is_empty`).
- Placement, clip and accessibility bounds come from the same layout and window size,
  so painted, hit and published rectangles agree, including mid-fade and after a
  resize.
- Fade frames run no layout compute and no restyle. The platform calls of a painted frame are
  the title bar's wash, given only while a sheet or the notice washes a window with a standard
  title bar, and once before it and twice at its end for the view, and, when its strength changes,
  the look at how the frame is presented.
- A frame presented with the title bar adds no view to it, fills none anew and takes none out.
- The wash of a standard title bar and of the page are one colour and alpha in every frame that is
  presented with the bar, and the bar never shows one the page has not been drawn with.
- No frame is asked of AppKit unless a standard bar's wash changes.
- What is behind an open sheet draws as in a window that is not key, and nothing but its look
  depends on that.
- Nothing outside the panel receives hover, cursor, press or context-menu input while
  a sheet is drawn.

Stage IDs: SH-0, SH-2, SH-3, SH-4, SH-5, SH-7, SH-7b, SH-8, RM-1, AX-PRESS-FOCUS, HUE-1, hue-11c, hue-11f, hue-13, hue-14, hue-15
