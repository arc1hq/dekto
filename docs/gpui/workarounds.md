# GPUI workarounds and private behavior

Each numbered item is a place where Dekto depends on GPUI (or the AccessKit adapter GPUI
embeds) beyond its documented public API: a private behaviour, a missing API worked
around, or an ordering Dekto relies on. Code and other docs cite items by number ("§13"),
so the numbers are stable. Zed citations are `path:line` at the pinned revision (see
[README](README.md)); registry citations name the pinned crate version. Dekto code is
cited by symbol. Each item says what breaks if GPUI changes, which tests catch it, what a
headless test cannot prove, and the upstream API that would remove the workaround.

### 1. End platform composition when Dekto focus moves

GPUI's macOS raw handle names `native_view`, installed directly below the content view
(crates/gpui_macos/src/window.rs:2461; crates/gpui_macos/src/window.rs:1223). Dekto uses
one GPUI focus handle for every TextInput, so a move between fields does not replace
platform focus, and the platform input context keeps the old field's composition. GPUI
has no call that ends the session.

`Surface::commit_composition` therefore commits the old mark in core, then closes a
callback gate (`input_method::Session::end`). It finds and retains the window's GPUI view
by pointer identity among the content view and its direct subviews
(`appkit::native_window`), and calls `inputContext().discardMarkedText()`
(`input_method::macos::prepare`). The discard runs in a foreground task outside every
GPUI update, because AppKit may call the input handler back from inside it and that
callback must be able to lease the surface. `Session::finish` then reopens the gate.
While the gate is closed, input-method edits are dropped (`Surface::composition_edit`).
Turning `secure` on or off on the composing field ends its composition the same way.

A deeper view hierarchy or a changed raw-handle identity can silently make the lookup
return None. Changed AppKit callback timing can expose reentrancy or session leaks.
Non-macOS backends install no reset hook (`input_method::PLATFORM` is `None`); platform
IME equivalence was not verified.

Upgrade check: `tests::composition::tab_mid_composition_commits_in_the_old_input_and_gates_the_new_one`
and the click, destroy, hide and detach cases in `tests::composition`. These inject the
reset hook; they do not prove the AppKit lookup or discard. Manually compose Japanese or
Chinese text, then Tab, click, hide or remove the field. Upstream ask: a public,
reentrancy-safe platform composition reset that can run outside an app lease.

### 2. Public opacity scope around images and cached text

`Window::with_element_opacity` is pub(crate) (crates/gpui/src/window.rs:4461), as is its
getter (window.rs:4554). The public alternative is `Interactivity::paint`
(crates/gpui/src/elements/div.rs:2605): its public `base_style` field (div.rs:2247)
accepts opacity, and paint wraps its callback in `with_element_opacity` (div.rs:2642).
With a default adapter, no element identity and no hitbox, this supplies a style scope
without registering interaction state.

Images (`retained::image::paint`) and paragraphs (the `PaintOp::Text` arm of
`retained::paint::emit`) reuse one retained adapter in paint scratch storage
(`retained::paint::Scratch`). Paragraph cache storage does not grow and no paint
allocates an adapter. Opaque paragraphs paint cached lines directly; only accumulated
opacity below 1 enters the adapter, so ordinary text-heavy frames skip its style
computation. Static translucent paragraphs still pay that scope each frame. Crossing 1
changes only the paint path and never invalidates shaping. Only accumulated ancestor and
paragraph opacity enters the scope; nested span opacity and span colours stay in the
cached runs.

Candidates audited at this pin:

| Candidate                                                                                                                                      | Visibility and decision                                                                                                                                                                                 |
| ---------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `ShapedLine::paint`, `paint_with_underline_handler`, `WrappedLine::paint` (text_system/line.rs:108,129,466)                                    | Public, but no colour/alpha override. `ShapedLine::decoration_runs` and `WrappedLine::decoration_runs` are pub(crate) (line.rs:49,455), so direct recolouring is unavailable.                           |
| `Window::with_element_opacity` / `element_opacity` (window.rs:4461,4554)                                                                       | Both pub(crate); use the public style scope above.                                                                                                                                                      |
| `Window::paint_layer` (window.rs:4783)                                                                                                         | Public ordering/batching scope; has no opacity argument and does not composite an alpha layer.                                                                                                          |
| `LineLayout::runs`, `WrappedLineLayout::runs` (text_system/line_layout.rs:30,361), `Window::paint_glyph` / `paint_emoji` (window.rs:5071,5178) | Public geometry and painters, but manually reproducing wrapping, alignment and decorations is unnecessary. Glyph paint accepts colour; emoji paint takes alpha from the element scope (window.rs:5216). |
| `Interactivity::paint` (elements/div.rs:2605,2642)                                                                                             | Public; selected. Scopes GPUI's existing line painter, including glyphs, colour emoji and decorations.                                                                                                  |

Paragraph shapes hold colours independent of ancestor opacity. Opacity-only patches and
transition frames reuse them without `shape_text`; actual span colour changes keep the
recolour path. `WrappedLine::paint` delegates wrapping, alignment and decorations to
`paint_line` (text_system/line.rs:481), which dispatches emoji and monochrome glyphs
separately (line.rs:744,751). The scope therefore also applies ancestor alpha to colour
emoji, whose painter ignores run colour.

New Interactivity side effects or changed opacity multiplication could invalidate this
adapter. Upgrade check: `retained::image::tests::public_opacity_adapter_reaches_sprite`,
the image scene tests, `tests::paragraphs::ancestor_opacity_multiplies_text_paint`,
`tests::paragraphs::opacity_patches_reuse_shapes_and_preserve_span_colours`,
`tests::paragraphs::opaque_paragraphs_bypass_adapter_including_after_a_fade` and
`tests::animation::border_color_and_opacity_ease_without_reshaping_text`. Headless text
uses underline probes, so emoji rasterization and GPU output still need a live check.
Upstream ask: a public lightweight `Window::with_element_opacity`, to stop depending on
the broader Interactivity style and paint contract.

### 3. closest_index_for_x is not sufficient for grapheme caret placement

GPUI compares glyph starts and generally returns EOF after the last glyph start; its
single-byte special case uses half-width (crates/gpui/src/text_system/line_layout.rs:80).
A glyph start can be inside an extended grapheme. `retained::input::nearest_grapheme`
floors GPUI's answer to a scalar boundary, takes that grapheme cluster and its two
neighbours, and compares `x_for_index` distances; earlier candidates win ties. Changed
shaping or index semantics can misplace carets.

Upgrade check: `tests::input::clicks_land_on_the_nearest_grapheme_boundary_never_inside_one`,
which includes real-font runs. Upstream ask: a grapheme-aware nearest-caret API with
documented EOF, ligature and tie behaviour.

### 4. Focus-host div and synthetic AccessKit hierarchy

GPUI's builder namespaces synthetic IDs and appends pushed children to the current
parent; it exposes mutable parent data (crates/gpui/src/window/a11y.rs:335;
crates/gpui/src/window/a11y.rs:346). Dekto builds the snapshot in the surface element's
prepaint (`retained::a11y::SharedSnapshot::build`) and publishes it through the host
callback (`SharedSnapshot::emit`). After every push it overwrites the host's flat child
list with the real roots and sets the host's active descendant (`Publication::attach`);
otherwise descendants would have two parents. The host stays the actual focus. Synthetic
nodes use physical window coordinates and no transforms (`retained::a11y::physical_bounds`).

A callback phase or order change, or a GPUI transform or reparenting change, could
corrupt hierarchy, focus or bounds. Upgrade check: the consumer update tests in
`retained::a11y::tests` and the semantic property test `retained::a11y::semantics_tests::random`,
plus VoiceOver navigation of nested views, clipped content and virtual lists. Upstream
ask: a nested synthetic-subtree builder with an explicit coordinate space and an
active-descendant contract.

#### TextInput settable value

TextInputs publish `read_only` when `editable` is false, including multiline fields
(`retained::a11y::input_semantics`). The pinned macOS adapter allows the
`setAccessibilityValue:` selector when text ranges are supported and the node is not
read-only, or when SetValue is advertised (accesskit_macos-0.26.3/src/node.rs:1238), and
sends a string value as `SetValue` with `ActionData::Value` (:555). Dekto publishes the
input value directly, without TextRun children, so the consumer reports
`supports_text_ranges() == false` and SetValue alone decides the gate. A TextInput that
is `editable` and whose accessibility state does not declare `disabled` advertises and
listens for SetValue (`Actions::on_input`, from `shared_semantics`, so realized nodes
and unrealized list rows agree); a read-only or disabled one advertises Click, Focus
and optionally ScrollIntoView only. Any live node change, an `editable` patch included,
dirties the full accessibility snapshot (`Renderer::apply`); the in-place refresh in
`SharedSnapshot::build` covers only native Slider, Stepper and split divider values.

A string SetValue reaches `application::accessibility_request`, the one body of every
GPUI listener, which routes it to `set_text` instead of `AccessibilityAction::request`
(a numeric SetValue keeps the slider path, where an input ignores it). `set_text`
re-validates the target (`Renderer::text_settable`) and applies one ranged
`EditCommand::Replace` over the whole text through `Surface::edit_input`, the path a
paste takes ([text input](components/text-input.md#assistive-value-set)).

The selector gate does **not** make `AXValue` report as non-settable on macOS 26.5.1. A
live AX probe of both field kinds finds that AppKit calls the gate, receives false, then
falls back to `respondsToSelector(setAccessibilityValue:)` in
`_accessibilityConvenienceIsAttributeSettable`. AccessKitNode implements the setter
unconditionally and inherits no `accessibilityIsAttributeSettable:` implementation, so
`AXUIElementIsAttributeSettable(AXValue)` returns success/true for read-only and disabled
fields too. `AXUIElementSetAttributeValue` on such a field also returns success, but the
false selector gate stops the setter from running, and the value stays unchanged; were
a request to arrive anyway, `text_settable` refuses it. An upstream adapter fix must make
the settable query honour the same eligibility policy; no Dekto publication change that
keeps input semantics is known to do so. Hiding the input from accessibility would
remove the query target at the cost of all assistive access, so it is not an acceptable
workaround. Probed live in desk-14 (61986c26): AppKit runs the setter on an editable field,
focused or not, single-line or multiline; `AXValue` reads the new text back one frame later
(about 6–13 ms), when the next frame republishes the snapshot.

The test bench's card 16 ("Multiline text") ends with one input of each refused kind for a
desk check: "Read-only field" (`editable={false}`, value "Read-only value") and
"Disabled field" (`accessibilityState={{ disabled: true }}` only, still `editable`,
value "Disabled value"; TextInput has no `disabled` prop, so the bench greys it itself
with its `fieldDisabled` style: the text only, `#bebebe` in Light and `#565656` in Dark,
the 190 and 86 desk-16 read from a disabled NSTextField, which keeps its enabled border
and fill). A set on either should leave
the value unchanged while `AXUIElementIsAttributeSettable(AXValue)` still reports true.
Dekto inputs expose their accessibility label as `AXTitle` (desk-14), and a card enters
the AX tree only once it has been scrolled into view.

### 5. Accessibility action lifecycle and Blur fallback

GPUI clears listeners only at an active frame start (crates/gpui/src/window/a11y.rs:275);
an unmatched Blur falls back to window blur (crates/gpui/src/window.rs:7377).
`SurfaceElement::paint` registers listeners only while the adapter is active
(`SharedSnapshot::take_targets` returns nothing otherwise), so an inactive window never
accumulates them. The host and every published node handle Blur. Published nodes listen
for it but never advertise it (`Actions::listened`), so GPUI's fallback never blurs the
window and ends keyboard input. Blur clears Dekto focus when its target is the focus
target or the surface root (the host node's request), and never touches GPUI focus. A
delayed request revalidates the node's eligibility inside the surface lease when it runs
(`application::accessibility_action`, `Renderer::accessibility_action`).

New listener retention, delivery or fallback rules could accumulate listeners or steal
keyboard focus. Upgrade check:
`retained::a11y::actions::tests::listeners_are_handed_to_paint_only_while_the_adapter_is_active`,
`tests::accessibility::stale_and_ineligible_targets_are_inert` and
`tests::accessibility::blur_clears_dekto_focus_and_keeps_gpui_focus_on_the_host`. Headless
action tests invoke the registered body, not a live adapter. Upstream ask: documented
replacement semantics for synthetic-node listeners and an explicit handled Blur result.

### 6. IME candidate bounds between edits and paint

The macOS `firstRectForCharacterRange` bridge ignores `actualRange`, returns the handler
rectangle directly, and turns None into an all-zero screen rectangle
(`crates/gpui_macos/src/window.rs:3491` at the pinned revision). Multiline
`bounds_for_range` therefore returns only the first visual-row fragment, including a
caret-width rectangle for an empty range. `selection_bounds_for_range` returns individual
row fragments; macOS does not call that API at this pin.

`PlatformInputHandler::compute_ime_candidate_bounds` (`gpui/src/platform.rs:2175`) walks
backward through UTF-16 indices to locate the start of the caret's visual row. Each
multiline query uses chunk-prefix binary searches, bounded chunk-local UTF-16 conversion
and row lookup. Only the requested row is shaped, and one most-recent query shape is kept
by revision, byte range and look. Cold row-detail cache misses keep InputLines' chunk
materialization costs, which can be large for a single long paragraph. First-fragment
queries never enumerate intervening selected rows.

Before every geometry callback, `Renderer::sync_input_ime` consumes core damage for just
the routed input and, for the focused input, applies the clamp and inner caret reveal
that the next layout would ([§15](#15-multiline-textinput-scrolling-keeps-its-own-offset-not-a-scrollhandle)).
AppKit queries right after native edits or `setMarkedText` therefore see current text,
wrapping and scroll offset without waiting for paint or JS. Row shapes are produced on
demand at the last recorded content width; multiline geometry never falls back to old
glyphs or clamps new rows into the previous viewport. Only inputs without a recorded
content box, invalid ranges and unrouted inputs return no geometry. Multiline reversed,
out-of-range and half-surrogate ranges are rejected, and so are non-finite points. Finite
point hits clamp above and below the row span and past row ends, using a binary row
search and the single-line grapheme hit algorithm ([§3](#3-closest_index_for_x-is-not-sufficient-for-grapheme-caret-placement)).

All multiline query rectangles pass through `MultilineState::ime_to_window`, which
subtracts the input's own scroll offset exactly as paint's `row_origin` does; point
queries derive their inverse from that same mapping. The offset is read live from the
node's scroll state, the value paint draws with (`Frame::at_offset`), never from a copy
stored with the last frame. The single-line stale-shaping and clamp fallback is
separate. Focused multiline paints invalidate platform coordinates when text or caret,
content, clip, scale, line height or the inner scroll offset changes, and identical
geometry does not invalidate again (`InputState::refresh_multiline_coordinates`). The
offset is part of that key because a wheel moves the composition's rows even while the
caret is scrolled out of view. A query cannot foresee ancestor scrolling or a content
box that layout then moves or resizes (an outer caret reveal, a constrained height). The
candidate then moves once: the key holds the edit revision and the content box, so the
paint after the edit invalidates and AppKit queries again.

Upgrade check: `multiline_ime_*` in `retained::input::multiline_ime_tests` and
`tests::typing`, the IME and coordinate tests in `retained::input::multiline_scroll_tests`,
and the single-line geometry tests.
Headless tests do not prove AppKit screen conversion or real-font glyph placement. The
manual check (MTI-9) covers Japanese and Chinese composition across soft wraps and empty
paragraphs, candidate placement at the caret-row start right after edits, and placement
after internal or ancestor scrolling, resize and focus changes.

### 7. Animation scheduling: one coalesced next-frame request

GPUI exposes next-frame invalidation through `request_animation_frame`
(crates/gpui/src/window.rs:2942): it queues `on_next_frame`, which notifies the current
view (window.rs:2922). Every call pushes its own callback; GPUI does not coalesce them.
Dekto coalesces per source: each site below requests at most once per drawn frame,
whatever the number of rows, spinners or rehover recordings.

- **Native animation demand**, at the end of `Renderer::paint`
  (`Animations::request_frame`): one request when the final recording drew motion and
  reduce motion is off. While a sheet fades the surface asks instead
  (`TitlebarWash::next_frame`), also once per frame, with `on_next_frame`
  ([§18](#18-a-frame-in-one-transaction-with-the-title-bar)).
- **Measured-list continuation**, at the end of `Renderer::layout`: one request per
  measurement frame (`list::Measurement::continuation`) while a measured or windowed
  estimated list still has rows to measure under the shared budget. It is independent of
  reduce motion, because it completes layout rather than decorative motion.
- **Other layout completions**: a table whose first column mirror needs another frame
  (`Tables::take_unresolved`, in `Renderer::layout`); a split container whose
  capped resolution continues (`SplitLayout::continuing`, one request per such
  container); a popover whose anchor width or published placement moved (end of
  `Renderer::paint`).
- **Autoscroll**: text-selection and reorder autoscroll, in `SurfaceElement::paint`.

`retained/animation.rs` stores running loops by core identity, outside NodeState.
Immediately before layout, prepaint reads `BackgroundExecutor::now()` once
(crates/gpui/src/executor.rs:192) in `Animations::begin_frame`. Rehover's second layout
and recording use that same time. The epoch begins with the surface's first active
animation frame and survives stopping, detaching and list-window eviction. Every spinner
uses its elapsed phase modulo one second. Empty animation storage skips the clock and all
per-node animation lookups; prepaint tests emptiness once and recording reuses the
frame's active flag. Colour is cached from the effective style, with a gray fallback;
accumulated opacity applies at recording time.

Only a positive visible arc sets the frame's painted flag; each recording resets it
(`Animations::begin_recording`), so only the final recording decides demand. Hidden,
clipped, scrolled-out, unrealized, detached and destroyed indicators request no further
frames. `App::reduce_motion()` (app.rs:1405) freezes loops at angle zero and suppresses
requests; `set_reduce_motion` refreshes windows (app.rs:1411). GPUI does not connect that
flag to a platform preference at this pin; Dekto sets it from the macOS setting
(`motion::Preference`, see [appearance](components/appearance.md)).

Paint-field transitions (`background`, `border_color`, `opacity`) share this clock and
demand rule, in a second map of the same storage keyed by core identity, so an indicator
can spin and fade at once and NodeState does not grow. `Renderer::refresh_style` compares
the old and new decoration; a changed field of a node painted in the previous drawn frame
starts from the value it last drew, with the after-change effective style's timing. The
decoration always holds the target, and recording draws the eased value. GPUI's
`linear`, `quadratic`, `ease_in_out` and `ease_out_quint`
(elements/animation.rs:490,495,500,510) are the curves. A transition's clock starts at
the first frame that draws it. Each painted frame then drops every transition its final
recording did not draw (`Animations::end_frame`), so hidden, culled, detached and
unrealized nodes snap and request nothing. Reduce motion snaps without requesting.
Because rehover can start a transition after prepaint found nothing animating, paint
reads the clock again before each recording when prepaint did not
(`Animations::ensure_clock`). Paint-field frames do no Taffy work.

Margin transitions share the same storage, eligibility, after-change timing, interruption
and cancellation rules. Only styles with a positive transition duration read the old
margin from the existing converted layout style (or the in-flight tween target); no margin
cache is kept, and NodeState stays 200 bytes
(`retained::nodes::size_tests::node_state_size_stays_compact`). Before `convert_styles`,
layout samples active margins at `begin_frame` time (`Animations::sample_margins`) and
queues exactly their nodes for restyle. The sampled point edges override the target's
point edges with the same device scaling as `container_style`; an auto edge keeps Taffy's
auto (`layout::sampled_margin`). Taffy recomputes the dirty
ancestor path and sibling positions; hit regions and accessibility bounds follow layout.
Dropping an undrawn margin queues restoration of its target style, so a revealed or
re-realized node cannot keep a stale sampled layout. Measured (estimated-mode) row
descendants snap (`Animations::cancel_margin`) to avoid remeasurement every frame;
fixed-extent row descendants animate within the unchanged row extent. Edges interpolate
linearly in points. A margin edge is finite logical points or auto (v60); auto is not
interpolable, so each edge animates only when it is points before and after the change,
and an edge that becomes or stops being auto changes at once while the others animate
(`Animations::margin_motion`, `Animations::start_margin`; `point_margin` reads an auto edge
back as `None` instead of reaching a panic). There are no percentage margins. Switch declares 150 ms ease-out on
its track background and thumb margin; all frames run natively and reduce motion snaps.
Opacity over text uses the public paint scope in
[§2](#2-public-opacity-scope-around-images-and-cached-text): animation frames reuse
cached shapes, without `shape_text`, paragraph rebuilds or measurement.

Arc geometry uses `PathBuilder::stroke`, `arc_to` and `build` (path_builder.rs:88,155,244),
then `Window::paint_path` (window.rs:5005), which applies the recorded content mask and
scales the vertices. The arc is clipped to its content box and ancestors. Tests in
`tests::animation` advance the fake executor clock (executor.rs:215), inspect scene
vertices and run `simulate_next_frame` (window.rs:2952). They cover paint-phase requests,
culling, phase continuity, reduce motion and zero style or layout writes on a JS-free
surface.

Upgrade check: `tests::animation`,
`tests::list::measured_rehover_defers_a_second_compute_to_the_next_native_frame`, and the
incremental, hover, focus and scroll suites. Delivery while occluded or minimized and the
on-screen appearance are unverified.

### 8. Atlas retirement through `App::drop_image`, deferred past the frame

`App::drop_image(image, current_window)` removes atlas entries from every window and must
receive the leased current window explicitly (crates/gpui/src/app.rs:3217); the window
removes every frame key (crates/gpui/src/window.rs:5427). Atlas upload is keyed by image
identity, independent of the Rust Arc lifetime (crates/gpui/src/window.rs:5329), so
dropping our Arc alone never frees GPU data. When the decoded-image cache evicts an entry,
`SessionCore::clear_evicted_images` clears the node references at once and calls `drop_image`
in a `cx.defer` effect that runs after the enclosing GPUI update, so no sprite of the frame
being assembled is removed. Dekto relies on deferred effects running after that update's
paint, and on `drop_image` removing the atlas entry immediately.

Upgrade check: `tests::image_loading::eviction_defers_actual_atlas_drop_until_after_current_update`
checks the real atlas entry before and after the deferred effect. Not proven: that
physical VRAM shrinks (driver behaviour). Upstream ask: automatic atlas retirement tied to
image lifetime, or a documented explicit retirement contract.

### 9. Quad-run layers depend on scene ordering

Scene layers share an order; primitives are sorted and batched by kind and order
(crates/gpui/src/scene.rs:98; crates/gpui/src/scene.rs:151). Quads that share an order
draw in insertion order, but sprites and paths are other primitive kinds. Dekto groups
each maximal run of consecutive quads into one `Window::paint_layer` over the run's
visible union (`retained::paint::paint_quad_run`), never combining sprites or paths with
that run; a lone quad paints without a layer and keeps its own scene order. Any non-quad
op ends a run (`retained::paint::Scratch::quad`): text, images, inputs, date rows and
`PaintOp::Path`, so an activity arc stays between its background and border. A drop
shadow (`PaintOp::Shadow`, v64) ends a run too and paints outside any layer: shadows sort
before quads of the same order (`PrimitiveKind` lists `Shadow` first), so a shadow inside
a run's layer would draw under every quad of that run, an earlier card's fill included.
Changing the overlap or order calculation, or primitive tie ordering, can move borders and
backgrounds across text and images.

GPUI orders and culls a shadow by its moved box, not by the blur it draws up to three
radii around it (crates/gpui/src/window.rs:4825; the margin is added only in the shader).
A shadow whose moved box misses its content mask is dropped though its blur would reach
in, and a later primitive that meets only the blur has no order against the shadow, as a
quad that meets only a text line's escaped ink has none against it (below). The
element renderer's `div` draws shadows the same way without a layer, so the differential
oracle orders shadows against quads and underlines by their moved boxes only
(`tests::oracle::stacking`).

The union keeps every order relation only between primitives that GPUI orders by their own
bounds. GPUI paints each text line inside a layer over the line's box
(crates/gpui/src/text_system/line.rs:556, `line_paint_bounds`), so the line's glyphs and
underlines take that box's order wherever they land. A line height below the font's ascent
and descent puts ink outside the box. A quad that meets that ink but not the box then has
no order against it: its order comes from the other primitives it meets. A lone later quad
can get the line's own order and then draws under the ink (an order's quads draw before its
sprites and underlines). A run's union layer that also meets the box draws the quad over
it. The element renderer draws each quad alone, so the two renderers can differ there.
Neither keeps tree order for a later sibling that meets only the ink: its background can
draw under the earlier paragraph's ink when no quad in its layer meets the line's box. A
quad that meets the line's box is ordered against everything the line paints by tree
order in both renderers, wherever the ink lands. The differential oracle therefore leaves
out of its stacking comparison only the pairs of an underline outside its row's box and a
quad that misses the line's box (`tests::oracle::escaped_ink`, `EscapedRow::orders`; the
box is GPUI's private `line_paint_bounds`, copied as `tests::oracle::line_box`), and
compares the same underline against every quad that meets the box. Checked by
`tests::differential::ink_outside_its_line_box_is_left_out_of_the_stacking_comparison`
(diff-2) and `tests::differential::ink_is_compared_against_quads_that_meet_its_line_box`
(diff-3).

GPUI orders each primitive by its bounds within its content mask
(crates/gpui/src/scene.rs:87), and draws a quad without a fill as its edge strips, each
masked to its strip (`Window::paint_quad`, crates/gpui/src/window.rs:4956). A run's union
layer orders the run's whole boxes, while the element renderer orders each strip alone,
so two primitives whose drawn areas do not meet can be ordered differently by the two
renderers. They share no pixel. The oracle compares only primitives whose drawn areas
meet, and keys a quad by its content mask too, so a border's strips are compared one by
one. Checked by `tests::differential::quads_are_stacked_only_where_they_are_drawn`
(diff-3).

Upgrade check: the stacking comparison of the differential oracle (`tests::oracle`) and
`tests::images::ready_image_scene_geometry_radius_opacity_order_and_reuse`. If
`paint_line` stops layering a line over its box, or orders its ink by where it lands,
the ink test above fails: drop `escaped_ink`. If `line_paint_bounds` changes, change
`tests::oracle::line_box` with it. If `paint_quad` stops drawing a quad without a fill as
strips, the strip test above fails at its one-strip assertion. Upstream ask: documented
painter-order layer semantics, or a bulk quad API that preserves arbitrary insertion
order; a line layer over the line's ink, not its box.

### 10. Layout rounding and rectangular clipping are mirrored

Dekto duplicates GPUI's crate-private half-toward-zero, device and stroke rounding and its
absolute edge snapping (`retained::layout::round_half_toward_zero`, `device`, `stroke`,
`snapped`; crates/gpui/src/util.rs:130; crates/gpui/src/taffy.rs:356). The persistent
Taffy tree runs in device pixels with Taffy rounding disabled
(`retained::layout::rooted_taffy`); GPUI-compatible snapping happens later. A rectangular
ContentMask clips primitives; rounded corners do not create rounded descendant clips
(crates/gpui/src/window.rs:2458; see the Clipping paragraph of `retained::paint`). A GPUI or
Taffy conversion, rounding or clipping change can make retained geometry differ from
divs.

Upgrade check: `tests::differential`, the style mapping test
`retained::tests::layout_style_maps_every_field_in_device_pixels`, and the bounds,
paragraph, scroll (`tests::scroll`) and scaled-image cases. Upstream ask: public style
conversion and snapping helpers, plus a documented mask coordinate and shape contract.

#### Culling long clipped child lists

Long clipped child lists cache a split per layout generation (`Traversal::child_order`).
Absolute children, and children declaring any non-zero point or percent inset in their
base style or any overlay style (hover, pressed, focus, drop, selected), go into a side
list even while the overlay is inactive. Direct native-list rows are exempt, because their
own position and inset are ignored. The remaining flow extents must have non-decreasing
starts and ends; negative margins and overflowing descendants still trigger the geometry
fallback. At most 128 side children are probed per frame (`MAX_SIDE_CHILDREN`); larger
sets scan the original child list once. This caps exception work while allowing the 100
exceptions in the 10,000-row `many_absolute` benchmark. Both paths are O(N) worst case,
never quadratic. Ordered flow candidates and side entries merge by tree index using
iterators and the retained traversal stack, preserving paint and hit order without
per-frame allocation. A stable clipped frame examines O(log N + visible + side) extents.
`render_timing --position-only` reports mount, unchanged and scroll frames for 10,000
rows with no absolute children, one middle absolute child, or every hundredth absolute.

A wrapping container (`flex_wrap: wrap`, v55) starts each line again at its main-axis
start, so its flow extents fail the order check and every frame tests each child against
the clip: linear, never quadratic, and correct whichever path runs. When the check passes
by chance (one child per line, ends non-decreasing), the main-axis search keeps every
child and the clip test still checks both axes
(`tests::flex_wrap::one_item_per_line_in_widening_order_keeps_the_search_and_paints_what_is_visible`).
`render_timing --wrap-grid-only` compares scroll frames of 2,000 tiles in one wrapping
row with the same tiles in a column of 200 single-line rows: 2,001 extent reads a frame
against 140 to 151, counted in the debug gate
(`tests::flex_wrap::a_wrapped_grid_paints_exactly_its_visible_tiles_by_testing_each_one`
pins the linear cost at 400 tiles). A search along the cross axis, where lines are
ordered, is possible and not built.

### 11. Retained shaping, alignment hit tests and headless probes

GPUI rotates and clears two layout-cache generations each frame
(crates/gpui/src/text_system/line_layout.rs:584). Dekto keeps the WrappedLines it painted
and caches unwrapped and last wrapped widths (`retained::text::Shaped`, held by
`ParagraphState`); an unchanged paragraph is never shaped again. It adjusts hit-test x for
each aligned wrapped row (`retained::text::row_shift`; crates/gpui/src/text_system/line.rs:530).
Font-cache or lifetime, wrapping or alignment changes could leave stale measurements or
wrong span targeting.

The retained measure answers each Taffy probe at its own wrap width: its memo returns
the max-content shaping for every probe without a wrap width
(`retained::text::ParagraphState::measure`). GPUI's own text element does not. Its
`TextLayout` answers a probe without a wrap width (min- or max-content) from the size it
measured last, at whatever width that was (crates/gpui/src/elements/text.rs:662-669; only
a truncated layout is excluded). The answer then depends on the probes Taffy made earlier
in the frame. Example: a row item that declares `width: 0` and `basis: 0%` is measured at
a 0pt wrap width first, then at max-content for its unresolvable basis. `StyledText` then
reads its paragraph as 0pt wide, narrower than its unwrapped line (fl-5's differential
divergence, diff-1). The differential oracle therefore measures paragraphs with a copy of
`StyledText`'s measure, paint and hit test minus that cache (`tests::legacy::text`). It is
checked by `tests::differential::a_percent_basis_row_measures_its_text_unwrapped_after_a_narrower_probe`.
Upstream ask: key `TextLayout`'s measurement cache by wrap width, so an intrinsic probe
never reads a wrapped size.

Upgrade check: `tests::paragraphs`, the incremental and oracle suites, and the memory
tests in `crates/dekto-gpui/tests/memory.rs`. Re-diff `src/tests/legacy/text.rs` against
the new crates/gpui/src/elements/text.rs (`StyledText` and `TextLayout`: measure, paint
and hit test) and carry every upstream change except the cache into the copy; no test
fails when the copy goes stale. Headless glyphs rasterize nothing; tests
use underlines to expose text colour and geometry (`tests::probe`;
crates/gpui/src/platform.rs:1647). Scene success cannot establish real font
rasterization or presentation. Upstream ask: stable retained text-layout handles,
alignment-aware hit testing and inspectable headless glyph paint data.

### 12. Image byte format and frame-index preconditions

GPUI RenderImage stores BGRA despite image::Frame's RGBA-named container
(crates/gpui/src/assets.rs:42); paint_image expects a valid frame index and can panic on
invalid caller-supplied data (crates/gpui/src/window.rs:5335). Dekto independently bounds
dimensions, area and byte length and constructs exactly one frame
(`retained::image::ReadyImage::from_bgra`), and always paints frame zero
(`retained::image::paint`). A format, channel-order or frame contract change can swap
colours or invalidate upload assumptions.

Upgrade check: `retained::image::geometry_tests::bitmap_seam_rejects_invalid_frames_and_preserves_bgra`,
then view a red, blue and translucent image on screen. Upstream ask: a typed BGRA frame
constructor and fallible frame validation at the public paint boundary.

### 13. macOS adapter focus state, platform filter and AXFocused=false

Dekto's update is correct at the source: the focus-host div is GPUI's focus
(crates/gpui/src/elements/div.rs:2427; crates/gpui/src/window/a11y.rs:564), its active
descendant is the Dekto node (`Publication::attach`), and the consumer resolves that to
the focus (accesskit_consumer-0.38.0/src/tree.rs:544). The macOS adapter still reports
nothing focused. GPUI makes the window key inside `open_window`
(crates/gpui_macos/src/window.rs:1314; crates/gpui/src/window.rs:1677) and only then calls
`a11y_init` (crates/gpui/src/window.rs:1755), which creates the adapter with the view
marked unfocused (accesskit_macos-0.26.3/src/subclass.rs:157). Only a later become or
resign key updates that state (crates/gpui_macos/src/window.rs:3251). Until then the
consumer has no focus (accesskit_consumer-0.38.0/src/tree.rs:540): every AXFocused is
false, the view's focused element is null (accesskit_macos-0.26.3/src/adapter.rs:248),
and no AXFocusedUIElementChanged is raised.

Measured on 2026-11-11 with a packaged app at the same pin: AXFocused=true on a field moved
Dekto focus but kept reading false; after another app was made frontmost and the window
back, it read true and the notification arrived. The application's AXFocusedUIElement was
the AXWindow throughout, even after that cycle. The adapter subclasses the content view
(accesskit_macos-0.26.3/src/subclass.rs:229), while GPUI's first responder is a subview
(crates/gpui_macos/src/window.rs:1224). That probably explains it, but it is not
verified. Dekto cannot reach the adapter: it is private to gpui_macos and the workspace
forbids unsafe code. Upstream ask: seed the adapter with `isKeyWindow` right after it is
created, and expose focus from the first responder.

#### Platform filter and focused list rows

The adapter exposes only children that pass `common_filter`
(accesskit_macos-0.26.3/src/node.rs:1332). A child outside a clipping parent survives only
if it is focused, or if its nearest sibling on one side intersects the parent
(accesskit_consumer-0.38.0/src/filters.rs:18; accesskit_consumer-0.38.0/src/filters.rs:66).
A list row that holds focus beyond the neighbour row fails both tests, so the adapter
destroys the row's subtree, focused node included (accesskit_macos-0.26.3/src/event.rs:253).
That happens even while the host is focused, and it also drops a focused row while the
view is unfocused. A list therefore waives `clips_children`, which only this filter reads,
while one of its published rows holds focus (`retained::a11y::lists::publishes_focus`,
applied in `Snapshot::realized`). Scroll containers on the published focus path waive
their clip too (`Snapshot::preserve_scroll_focus`). A list declared `none` keeps its bare
Group either way, so its rows never move.

#### AXFocused=false and adapter mappings

AXFocused=false sends Focus to the root only when the root is focusable
(accesskit_macos-0.26.3/src/node.rs:639). GPUI's root Window has no Focus action and is
never the tree focus, so nothing reaches GPUI. AppKit documents that false cannot
unfocus, so Dekto keeps Blur for platforms that send it. These are adapter mappings, not
gaps in what Dekto publishes (`retained::a11y::describe` publishes busy, selected,
expanded and toggled):

- A checkbox maps to `toggled != False`, so mixed reads true
  (accesskit_macos-0.26.3/src/node.rs:325): an AX client reads AXValue 1 where AppKit's mixed NSButton
  reads 2 (desk-3, on screen). Dekto publishes `Toggled::Mixed` (`a11y::semantics_tests`). Publishing a
  numeric value of 2 without `toggled` would make the adapter return 2 (node.rs:335), but its value-change
  event for a number is queued after the others (event.rs:268), and accesskit_consumer-0.38.0 visits
  updated nodes in `HashSet` order (tree.rs:65, tree.rs:653). A select-all box that turns mixed when its
  focused child toggles could then be announced in place of the child, so Dekto does not do it.
- A Tab without a selection reads false (accesskit_macos-0.26.3/src/node.rs:330).
- 0.26.3 has no expanded or busy accessor.
- The adapter raises focus, value, title, selection, destroyed and announcement
  notifications, but never AXLayoutChanged (accesskit_macos-0.26.3/src/event.rs:60;
  accesskit_macos-0.26.3/src/event.rs:295).

Upgrade check: `tests::accessibility::an_off_window_focused_row_is_published_and_is_the_consumer_focus`
walks the filtered hierarchy with the host both focused and unfocused. Then repeat the
key-window probe on macOS: launch, set AXFocused before any activation change, and read it
back.

### 14. Windowed-list range requests leave the frame through `App::defer`

Native `list_range` requests are computed once per drawn frame from final geometry
(`Renderer::list_requests`), at the end of `SurfaceElement::paint`, after a possible
rehover layout (`Surface::deliver_frame_output`). The event callback may re-enter the
surface, so it must not run while the surface entity is leased. Dekto hands the events to
`cx.defer` (crates/gpui/src/app.rs:2480). GPUI draws inside an app update whose final
`finish_update` flushes effects, and a defer effect runs its callback there
(crates/gpui/src/app.rs:1437; crates/gpui/src/app.rs:2299), after the lease and the frame
end and before the next platform event. Rendering diagnostics (`Surface::deliver_diagnostics`)
and focus events use the same path. If GPUI ran deferred effects inside the draw, the
callback could re-enter the leased surface.

Upgrade check: the headless request tests `tests::list::windowed_requests_*`, which record
events through the production callback (`headless::Headless::with_events`), and the
runner's end-to-end windowed tests in `crates/dekto-runner/src/tests/windowed.rs`.
Upstream ask: a documented end-of-frame hook that runs outside entity leases.

#### Reservoir trimming ignores singleton pins

Windowed reservoir trimming (SEC-5b) ignores a mounted one-row run only when it is the current
focus row, the source row of a reorder drag, or the governing sticky marker at the visible
start (`retained::list::run_needs_trim`, `RequestPins`). `Windowed::request` queries
`StickyIndex::active` in O(log H), including nonsticky boundaries and regardless of
drawable state. A pin outside the trim interval therefore causes no requests during
covered travel. A stale focus or header pin, any other singleton, or a larger run still
triggers trimming. Coverage and layout gaps, the requested range and focus calculation,
viewport-travel hysteresis and identical-request suppression are unaffected. The
regressions in `tests::windowed_hostile` simulate reservoir answers with the predecessor
pin (SEC-11) and compare requests across a 5,000-row section against a list without metadata, plus
distant focus, stale header and unrelated singleton cases.

### 15. Multiline TextInput scrolling keeps its own offset, not a `ScrollHandle`

GPUI's `ScrollHandle` is state of one `div` (crates/gpui/src/elements/div.rs:4343). The
div's own wheel listener adds the whole delta to its offset and passes no remainder
outward (crates/gpui/src/elements/div.rs:3444). The div clamps the offset against its
laid-out children. `uniform_list` keeps a separate handle with its own item-height model
(crates/gpui/src/elements/uniform_list.rs:80). Dekto draws one custom element with no GPUI
divs inside. Neither handle gives innermost-first routing with an outward remainder
([protocol](../protocol.md), Events), and neither can take an extent from a text model.

Multiline measurement, painting, caret and IME queries, hit testing and scroll extents all
wrap at the unsnapped logical content width minus `CARET_WIDTH`
(`retained::input::multiline_content_width`); only the painted clip follows snapped box
edges. Deriving the width from snapped absolute edges let a paragraph at an exact
threshold measure two rows and paint one (MTI-WRAP).

A multiline input therefore stores its vertical offset in the same retained
`OrdinaryScroll` as a ScrollView (`retained::scroll::OrdinaryScroll`). The renderer gives
it vertical scroll state whatever its props say (`retained::node_scroll_axes`). Paint
records it as a scroll region inside its nearest scroll ancestor
(`retained::paint::record_input`).

- **Clamp.** The extent is rows at the measured width times the snapped line height, minus
  the content-box height. Rows come from `InputLines`, not Taffy's scroll size, and the
  clamp runs in the same pass as the containers' clamp (`Renderer::clamp_scrollers`).
- **Auto-grow.** An auto-growing input below `max_lines` has extent zero. It passes the
  whole wheel delta outward.
- **Caret reveal.** Only the focused input reveals its caret. The caret row is recomputed
  only when the edit revision, the measured width or the wrap generation changes, so a
  wheel position survives idle frames. The inner reveal moves the offset the least: a
  caret row above the viewport becomes its top row, one below it sits flush with the
  content box's bottom (MTI-5), and one inside it leaves the offset alone. After a native
  edit or caret move (`Renderer::post_text_change`), layout reveals the caret row in the
  input's scroll ancestors through `Renderer::reveal_rect`, not the input's border box
  (`Renderer::reveal_input_caret`). Horizontally, that rectangle spans the content box,
  because the caret's x needs a shaped row and layout has none.
- **IME queries.** The inner reveal is one function, `MultilineState::reveal_caret`, which
  an IME query ([§6](#6-ime-candidate-bounds-between-edits-and-paint)) also runs, after
  clamping, so a query between a native edit and the next paint answers with the offset
  that paint draws. The query runs no layout. It uses the last layout's content box
  height, or, for a field whose last box was exactly its measured content height, the
  height its current rows give (`MultilineState::predicted_viewport`). The reveal is keyed
  like layout's, so layout finds it done and a wheel position survives repeated queries.
  If layout then produces another viewport height, it reveals again against its own, and
  §6's invalidation sends AppKit back for the moved caret. The outer (ancestor) reveal
  stays in layout.
- **Paint.** Only rows inside the scrolled clip are shaped and painted. The placeholder's
  wrap is kept per width, so an idle empty field wraps and shapes nothing
  (`retained::input::multiline::PlaceholderLines`).
- **Non-finite deltas.** A NaN or infinite wheel component is ignored for every container
  before routing (`Renderer::scroll`).

Tests: `retained::input::multiline_scroll_tests`. If a later GPUI pin gains a
remainder-passing nested scroll API, it still could not drive this retained element.
Upgrade check: only GPUI's `ScrollDelta::pixel_delta` conversion, which the wheel listener
in `SurfaceElement::paint` calls with `Window::line_height`.

### 16. Multiline TextInput keys and pointer use no GPUI text-editing API

Pinned GPUI has no text view or line-navigation API to reuse. Its only per-row hit
primitives are `LineLayout::x_for_index` and `closest_index_for_x`
(crates/gpui/src/text_system/line_layout.rs:109, :79), which act on one shaped line. Keys
reach the surface as raw `Keystroke`s in its key-down listener (`Surface::render`, then
`dispatch_key` and `Surface::input_key`). Dekto maps them itself
(`retained::input::multiline_key_action`) before platform text input sees them. A handled
key stops propagation, as on a single line.

- **Rows.** Up/Down, Page Up/Down, Home/End and Cmd+Left/Right resolve against the
  `InputLines` index at the last painted width, which is the wrap the user sees
  (`MultilineState::caret_plan`). Core damage first reaches the index, as for an IME query
  (§6). Core applies the target as `EditCommand::MoveTo`. A row move shapes at most two
  rows: the head's row when no goal is held, and the target row. Painted rows are reused
  while they show the live text. Lookups are binary searches over chunks.
- **Goal x.** It is stored with the edit revision that the vertical move produced
  (`retained::input::multiline::Goal`). Any later revision drops it, whether from typing, a
  click, an undo or a JS acknowledgement.
- **Affinity.** End, Cmd+Right, a vertical move or a pointer hit that lands on its row's
  end sets Upstream for the resulting revision. At a soft wrap, the caret then draws at
  the end of the upper row. `MultilineState::affinity_for` resets it on the next revision.
- **Edges.** Up from the first row goes to the text start. Down from the last row goes to
  the text end. Cmd+Up/Down go to the text ends, and Option+Up/Down to the paragraph ends
  (core `Home`/`End` and `ParagraphStart`/`ParagraphEnd`).
- **Pages.** A page is the content-box height less one row, rounded down to whole rows,
  and at least one row. Page Up/Down move the caret that many rows with the goal x. They
  also move the offset by the same amount, clamped, so the caret keeps its place in the
  viewport (`Renderer::finish_caret_move`). Past either end, the caret goes to the text
  start or end. This is design question Q4 ("move the cursor"); strict AppKit only
  scrolls.
- **Cmd+Backspace** deletes the selection, else from the head's visual row start to the
  head as one ranged `Replace` (`MultilineState::line_start_deletion`). At any row start,
  including a paragraph start right after LF, it does nothing, matching TextEdit.
- **Enter.** In `newline` mode, Enter, Shift+Enter and Option+Enter insert LF. In `submit`
  mode, Enter posts `submit` and inserts nothing, and Shift+Enter or Option+Enter insert
  LF. Cmd+Enter submits in both modes. LF goes through core's validated edit path, so a
  read-only input refuses it.
- **Pointer.** A press or drag maps y to a row through the live offset: the row top is
  row × line height − offset, from the content top (`MultilineState::hit`). The row need
  not be painted. A drag past the viewport's top or bottom edge therefore selects into the
  scrolled-away rows at that distance, clamped to the first and last rows. The hit shapes
  only that row. Each pointer move reveals the selection end by moving the input's
  viewport. There is no timed autoscroll while the pointer stays still; that would need
  timed frames ([§7](#7-animation-scheduling-one-coalesced-next-frame-request)).

Tests: `retained::input::multiline_keys_tests`. `render_timing --multiline-only` measures
these key and pointer paths (MTI-6; the release hand bench of MTI-9a) in the native
typing field: 10,000 one-row paragraphs, a 40-row viewport, the caret about 5,000 rows
down, each sample one key-down or drag step through `Window::dispatch_event` plus its one
drawn frame.

#### Cost rules for the `change_text` snapshot

A controlled or `change_text` input posts a snapshot on every selection change, so its
cost is on every key above. These rules keep it bounded (MTI-11); nothing JS receives
depends on them:

- The renderer builds the snapshot with `TextChange::from_edit_state` (`dekto-core`
  protocol). It converts anchor and head in one scan and skips the re-validation that
  `EditState` already guarantees. `TextChange::new` still validates every untrusted value.
- The UTF-16 conversions in `dekto_core::editing` count 64-byte blocks in vector
  registers: a lead byte weighs its scalar's UTF-16 units and a continuation byte weighs
  nothing. They are still linear in the text before the offset.
- The history derives its fallback affixes by widening the replaced range's outside
  (`Affixes::widen`). It never diffs the whole text scalar by scalar.
- The snapshot still copies the whole text, because the wire carries the whole text.

Property tests prove each one equal to the code it replaced
(`crates/dekto-core/src/editing/offset_tests.rs`).

Stage IDs: TextInput 2b2, MTI-5, MTI-6, MTI-9, MTI-9a, MTI-11, MTI-WRAP, SEC-5b, SEC-11

### 17. `TextHandler` forwards every `InputHandler` method by name

GPUI's `ElementInputHandler` always allows the accent popup of a held letter, and the popup
shows the letter. `retained/text_handler.rs` wraps it only to answer no for a `secure`
input, and hands every other method on. At each pin change, compare its list with the
trait: a method GPUI adds with a default body compiles without a forward, and then answers
with the default and not with `ElementInputHandler`'s.

Tests: `retained::tests::text_handler`. Stage ID: pwd-5

### 18. A frame in one transaction with the title bar

GPUI has no call that presents a frame with the window's Core Animation transaction. It does so
by itself when AppKit has its view display: `display_layer` (crates/gpui_macos/src/window.rs:3390)
sets the Metal layer's `presentsWithTransaction`, runs the frame callback, presents after
`waitUntilScheduled` (crates/gpui_apple/src/metal_renderer.rs:594-646) and sets the property back.
`appkit::display_view` asks for that with `NSView.setNeedsDisplay`, and
`appkit::presents_with_transaction` reads `CAMetalLayer.presentsWithTransaction` in the frame, both
public API. Dekto never sets the property: GPUI presents the link's frames with
`presentDrawable:`, which Apple rules out together with it.

What Dekto relies on, all in GPUI's frame callback (crates/gpui/src/window.rs:1882-2095):

- A link's update whose `on_next_frame` callbacks leave the window clean draws and presents nothing.
- The callbacks run before the frame is drawn, also in a frame AppKit asks for. One registered by a
  callback waits for the next request, which is AppKit's in the same turn.
- A frame put off by `FramePacer` keeps its callbacks, so the link's next update goes on with the fade.
- `FramePacer` gives an update's slot to its callbacks even when nothing is drawn. Where it holds
  frames 33 ms apart, a frame asked for in that turn would come two updates late, so there a fade
  asks for none (`Route::holds_back`, which mirrors `minimum_frame_interval`).

Cost of a frame asked for this way: the main thread waits until the GPU has _scheduled_ the frame's
commands, not until it has drawn them (median 0.37 ms to present an empty frame, against 0.12 ms),
and GPUI makes a new display link after it (0.12 ms), which keeps the display's phase. If the link's
update draws too, because the page is dirty for another reason, that turn draws two frames. The
link's may cover the other if both are presented within the same fraction of a millisecond. A frame
drawn in that turn is at the same step of the fade, so nothing shows. Within a second of input that
came faster than 60 times a second the link presents the frame before again, and then the page could
be a step late.

If GPUI stops presenting so, or AppKit stops displaying a flagged view as the turn ends, the layer
says no, or the frame does not come and the link's next update draws it. The rest of that fade
(`TitlebarWash::refused`) then runs as any other, with the bar one frame late
(`TitlebarWash::follow`). It starts one picture late, and nothing is stuck.

Upgrade check: `tests/platform_titlebar.rs`
(`a_changing_wash_is_drawn_in_one_transaction_with_the_title_bar`, a real GPUI window that is never
on the screen) and `tests::titlebar_frames`. That the two reach a display in one picture needs a
screen. An upstream way to present one frame with the transaction would remove this. Stage ID:
hue-14
