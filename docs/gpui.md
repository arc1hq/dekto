# GPUI surface and pin upgrades

This is the upgrade map for `crates/tansy-gpui`, including its tests, headless harness,
and examples. Production uses one retained custom element behind one focus-host div;
the recursive div renderer is a test oracle (crates/tansy-gpui/src/retained/element.rs:1;
crates/tansy-gpui/src/application.rs:471; crates/tansy-gpui/src/tests/legacy.rs:1).

## Pin and citation convention

Both `gpui` and `gpui_platform` are pinned to Zed
`58e29b637c8670770817245e05e08bd9bd19b408` in Cargo.toml:36 and Cargo.toml:37;
Cargo.lock:1927 and Cargo.lock:2155 record the resolved commit. All Zed paths below
are relative to the verified local checkout
`~/.cargo/git/checkouts/zed-a70e2ad075855582/58e29b6/`. Tansy paths are relative to this
repository. Registry paths are relative to `~/.cargo/registry/src/` (the local registry
hash directory may differ). Line numbers describe this pin and this Tansy checkout.

GPUI defaults remain enabled: `font-kit`, `wayland`, `x11`, `windows-manifest`
(crates/gpui/Cargo.toml:21), plus Tansy's `stacker`
(crates/tansy-gpui/Cargo.toml:21; crates/gpui/Cargo.toml:50).
`gpui_platform` defaults to `multithreaded`; macOS adds `font-kit`, `runtime_shaders`,
Linux adds `wayland`, `x11`, Windows uses defaults
(crates/gpui_platform/Cargo.toml:16; crates/tansy-gpui/Cargo.toml:26).
These platform features forward to the platform crates, whereas GPUI's `font-kit`
feature itself is empty (crates/gpui_platform/Cargo.toml:21;
crates/gpui/Cargo.toml:40). Tansy's `test-support` forwards to both crates;
dev builds enable GPUI `test-support`, `bench-support`, `stacker`
(crates/tansy-gpui/Cargo.toml:12; crates/tansy-gpui/Cargo.toml:41).
`bench-support` is needed to inspect the sprite scene, rather than to present a GPU
frame (crates/gpui/src/window.rs:3101).

## API inventory

Rows group items with the same role. A definition citation identifies the source
opened for each named item; the Tansy column identifies a representative consumer.
Methods and behavioral dependencies follow the type inventory. Derived refinements
are cited at their generating base type. Standard `Clone`, `Default`, conversions,
and arithmetic are covered with their underlying value types.

### Application, ownership and elements

| Item and pinned definition                                                                                                                                                                                                                                                                                            | Representative Tansy use                     | Reliance                                                                                                                                                                 |
| --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `App` (crates/gpui/src/app.rs:884); `AppContext` (crates/gpui/src/gpui.rs:172); `Context` (crates/gpui/src/app/context.rs:20)                                                                                                                                                                                         | crates/tansy-gpui/src/application.rs:2       | App owns updates; AppContext constructs entities; typed Context provides entity notifications and weak-task ownership.                                                   |
| `Entity` (crates/gpui/src/app/entity_map.rs:515); `WeakEntity` (crates/gpui/src/app/entity_map.rs:845)                                                                                                                                                                                                                | crates/tansy-gpui/src/headless.rs:66         | Strong handles retain surface state; weak updates may fail after destruction, so late input/jobs may safely disappear.                                                   |
| `Window` (crates/gpui/src/window.rs:1220); `WindowHandle` (crates/gpui/src/window.rs:7663); `AnyWindowHandle` (crates/gpui/src/window.rs:7807)                                                                                                                                                                        | crates/tansy-gpui/src/application.rs:2       | Window handles survive across asynchronous updates; typed root access and update can fail after closure.                                                                 |
| `Render` (crates/gpui/src/element.rs:172); `IntoElement` (crates/gpui/src/element.rs:154); `ParentElement` (crates/gpui/src/element.rs:197); `InteractiveElement` (crates/gpui/src/elements/div.rs:792); `StatefulInteractiveElement` (crates/gpui/src/elements/div.rs:1353); `Styled` (crates/gpui/src/styled.rs:22) | crates/tansy-gpui/src/application.rs:2       | Render builds host elements; traits supply children, identity, focus/key listeners and style. No JS is called from these phases.                                         |
| `Element` (crates/gpui/src/element.rs:52); `ElementId` (crates/gpui/src/window.rs:7887); `GlobalElementId` (crates/gpui/src/element.rs:228); `InspectorElementId` (crates/gpui/src/inspector.rs:3); `LayoutId` (crates/gpui/src/taffy.rs:396); `AnyElement` (crates/gpui/src/element.rs:658)                          | crates/tansy-gpui/src/retained/element.rs:10 | Custom elements implement id/source_location/request_layout/prepaint/paint; anonymous retained element has no persistent GPUI identity; oracle wrappers delegate phases. |
| `div` (crates/gpui/src/elements/div.rs:1844); `Div` (crates/gpui/src/elements/div.rs:1905); `Interactivity` (crates/gpui/src/elements/div.rs:2227)                                                                                                                                                                    | crates/tansy-gpui/src/application.rs:2       | Host div owns focus/a11y/key dispatch; reusable Interactivity scopes image opacity; oracle divs reproduce reference styling.                                             |
| `FocusHandle` (crates/gpui/src/window.rs:536); `Subscription` (crates/gpui/src/subscription.rs:262)                                                                                                                                                                                                                   | crates/tansy-gpui/src/application.rs:20      | One shared focus identity routes all Tansy inputs; retained activation subscription observes window activation until dropped.                                            |
| `WindowOptions` (crates/gpui/src/platform.rs:2602); `WindowBounds` (crates/gpui/src/platform.rs:2759); `TitlebarOptions` (crates/gpui/src/platform.rs:2825)                                                                                                                                                           | crates/tansy-gpui/src/application.rs:2       | Centered initial logical window size and title; other options inherit platform defaults.                                                                                 |
| `canvas` (crates/gpui/src/elements/canvas.rs:10)                                                                                                                                                                                                                                                                      | crates/tansy-gpui/src/retained/a11y.rs:1117  | Test probes paint without building extra retained nodes.                                                                                                                 |

### Geometry, colors and style

| Item and pinned definition                                                                                                                                                                                                                                                          | Representative Tansy use                | Reliance                                                                                                                                                                                                                                      |
| ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `Bounds` (crates/gpui/src/geometry.rs:723); `Point` (crates/gpui/src/geometry.rs:85); `Size` (crates/gpui/src/geometry.rs:396); `Pixels` (crates/gpui/src/geometry.rs:2736); `ScaledPixels` (crates/gpui/src/geometry.rs:3140)                                                      | crates/tansy-gpui/src/application.rs:2  | Logical float geometry versus scaled scene geometry; bounds origin/size, centered/center, edge accessors, contains/intersect/intersects/union/scale; pixel ZERO, abs/floor/ceil and arithmetic. Device rounding is separately mirrored below. |
| `px` (crates/gpui/src/geometry.rs:3801); `point` (crates/gpui/src/geometry.rs:111); `size` (crates/gpui/src/geometry.rs:425); `relative` (crates/gpui/src/geometry.rs:3770)                                                                                                         | crates/tansy-gpui/src/application.rs:2  | Construct logical geometry and relative full-window dimensions.                                                                                                                                                                               |
| `Edges` (crates/gpui/src/geometry.rs:1753); `Corners` (crates/gpui/src/geometry.rs:2317)                                                                                                                                                                                            | crates/tansy-gpui/src/headless.rs:416   | Uniform edges/radii and radius clamping to quad dimensions; copied into recorded primitives.                                                                                                                                                  |
| `Hsla` (crates/gpui/src/color.rs:334); `Rgba` (crates/gpui/src/color.rs:39); `rgba` (crates/gpui/src/color.rs:20); `hsla` (crates/gpui/src/color.rs:424); `black` (crates/gpui/src/color.rs:434); `red` (crates/gpui/src/color.rs:484)                                              | crates/tansy-gpui/src/paragraph.rs:29   | RGBA conversion, alpha multiplication and transparency checks; run/quad colors and scene assertions.                                                                                                                                          |
| `Style` (crates/gpui/src/style.rs:180); `StyleRefinement` (crates/gpui/src/style.rs:180); `TextStyleRefinement` (crates/gpui/src/style.rs:438)                                                                                                                                      | crates/tansy-gpui/src/tests/legacy.rs:4 | Retained element requests full relative size; oracle directly assigns refinement fields for geometry/decoration/text.                                                                                                                         |
| `AlignItems` (crates/gpui/src/style.rs:1039); `Display` (crates/gpui/src/style.rs:1131); `FlexDirection` (crates/gpui/src/style.rs:1173); `JustifyContent` (crates/gpui/src/style.rs:1124); `Length` (crates/gpui/src/geometry.rs:3676); `TextAlign` (crates/gpui/src/style.rs:423) | crates/tansy-gpui/src/tests/legacy.rs:4 | Oracle flex alignment/display/length conversion and retained paragraph left/center/right alignment; no native per-node GPUI layout in production.                                                                                             |

### Input and painting

| Item and pinned definition                                                                                                                                                                                                                                                                                                      | Representative Tansy use                     | Reliance                                                                                                                                                  |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `CursorStyle` (crates/gpui/src/platform.rs:3014); `Hitbox` (crates/gpui/src/window.rs:834); `HitboxBehavior` (crates/gpui/src/window.rs:891); `DispatchPhase` (crates/gpui/src/window.rs:96)                                                                                                                                    | crates/tansy-gpui/src/retained/element.rs:10 | Prepaint inserts one Normal hitbox; paint requests Arrow/PointingHand/IBeam for it; native event handlers act only during Bubble.                         |
| `Keystroke` (crates/gpui/src/platform/keystroke.rs:18); `Modifiers` (crates/gpui/src/platform/keystroke.rs:492); `KeyDownEvent` (crates/gpui/src/interactive.rs:25); `KeyUpEvent` (crates/gpui/src/interactive.rs:47)                                                                                                           | crates/tansy-gpui/src/application.rs:2       | Key string and modifier flags, held-repeat flag and character-input preference feed native focus/editing; key-up remains distinct.                        |
| `MouseButton` (crates/gpui/src/interactive.rs:453); `MouseDownEvent` (crates/gpui/src/interactive.rs:148); `MouseMoveEvent` (crates/gpui/src/interactive.rs:494); `MouseExitEvent` (crates/gpui/src/interactive.rs:687); `MouseUpEvent` (crates/gpui/src/interactive.rs:185); `ClickEvent` (crates/gpui/src/interactive.rs:290) | crates/tansy-gpui/src/headless.rs:372        | Left button press/release, position, pressed_button, modifiers; oracle click event determines completed press.                                            |
| `ScrollEvent` (crates/gpui/src/interactive.rs:522); `ScrollDelta` (crates/gpui/src/interactive.rs:575)                                                                                                                                                                                                                          | crates/tansy-gpui/src/headless.rs:240        | Pixel or line wheel deltas; line conversion uses current default Window line height.                                                                      |
| `EntityInputHandler` (crates/gpui/src/input.rs:26); `ElementInputHandler` (crates/gpui/src/input.rs:152); `UTF16Selection` (crates/gpui/src/platform.rs:2323); `PlatformInput` (crates/gpui/src/interactive.rs:792)                                                                                                             | crates/tansy-gpui/src/application.rs:570     | Entity adapter forwards platform text queries/edits to current routed input; UTF-16 selection carries reversed direction; tests dispatch platform events. |
| `BorderStyle` (crates/gpui/src/scene.rs:597); `PaintQuad` (crates/gpui/src/window.rs:8059); `quad` (crates/gpui/src/window.rs:8109); `fill` (crates/gpui/src/window.rs:8128); `ContentMask` (crates/gpui/src/window.rs:2458)                                                                                                    | crates/tansy-gpui/src/retained/paint.rs:42   | Solid backgrounds/borders and caret/selection quads, clipped by rectangular masks. ContentMask applies to scene primitives and hitboxes.                  |
| `RenderImage` (crates/gpui/src/assets.rs:43)                                                                                                                                                                                                                                                                                    | crates/tansy-gpui/src/retained/image.rs:2    | Arc-owned frame identity keys atlas uploads; validated one-frame BGRA is supplied at index zero. Frame dimensions/bytes/count are inspected in tests.     |

### Text system

| Item and pinned definition                                                                                                                                                                                            | Representative Tansy use                   | Reliance                                                                                                                                               |
| --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `Font` (crates/gpui/src/text_system.rs:1138); `FontWeight` (crates/gpui/src/text_system.rs:974); `TextRun` (crates/gpui/src/text_system.rs:1074); `SharedString` (crates/gpui_shared_string/gpui_shared_string.rs:15) | crates/tansy-gpui/src/paragraph.rs:5       | Default family, numeric weight, byte-length runs, foreground/decorations; shared immutable UTF-8 avoids copying cached text.                           |
| `WindowTextSystem` (crates/gpui/src/text_system.rs:634); `ShapedLine` (crates/gpui/src/text_system/line.rs:43); `LineLayout` (crates/gpui/src/text_system/line_layout.rs:20)                                          | crates/tansy-gpui/src/retained/input.rs:19 | Single-line shaping, glyph byte indices/positions, x_for_index and closest_index_for_x support native caret/selection geometry.                        |
| `WrappedLine` (crates/gpui/src/text_system/line.rs:449); `WrappedLineLayout` (crates/gpui/src/text_system/line_layout.rs:297); `WrapBoundary` (crates/gpui/src/text_system/line_layout.rs:310)                        | crates/tansy-gpui/src/retained/text.rs:12  | Wrapped paragraph layout exposes unwrapped_layout, wrap boundaries, runs/glyphs, size and position-to-byte mapping; paint uses alignment and bounds.   |
| `StyledText` (crates/gpui/src/elements/text.rs:367); `TextLayout` (crates/gpui/src/elements/text.rs:582); `UnderlineStyle` (crates/gpui/src/style.rs:828)                                                             | crates/tansy-gpui/src/tests/legacy.rs:4    | Test oracle constructs styled text with runs and reads line layouts; headless underline probes expose color/position because no real glyphs rasterize. |

### Test support

| Item and pinned definition                                                                                                                                                                  | Representative Tansy use                    | Reliance                                                                                                                                     |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------- |
| `TestAppContext` (crates/gpui/src/app/test_context.rs:21); `TestDispatcher` (crates/gpui/src/platform/test/dispatcher.rs:17); `VisualTestContext` (crates/gpui/src/app/test_context.rs:868) | crates/tansy-gpui/src/headless.rs:3         | Deterministic seeded dispatcher, test windows and automatic dirty-window drawing; platform text is optionally injected for real-font checks. |
| `test` (crates/gpui_macros/src/gpui_macros.rs:189)                                                                                                                                          | crates/tansy-gpui/src/tests/lifecycle.rs:23 | Async lifecycle/transport tests run with GPUI test context and deterministic scheduler.                                                      |

### Window/App/Context and builder methods

Calls below include inferred receivers and chained calls, not only `gpui::` spellings.

| Item and pinned definition                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | Representative Tansy use                      | Reliance                                                                                                                                                                                                          |
| --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `text_for_range` (crates/gpui/src/input.rs:28); `selected_text_range` (crates/gpui/src/input.rs:37); `marked_text_range` (crates/gpui/src/input.rs:45); `unmark_text` (crates/gpui/src/input.rs:52); `replace_text_in_range` (crates/gpui/src/input.rs:62); `replace_and_mark_text_in_range` (crates/gpui/src/input.rs:71); `bounds_for_range` (crates/gpui/src/input.rs:81); `selection_bounds_for_range` (crates/gpui/src/input.rs:90); `character_index_for_point` (crates/gpui/src/input.rs:101); `set_selected_text_range` (crates/gpui/src/input.rs:109); `text_length_utf16` (crates/gpui/src/input.rs:118); `accepts_text_input` (crates/gpui/src/input.rs:127)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | crates/tansy-gpui/src/application.rs:570      | UTF-16 queries and replacements re-resolve current focused input every time; adjust surrogate boundaries, preserve reversed selections, gate composition edits during reset, and return None/empty when unrouted. |
| `request_layout` (crates/gpui/src/window.rs:5461); `insert_hitbox` (crates/gpui/src/window.rs:5547)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 | crates/tansy-gpui/src/retained/element.rs:64  | Request one full-window layout node; prepaint inserts a mask-clipped input hitbox.                                                                                                                                |
| `set_cursor_style` (crates/gpui/src/window.rs:4376); `on_mouse_event` (crates/gpui/src/window.rs:5706); `line_height` (crates/gpui/src/window.rs:3403)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              | crates/tansy-gpui/src/retained/element.rs:124 | Cursor request belongs to hitbox; per-frame mouse listeners carry dispatch phase; line wheel units use resolved line height.                                                                                      |
| `handle_input` (crates/gpui/src/window.rs:5643); `invalidate_character_coordinates` (crates/gpui/src/window.rs:6947); `notify_text_input_changed` (crates/gpui/src/window.rs:5663); `notify_text_selection_changed` (crates/gpui/src/window.rs:5674)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                | crates/tansy-gpui/src/retained/element.rs:126 | Install current input adapter during paint; invalidate candidate coordinates after edits/drag/changed focused paint; signal external text/selection changes.                                                      |
| `focus` (crates/gpui/src/window.rs:2621); `focused` (crates/gpui/src/window.rs:2604); `blur` (crates/gpui/src/window.rs:2634); `focus_next` (crates/gpui/src/window.rs:2655); `focus_prev` (crates/gpui/src/window.rs:2666); `is_window_active` (crates/gpui/src/window.rs:3204); `activate_window` (crates/gpui/src/window.rs:6919)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                | crates/tansy-gpui/src/application.rs:46       | Host owns real GPUI focus; native tree owns internal traversal. Tests verify host is excluded from GPUI tab traversal and activation restores native styling.                                                     |
| `window_handle` (crates/gpui/src/window.rs:2586); `WindowHandle::root` (crates/gpui/src/window.rs:7696); `viewport_size` (crates/gpui/src/window.rs:3159); `scale_factor` (crates/gpui/src/window.rs:3327); `set_scale_factor` (crates/gpui/src/window.rs:3333)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     | crates/tansy-gpui/src/headless.rs:414         | Save handle, read typed root and viewport, convert logical bounds to device pixels; test-only scale changes exercise snapping.                                                                                    |
| `with_content_mask` (crates/gpui/src/window.rs:4412); `content_mask` (crates/gpui/src/window.rs:4560); `paint_quad` (crates/gpui/src/window.rs:4934); `paint_layer` (crates/gpui/src/window.rs:4783); `paint_image` (crates/gpui/src/window.rs:5305)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                | crates/tansy-gpui/src/retained/paint.rs:904   | Clip recorded ops, paint quad runs inside union layers, preserve sprite order; image paint can fail and failure is latched.                                                                                       |
| `is_a11y_active` (crates/gpui/src/window.rs:7300); `on_a11y_action` (crates/gpui/src/window.rs:7314)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                | crates/tansy-gpui/src/retained/element.rs:137 | Gate snapshot/listener work on active adapter; register synthetic-node action listeners in paint.                                                                                                                 |
| `refresh` (crates/gpui/src/window.rs:2591); `draw` (crates/gpui/src/window.rs:3660); `remove_window` (crates/gpui/src/window.rs:2599); `dispatch_event` (crates/gpui/src/window.rs:5868); `dispatch_keystroke` (crates/gpui/src/window.rs:5826)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     | crates/tansy-gpui/src/headless.rs:487         | Explicit headless draw/refresh and production dispatch paths; transport tests remove the window to check closed handles.                                                                                          |
| `rendered_scene` (crates/gpui/src/window.rs:3103); `painted_quads` (crates/gpui/src/window.rs:3112); `painted_underlines` (crates/gpui/src/window.rs:3118); `has_image_atlas_entry` (crates/gpui/src/window.rs:5442)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                | crates/tansy-gpui/src/tests/images.rs:100     | Inspect recorded sprites, snapped quads, underline probes and atlas admission. rendered_scene is bench-support gated; these do not validate actual GPU presentation.                                              |
| `open_window` (crates/gpui/src/app.rs:1605); `activate` (crates/gpui/src/app.rs:1641); `quit` (crates/gpui/src/app.rs:1343); `on_window_closed` (crates/gpui/src/app.rs:2867); `on_app_quit` (crates/gpui/src/app.rs:2842); `background_executor` (crates/gpui/src/app.rs:2381); `defer` (crates/gpui/src/app.rs:2480); `stop_propagation` (crates/gpui/src/app.rs:2771); `shutdown` (crates/gpui/src/app.rs:1274)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  | crates/tansy-gpui/src/application.rs:800      | Window lifecycle and quit subscriptions; defer event callbacks beyond surface lease; stop consumed keys/releases; worker executor keeps decoding off UI thread; tests explicitly shut down.                       |
| `entity` (crates/gpui/src/app/context.rs:50); `notify` (crates/gpui/src/app/context.rs:216); `observe_window_activation` (crates/gpui/src/app/context.rs:410); `spawn` (crates/gpui/src/app/context.rs:225)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         | crates/tansy-gpui/src/application.rs:45       | Entity-owned foreground tasks receive weak surface and async context; notify invalidates dependent render; activation observer updates native focus styles.                                                       |
| `update` (crates/gpui/src/app/async_context.rs:176); `update_window` (crates/gpui/src/app/async_context.rs:88)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      | crates/tansy-gpui/src/application.rs:394      | Re-enter application/window in foreground tasks; missing windows/entities are fallible. Composition discard itself runs outside these updates.                                                                    |
| `read` (crates/gpui/src/app/entity_map.rs:565); `update` (crates/gpui/src/app/entity_map.rs:577); `downgrade` (crates/gpui/src/app/entity_map.rs:550); `upgrade` (crates/gpui/src/app/entity_map.rs:872)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            | crates/tansy-gpui/src/application.rs:473      | Entity lease prevents reentrant mutation; callbacks deliver after lease; weak handles allow late callbacks to become no-ops.                                                                                      |
| `id` (crates/gpui/src/elements/div.rs:803); `track_focus` (crates/gpui/src/elements/div.rs:812); `role` (crates/gpui/src/elements/div.rs:1357); `a11y_synthetic_children` (crates/gpui/src/elements/div.rs:1432); `on_key_down` (crates/gpui/src/elements/div.rs:1180); `on_key_up` (crates/gpui/src/elements/div.rs:1204); `on_click` (crates/gpui/src/elements/div.rs:1637); `on_a11y_action` (crates/gpui/src/elements/div.rs:1550)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              | crates/tansy-gpui/src/application.rs:479      | Stateful host establishes identity/focus path, forwards native key transitions and publishes a synthetic a11y subtree; oracle click listeners compare press semantics.                                            |
| `child` (crates/gpui/src/element.rs:202); `children` (crates/gpui/src/element.rs:211); `into_any_element` (crates/gpui/src/element.rs:163); `into_element` (crates/gpui/src/element.rs:148)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         | crates/tansy-gpui/src/tests/bounds.rs:20      | Compose host child; type erase/delegate oracle wrappers while preserving underlying element phases.                                                                                                               |
| `style` (crates/gpui/src/styled.rs:24); `flex` (crates/gpui/src/styled.rs:45); `flex_col` (crates/gpui/src/styled.rs:153); `bg` (crates/gpui/src/styled.rs:490)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     | crates/tansy-gpui/src/tests/legacy.rs:320     | Direct StyleRefinement mutation and builder styles configure oracle/test fixtures.                                                                                                                                |
| `shape_line` (crates/gpui/src/text_system.rs:672); `shape_text` (crates/gpui/src/text_system.rs:716)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                | crates/tansy-gpui/src/retained/text.rs:550    | UTF-8 byte runs shape at font size and optional wrap width; shaping errors yield empty text in paragraph path.                                                                                                    |
| `x_for_index` (crates/gpui/src/text_system/line_layout.rs:109); `closest_index_for_x` (crates/gpui/src/text_system/line_layout.rs:79); `index_for_position` (crates/gpui/src/text_system/line_layout.rs:368); `size` (crates/gpui/src/text_system/line_layout.rs:333)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               | crates/tansy-gpui/src/retained/input.rs:375   | Glyph-index lookup and wrapped row geometry. Nearest grapheme selection and alignment shifts are corrected by Tansy.                                                                                              |
| `ShapedLine::paint` (crates/gpui/src/text_system/line.rs:108); `WrappedLine::paint` (crates/gpui/src/text_system/line.rs:466)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       | crates/tansy-gpui/src/retained/text.rs:476    | ShapedLine and WrappedLine painters rasterize text/decorations at stored origin/line height; failures are skipped.                                                                                                |
| `with_runs` (crates/gpui/src/elements/text.rs:502); `StyledText::layout` (crates/gpui/src/elements/text.rs:388); `TextLayout::index_for_position` (crates/gpui/src/elements/text.rs:834); `line_layouts` (crates/gpui/src/elements/text.rs:922)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     | crates/tansy-gpui/src/tests/legacy.rs:247     | Oracle builds StyledText with byte-length runs and exposes measured line geometry.                                                                                                                                |
| `synthetic_node_id` (crates/gpui/src/window/a11y.rs:335); `push_child` (crates/gpui/src/window/a11y.rs:346); `parent_node` (crates/gpui/src/window/a11y.rs:364)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     | crates/tansy-gpui/src/retained/a11y.rs:50     | Derive stable IDs under host; push nodes then overwrite parent children/active descendant for actual hierarchy.                                                                                                   |
| `single` (crates/gpui/src/app/test_context.rs:206); `build_with_text_system` (crates/gpui/src/app/test_context.rs:147); `open_window` (crates/gpui/src/app/test_context.rs:307); `add_window` (crates/gpui/src/app/test_context.rs:284); `add_window_view` (crates/gpui/src/app/test_context.rs:352); `from_window` (crates/gpui/src/app/test_context.rs:887); `update` (crates/gpui/src/app/test_context.rs:271); `read` (crates/gpui/src/app/test_context.rs:277); `run_until_parked` (crates/gpui/src/app/test_context.rs:600); `deactivate_window` (crates/gpui/src/app/test_context.rs:1075); `simulate_event` (crates/gpui/src/app/test_context.rs:1068); `simulate_click` (crates/gpui/src/app/test_context.rs:980); `simulate_mouse_move` (crates/gpui/src/app/test_context.rs:935); `simulate_mouse_down` (crates/gpui/src/app/test_context.rs:949); `simulate_mouse_up` (crates/gpui/src/app/test_context.rs:965); `simulate_keystrokes` (crates/gpui/src/app/test_context.rs:622); `simulate_input` (crates/gpui/src/app/test_context.rs:639); `dispatch_keystroke` (crates/gpui/src/app/test_context.rs:653); `simulate_scale_factor_change` (crates/gpui/src/app/test_context.rs:1023) | crates/tansy-gpui/src/headless.rs:111         | Deterministic harness, platform text injection, window/entity updates and synthetic input; flush foreground tasks without sleeps. Some methods belong to VisualTestContext in this same file.                     |
| `new` (crates/gpui/src/platform/test/dispatcher.rs:24)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              | crates/tansy-gpui/src/headless.rs:113         | Seed zero gives deterministic test task scheduling.                                                                                                                                                               |

`size_full` is generated by the styled macro
(crates/gpui_macros/src/styles.rs:1089; crates/tansy-gpui/src/application.rs:480).
`AppContext::new` constructs Surface entities (crates/gpui/src/gpui.rs:178;
crates/tansy-gpui/src/application.rs:810). `Application::run` runs the platform loop
(crates/gpui/src/app.rs:312; crates/tansy-gpui/src/application.rs:794).
`Window::text_system` and `App::text_system` expose the window cache and app font
system (crates/gpui/src/window.rs:2677; crates/gpui/src/app.rs:2492;
crates/tansy-gpui/src/retained/text.rs:440).
`BackgroundExecutor::spawn` runs Send decoding work; `Task::detach` lets both worker
completion and foreground channel receivers outlive their call sites
(crates/gpui/src/executor.rs:120; crates/scheduler/src/executor.rs:610; crates/tansy-gpui/src/application.rs:103).
Subscription `detach` retains quit/window-close hooks until invoked
(crates/gpui/src/subscription.rs:278; crates/tansy-gpui/src/application.rs:892).
No `actions!`, Action implementation, KeyBinding, or `bind_keys` call exists in this
crate; keys use host listeners and native interpretation instead
(crates/tansy-gpui/src/application.rs:484;
crates/tansy-gpui/src/retained/input.rs:910).

Other inferred APIs used by these calls:

| Item and pinned definition                                                                                        | Representative Tansy use                                                                | Reliance                                                                                                              |
| ----------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------- |
| `App::focus_handle`, `App::spawn` (crates/gpui/src/app.rs:3161; crates/gpui/src/app.rs:2449)                      | crates/tansy-gpui/src/application.rs:45; crates/tansy-gpui/src/application.rs:905       | Create shared host focus and detached foreground quit/commit receiver tasks.                                          |
| `FocusHandle::is_focused` (crates/gpui/src/window.rs:615)                                                         | crates/tansy-gpui/src/application.rs:539                                                | Restore host focus for native a11y Focus only when needed.                                                            |
| `RenderImage::new`, `frame_count`, `as_bytes` (crates/gpui/src/assets.rs:104; crates/gpui/src/assets.rs:72)       | crates/tansy-gpui/src/retained/image.rs:46; crates/tansy-gpui/src/retained/image.rs:506 | Allocate a fresh image identity around bounded one-frame data; inspect bytes without re-decoding.                     |
| `Interactivity::paint`, `base_style` (crates/gpui/src/elements/div.rs:2605; crates/gpui/src/elements/div.rs:2227) | crates/tansy-gpui/src/retained/image.rs:109                                             | Public style/paint scope supplies opacity for sprite upload.                                                          |
| `ScrollDelta::pixel_delta` (crates/gpui/src/interactive.rs:635)                                                   | crates/tansy-gpui/src/retained/element.rs:151                                           | Line deltas multiply by supplied line height; pixel deltas pass through.                                              |
| Draw result `clear` (crates/gpui/src/window.rs:484)                                                               | crates/tansy-gpui/src/headless.rs:489                                                   | Release drawn element frame storage after explicit benchmark rendering.                                               |
| `EntityInputHandler` defaults (crates/gpui/src/input.rs:57; crates/gpui/src/input.rs:131)                         | crates/tansy-gpui/src/application.rs:570                                                | Unoverridden paste uses text replacement; text input configuration stays default and editable-range query stays None. |

### Adjacent crates and re-exports

| Item and pinned definition                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                | Representative Tansy use                            | Reliance                                                                                                                                                                                                                               |
| --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `A11ySubtreeBuilder` (crates/gpui/src/window/a11y.rs:304)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 | crates/tansy-gpui/src/retained/a11y.rs:50           | Provides host-scoped stable synthetic identities; inserted child nodes stay in physical coordinates and are later reparented.                                                                                                          |
| `Role` (accesskit-0.24.1/src/lib.rs:62); `Action` (accesskit-0.24.1/src/lib.rs:289); `Node` (accesskit-0.24.1/src/lib.rs:1037); `NodeId` (accesskit-0.24.1/src/lib.rs:715); `TreeId` (accesskit-0.24.1/src/lib.rs:745); `Tree` (accesskit-0.24.1/src/lib.rs:2793); `TreeUpdate` (accesskit-0.24.1/src/lib.rs:2829); `Toggled` (accesskit-0.24.1/src/lib.rs:486)                                                                                                                                                                                                                                                                                           | crates/tansy-gpui/src/retained/a11y.rs:11           | AccessKit 0.24.1 types are re-exported by GPUI (crates/gpui/src/gpui.rs:114). Roles/semantic flags describe native nodes; ID hierarchy and active descendant must reference published nodes; tests build ROOT trees and apply updates. |
| `Rect` (accesskit-0.24.1/src/geometry.rs:337)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | crates/tansy-gpui/src/retained/a11y.rs:549          | Physical, window-relative bounds; multiply logical coordinates by scale exactly once; no parent-relative transform.                                                                                                                    |
| `set_bounds` (accesskit-0.24.1/src/lib.rs:2177); `set_children` (accesskit-0.24.1/src/lib.rs:1881); `set_active_descendant` (accesskit-0.24.1/src/lib.rs:1902); `clear_active_descendant` (accesskit-0.24.1/src/lib.rs:1902); `set_clips_children` (accesskit-0.24.1/src/lib.rs:1820)                                                                                                                                                                                                                                                                                                                                                                     | crates/tansy-gpui/src/retained/a11y.rs:565          | Publish flattened window-space rectangles, explicit child hierarchy and focused descendant; clear stale host descendant first.                                                                                                         |
| `set_label` (accesskit-0.24.1/src/lib.rs:1916); `set_description` (accesskit-0.24.1/src/lib.rs:1917); `set_value` (accesskit-0.24.1/src/lib.rs:1918); `set_disabled` (accesskit-0.24.1/src/lib.rs:1816); `set_selected` (accesskit-0.24.1/src/lib.rs:2133); `set_expanded` (accesskit-0.24.1/src/lib.rs:2122); `set_busy` (accesskit-0.24.1/src/lib.rs:1805); `set_level` (accesskit-0.24.1/src/lib.rs:1999); `set_toggled` (accesskit-0.24.1/src/lib.rs:2138); `set_size_of_set` (accesskit-0.24.1/src/lib.rs:2001); `set_position_in_set` (accesskit-0.24.1/src/lib.rs:2006); `add_action` (accesskit-0.24.1/src/lib.rs:1760)                           | crates/tansy-gpui/src/retained/a11y.rs:483          | Translate declared semantics, role states and virtual-list position/set size; advertise Click/Focus/ScrollIntoView, listen for Blur without advertising it.                                                                            |
| `Tree` (accesskit_consumer-0.38.0/src/tree.rs:592); `node_by_tree_local_id` (accesskit_consumer-0.38.0/src/tree.rs:506); `update_and_process_changes` (accesskit_consumer-0.38.0/src/tree.rs:626)                                                                                                                                                                                                                                                                                                                                                                                                                                                         | crates/tansy-gpui/src/retained/a11y.rs:715          | Consumer validates initial and successive trees and resolves IDs in ROOT; not linked into app runtime.                                                                                                                                 |
| `FilterResult` (accesskit_consumer-0.38.0/src/filters.rs:11); `common_filter` (accesskit_consumer-0.38.0/src/filters.rs:54)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               | crates/tansy-gpui/src/retained/a11y.rs:1213         | Platform-like filtering checks offscreen/hidden/semantic behavior in synthetic-tree tests.                                                                                                                                             |
| `is_focused` (accesskit_consumer-0.38.0/src/node.rs:75); `is_focusable` (accesskit_consumer-0.38.0/src/node.rs:97); `is_clickable` (accesskit_consumer-0.38.0/src/node.rs:599); `supports_action` (accesskit_consumer-0.38.0/src/node.rs:670); `filtered_children` (accesskit_consumer-0.38.0/src/node.rs:172); `bounding_box` (accesskit_consumer-0.38.0/src/node.rs:315); `parent` (accesskit_consumer-0.38.0/src/node.rs:119); `label` (accesskit_consumer-0.38.0/src/node.rs:731); `value` (accesskit_consumer-0.38.0/src/node.rs:823); `role` (accesskit_consumer-0.38.0/src/node.rs:388); `is_disabled` (accesskit_consumer-0.38.0/src/node.rs:448) | crates/tansy-gpui/src/retained/a11y/semantics.rs:73 | Consumer semantic queries catch invalid focus, hierarchy, visibility and published action/state regressions.                                                                                                                           |

Additional consumer test APIs: `state` (accesskit_consumer-0.38.0/src/tree.rs:716); `focus` (accesskit_consumer-0.38.0/src/tree.rs:544); `locate_node` (accesskit_consumer-0.38.0/src/tree.rs:573); `new` (accesskit_consumer-0.38.0/src/tree.rs:598); `root` (accesskit_consumer-0.38.0/src/tree.rs:519); `children` (accesskit_consumer-0.38.0/src/node.rs:164); `locate` (accesskit_consumer-0.38.0/src/node.rs:384); `id` (accesskit_consumer-0.38.0/src/node.rs:380); `data` (accesskit_consumer-0.38.0/src/node.rs:71); `size_of_set` (accesskit_consumer-0.38.0/src/node.rs:626); `position_in_set` (accesskit_consumer-0.38.0/src/node.rs:631); `is_selected` (accesskit_consumer-0.38.0/src/node.rs:895); `is_busy` (accesskit_consumer-0.38.0/src/node.rs:404); `level` (accesskit_consumer-0.38.0/src/node.rs:444); `toggled` (accesskit_consumer-0.38.0/src/node.rs:465); `clips_children` (accesskit_consumer-0.38.0/src/node.rs:489); `transform` (accesskit_consumer-0.38.0/src/node.rs:282); `node_added` (accesskit_consumer-0.38.0/src/tree.rs:585); `node_updated` (accesskit_consumer-0.38.0/src/tree.rs:586); `focus_moved` (accesskit_consumer-0.38.0/src/tree.rs:587); `node_removed` (accesskit_consumer-0.38.0/src/tree.rs:588).
These read tree/semantic state and implement `TreeChangeHandler` notifications
(accesskit_consumer-0.38.0/src/lib.rs:11; accesskit_consumer-0.38.0/src/tree.rs:584)
to check successive snapshots (crates/tansy-gpui/src/retained/a11y/semantics.rs:785).
The platform text provider's `Platform::text_system` is used by the harness
(crates/gpui/src/platform.rs:372; crates/tansy-gpui/src/headless.rs:115).

`gpui_platform::application` constructs the real OS application; `current_platform(true)`
supplies the platform text system for headless font checks
(crates/gpui_platform/src/gpui_platform.rs:16;
crates/gpui_platform/src/gpui_platform.rs:62;
crates/tansy-gpui/src/application.rs:794; crates/tansy-gpui/src/headless.rs:111).

macOS-only dependencies are pinned to objc2 0.6.5, objc2-app-kit 0.3.2 and
raw-window-handle 0.6.2 (Cargo.toml:41; Cargo.toml:42; Cargo.toml:43). These are used only in
crates/tansy-gpui/src/input_method.rs:104:

| Item and pinned definition                                                                                                                                                                                                 | Representative Tansy use                  | Reliance                                                                                                                           |
| -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------- |
| `MainThreadMarker` (objc2-0.6.5/src/main_thread_marker.rs:199)                                                                                                                                                             | crates/tansy-gpui/src/input_method.rs:137 | new() proves main-thread access before finding NSApplication.                                                                      |
| `Retained` (objc2-0.6.5/src/rc/retained.rs:129); `as_ptr` (objc2-0.6.5/src/rc/retained.rs:267)                                                                                                                             | crates/tansy-gpui/src/input_method.rs:149 | Own the safely obtained NSView; compare its pointer to the raw handle without dereferencing or retaining an untrusted raw pointer. |
| `NSApplication` (objc2-app-kit-0.3.2/src/generated/NSApplication.rs:450); `sharedApplication` (objc2-app-kit-0.3.2/src/generated/NSApplication.rs:488); `windows` (objc2-app-kit-0.3.2/src/generated/NSApplication.rs:690) | crates/tansy-gpui/src/input_method.rs:114 | Enumerate live application windows on the main thread.                                                                             |
| `contentView` (objc2-app-kit-0.3.2/src/generated/NSWindow.rs:761)                                                                                                                                                          | crates/tansy-gpui/src/input_method.rs:114 | Find each content view.                                                                                                            |
| `NSView` (objc2-app-kit-0.3.2/src/generated/NSView.rs:152); `subviews` (objc2-app-kit-0.3.2/src/generated/NSView.rs:226); `inputContext` (objc2-app-kit-0.3.2/src/generated/NSView.rs:1057)                                | crates/tansy-gpui/src/input_method.rs:114 | Check content view and immediate subviews by pointer identity; get retained input context.                                         |
| `discardMarkedText` (objc2-app-kit-0.3.2/src/generated/NSTextInputContext.rs:89)                                                                                                                                           | crates/tansy-gpui/src/input_method.rs:114 | Safe generated binding ends platform marked-text session outside a GPUI update.                                                    |
| `HasWindowHandle` (raw-window-handle-0.6.2/src/borrowed.rs:161); `RawWindowHandle` (raw-window-handle-0.6.2/src/lib.rs:113)                                                                                                | crates/tansy-gpui/src/input_method.rs:133 | Fully qualified window_handle().as_raw() distinguishes AppKit and reads ns_view; inherent GPUI window_handle() is a different API. |

`AppKitWindowHandle::ns_view` is a non-null view pointer
(raw-window-handle-0.6.2/src/appkit.rs:88). objc2-foundation's NSArray `to_vec`
copies retained window/view references during enumeration
(objc2-foundation-0.3.2/src/array.rs:219;
crates/tansy-gpui/src/input_method.rs:141).
`image::RgbaImage::from_raw`, `image::Frame::new` construct the validated single frame
(crates/tansy-gpui/src/retained/image.rs:43; image-0.25.10/src/animation.rs:88;
image-0.25.10/src/images/buffer.rs:680). No GPUI image loader or AssetSource is installed:
Tansy's worker decodes and supplies ReadyImage (crates/tansy-gpui/src/application.rs:103).

## Workarounds and private behavior

### 1. End platform composition when Tansy focus moves (TextInput 2b2)

GPUI's macOS raw handle names `native_view`, installed directly below the content view
(crates/gpui_macos/src/window.rs:2461; crates/gpui_macos/src/window.rs:1223).
Tansy uses one GPUI focus handle, so internal field moves do not replace platform
focus. It commits the old mark, closes a callback gate, safely finds/retains that view
by pointer identity, and calls `inputContext().discardMarkedText()` outside every
GPUI update before reopening the gate
(crates/tansy-gpui/src/input_method.rs:114;
crates/tansy-gpui/src/application.rs:366). A deeper view hierarchy or changed raw-handle
identity can silently make lookup return None; changed AppKit callback timing can
expose reentrancy/session leaks. Catch native gating with
`tab_mid_composition_commits_in_the_old_input_and_gates_the_new_one` and click,
destroy/hide/detach cases (crates/tansy-gpui/src/tests/composition.rs:253).
These inject the reset hook; they do not prove AppKit lookup/discard. Manually compose
Japanese/Chinese text then Tab/click/hide/remove the field. Upstream ask: a public,
reentrancy-safe platform composition reset that can run outside an app lease.
Non-macOS currently installs no reset hook
(crates/tansy-gpui/src/input_method.rs:31); platform IME equivalence was not verified.

### 2. Public opacity scope around images and cached text

`Window::with_element_opacity` is pub(crate)
(crates/gpui/src/window.rs:4461), as is its getter (window.rs:4554).
The public alternative is `Interactivity::paint`
(crates/gpui/src/elements/div.rs:2605): its public `base_style` field
(div.rs:2247) accepts opacity, and paint wraps its callback in
`with_element_opacity` (div.rs:2642). With a default adapter, no element identity
and no hitbox, this supplies a style scope without registering interaction state.
Images and paragraphs reuse the same retained adapter in paint scratch storage;
paragraph cache storage does not grow and each paint avoids allocating an adapter.
Opaque paragraphs paint cached lines directly; only accumulated opacity below 1
enters the adapter, avoiding its style computation on ordinary text-heavy frames.
Static translucent paragraphs still pay that scope cost each frame. Crossing 1
changes only the paint path and never invalidates shaping. Only accumulated ancestor/paragraph opacity enters
this scope; nested span opacity and span colours remain in the cached runs.

Candidates audited at this pin:

| Candidate                                                                                                                                      | Visibility and decision                                                                                                                                                                                 |
| ---------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `ShapedLine::paint`, `paint_with_underline_handler`, `WrappedLine::paint` (text_system/line.rs:108,129,466)                                    | Public, but no colour/alpha override. `ShapedLine::decoration_runs` and `WrappedLine::decoration_runs` are pub(crate) (line.rs:49,455), so direct recolouring is unavailable.                           |
| `Window::with_element_opacity` / `element_opacity` (window.rs:4461,4554)                                                                       | Both pub(crate); use the public style scope above.                                                                                                                                                      |
| `Window::paint_layer` (window.rs:4783)                                                                                                         | Public ordering/batching scope; has no opacity argument and does not composite an alpha layer.                                                                                                          |
| `LineLayout::runs`, `WrappedLineLayout::runs` (text_system/line_layout.rs:30,361), `Window::paint_glyph` / `paint_emoji` (window.rs:5071,5178) | Public geometry and painters, but manually reproducing wrapping, alignment and decorations is unnecessary. Glyph paint accepts colour; emoji paint takes alpha from the element scope (window.rs:5216). |
| `Interactivity::paint` (elements/div.rs:2605,2642)                                                                                             | Public; selected. Scopes GPUI's existing line painter, including glyphs, colour emoji and decorations.                                                                                                  |

Paragraph shapes now contain colours independent of ancestor opacity. Opacity-only
patches and transition frames reuse them without `shape_text`; actual span colour
changes retain the existing recolour path. `WrappedLine::paint` delegates wrapping,
alignment and decorations to `paint_line` (text_system/line.rs:481), which dispatches
emoji and monochrome glyphs separately (line.rs:744,751). The scope therefore also
fixes ancestor alpha for colour emoji, whose painter ignores run colour.

New Interactivity side effects or changed opacity multiplication could invalidate
this adapter. Catch with `public_opacity_adapter_reaches_sprite`
(crates/tansy-gpui/src/retained/image.rs:140), image scene tests,
`ancestor_opacity_multiplies_text_paint`,
`opacity_patches_reuse_shapes_and_preserve_span_colours`,
`opaque_paragraphs_bypass_adapter_including_after_a_fade`, and
`border_color_and_opacity_ease_without_reshaping_text`. Headless text uses underline
probes, so actual emoji rasterization and GPU output still require a live check.
A public lightweight `Window::with_element_opacity` remains a useful upstream API
to avoid depending on the broader Interactivity style/paint contract.

### 3. closest_index_for_x is not sufficient for grapheme caret placement

GPUI compares glyph starts and generally returns EOF after the last glyph start;
its single-byte special case uses half-width
(crates/gpui/src/text_system/line_layout.rs:80). A glyph start can be inside an extended
grapheme. Tansy floors to a scalar boundary, examines the cluster and neighbors and
compares `x_for_index` distances, with earlier candidates winning ties
(crates/tansy-gpui/src/retained/input.rs:367). Changed shaping/index semantics can
misplace carets. Catch with
`clicks_land_on_the_nearest_grapheme_boundary_never_inside_one`
(crates/tansy-gpui/src/tests/input.rs:210), including real-font runs. Upstream ask:
grapheme-aware nearest-caret API with documented EOF, ligature and tie behavior.

### 4. Focus-host div and synthetic AccessKit hierarchy

GPUI's builder namespaces synthetic IDs and appends pushed children to the current
parent; it exposes mutable parent data
(crates/gpui/src/window/a11y.rs:335; crates/gpui/src/window/a11y.rs:346).
Tansy builds the snapshot in child prepaint, publishes it through the host callback,
then overwrites every child list and the host's active descendant. The host remains
actual focus; synthetic nodes use physical window coordinates
(crates/tansy-gpui/src/retained/a11y.rs:48;
crates/tansy-gpui/src/retained/a11y.rs:565).
A callback phase/order change or a GPUI transform/reparenting change could corrupt
hierarchy, focus or bounds. Catch with consumer update/semantic tests
(crates/tansy-gpui/src/retained/a11y.rs:615;
crates/tansy-gpui/src/retained/a11y/semantics.rs:785), plus VoiceOver navigation of
nested views, clipped content and virtual lists. Upstream ask: nested synthetic-subtree
builder with explicit coordinate space and active-descendant contract.

TextInputs publish `read_only` when `editable` is false, including multiline fields.
The pinned macOS adapter allows the `setAccessibilityValue:` selector when text
ranges are supported and the node is not read-only, or when SetValue is advertised
(accesskit_macos-0.26.3/src/node.rs:1238). Tansy publishes the input value directly,
without TextRun children, so the consumer reports `supports_text_ranges() == false`.
TextInputs advertise Click, Focus and optionally ScrollIntoView, with no text-editing
actions. The selector gate therefore returns false for editable and read-only inputs.
An `editable` patch dirties the full accessibility snapshot in `Renderer::apply`;
the in-place refresh is only for slider values. Consumer tests cover both field kinds
and patches in both directions.

This selector gate does **not** make `AXValue` report as non-settable on macOS 26.5.1.
A live AX probe of both field kinds finds that AppKit calls the gate, receives false,
then falls back to `respondsToSelector(setAccessibilityValue:)` in
`_accessibilityConvenienceIsAttributeSettable`. AccessKitNode implements the setter
unconditionally and inherits no `accessibilityIsAttributeSettable:` implementation,
so `AXUIElementIsAttributeSettable(AXValue)` returns success/true for both editable
and read-only fields. `AXUIElementSetAttributeValue` also returns success, but the
false selector gate prevents the setter from running; the field values stay unchanged.
Tansy additionally registers no SetValue listener on inputs and rejects string-valued
SetValue requests. Correct read-only publication is necessary but does not fix this
adapter/AppKit query discrepancy. An upstream adapter fix must make the settable query
honor the same eligibility policy; no Tansy publication change preserving input
semantics is known to do so. Hiding the input from accessibility would remove the
query target at the cost of all assistive access and is not an acceptable workaround.

### 5. Accessibility action lifecycle and Blur fallback

GPUI clears listeners only at an active frame start
(crates/gpui/src/window/a11y.rs:275); unmatched Blur falls back to window blur
(crates/gpui/src/window.rs:7377). Tansy registers listeners only while active, handles
Blur on host and published nodes, and revalidates node eligibility when delayed
requests run (crates/tansy-gpui/src/retained/element.rs:103;
crates/tansy-gpui/src/retained/a11y/actions.rs:73;
crates/tansy-gpui/src/application.rs:507).
New listener retention/delivery or fallback rules could accumulate listeners or steal
keyboard focus. Catch with listener gating tests
(crates/tansy-gpui/src/retained/a11y/actions.rs:272) and stale-action/focus integration
cases (crates/tansy-gpui/src/tests/accessibility.rs:353). Headless action tests invoke
the registered body rather than a live adapter. Upstream ask: documented replacement
semantics for synthetic-node listeners and an explicit handled Blur result.

### 6. IME candidate bounds between edits and paint

The macOS `firstRectForCharacterRange` bridge ignores `actualRange`, returns the
handler rectangle directly, and turns None into an all-zero screen rectangle
(`crates/gpui_macos/src/window.rs:3491` at the pinned revision). Multiline
`bounds_for_range` therefore returns only the first visual-row fragment, including
a caret-width rectangle for an empty range. `selection_bounds_for_range` returns
individual row fragments; macOS does not call that API at this pin.

`PlatformInputHandler::compute_ime_candidate_bounds` (`gpui/src/platform.rs:2175`)
walks backward through UTF-16 indices to locate the start of the caret's visual row.
Each multiline query uses chunk-prefix binary searches, bounded chunk-local UTF-16
conversion, and row lookup. Only the requested row is shaped, with one most-recent
query shape retained by revision, byte range and look. Cold row-detail cache misses
retain InputLines' existing chunk materialization costs, including potentially large
single paragraphs. First-fragment queries never enumerate intervening selected rows.

Before every geometry callback, `sync_input_ime` consumes damage for just the routed
input and, for the focused input, applies the clamp and inner caret reveal that the
next layout would (§15). Thus AppKit queries immediately following native edits or
`setMarkedText` see current text, wrapping and scroll offset without waiting for
paint or JS (crates/tansy-gpui/src/retained/input.rs:847). Row shapes are produced
on demand at the last recorded content width; multiline geometry never falls back
to old glyphs or clamps new rows into the previous viewport. Only inputs without a
recorded content box, invalid ranges, and unrouted inputs return no geometry.
Multiline reversed, out-of-range and half-surrogate ranges are rejected; non-finite
points are rejected. Finite point hits clamp above/below the row span and past row
ends, using binary row search and the single-line grapheme hit algorithm.

All multiline query rectangles pass through `MultilineState::ime_to_window`, which
subtracts the input's own scroll offset exactly as paint's `row_origin` does; point
queries derive their inverse origin from that same mapping. The offset is read live
from the node's scroll state, the value paint draws with, never from a copy stored
with the last frame (crates/tansy-gpui/src/retained/input.rs:155).
Single-line stale-shaping/clamp fallback remains unchanged. Focused multiline paints
invalidate platform coordinates when text/caret, content, clip, scale, line height
or the inner scroll offset changes; identical geometry does not invalidate again
(crates/tansy-gpui/src/retained/input.rs:582). The offset is part of that key
because a wheel moves the composition's rows even while the caret is scrolled out of
view. A query cannot foresee ancestor scrolling or a content box that layout then
moves or resizes (an outer caret reveal, a constrained height). The candidate then
moves once: the key holds the edit revision and the content box, so the paint after
the edit invalidates and AppKit queries again.

Catch regressions with `multiline_ime_*` in `tests/multiline_ime.rs` and
`tests/typing.rs`, the IME and coordinate tests in `tests/multiline_scroll.rs`, and
the existing single-line geometry tests. MTI-9 must
check actual Japanese/Chinese composition across soft wraps and empty paragraphs,
candidate placement at the caret-row start immediately after edits, and placement
after internal/ancestor scrolling, resize and focus changes. Headless tests do not
prove AppKit screen conversion or real-font glyph placement.

### 7. Animation scheduling: one coalesced next-frame request

GPUI exposes next-frame invalidation through `request_animation_frame`
(crates/gpui/src/window.rs:2942): it queues `on_next_frame`, which notifies the
current view (window.rs:2922). Tansy has two call sites: measured-list continuation
at the end of `Renderer::layout`, and native animation demand at the end of
`Renderer::paint`. Each requests at most once per drawn frame, regardless of the
number of rows, spinners or rehover recordings. Windowed estimated lists measure under
the same shared budget and use the same continuation request. Measured-list continuation remains
independent of reduce motion because it completes layout rather than decorative motion.

`retained/animation.rs` stores running loops by core identity, outside NodeState.
Immediately before layout, prepaint reads `BackgroundExecutor::now()` once
(crates/gpui/src/executor.rs:192). Rehover's second layout/record uses that same time.
The epoch begins with the surface's first active animation frame and survives stopping,
detaching and list-window eviction. Every spinner uses its elapsed phase modulo one
second. Empty animation storage skips the clock and all per-node animation lookups;
prepaint tests emptiness once and recording reuses the frame’s active flag. Color is cached from the effective
style, with gray fallback; accumulated opacity applies at recording time.

Only a positive visible arc sets the frame's painted flag; each recording resets it,
so only the final recording determines demand. Hidden, clipped, scrolled-out,
unrealized, detached and destroyed indicators request no further frames.
`App::reduce_motion()` (app.rs:1405) freezes loops at angle zero and suppresses requests;
`set_reduce_motion` refreshes windows (app.rs:1411). This stage uses only that GPUI flag,
which is not connected to a platform preference at this pin.

Paint-field transitions (`background`, `border_color`, `opacity`) share this clock
and demand rule, in a second map of the same storage keyed by core identity, so an
indicator can spin and fade at once and NodeState does not grow. `refresh_style`
compares the old and new decoration; a changed field of a node painted in the previous
drawn frame starts from the value it last drew, with the after-change effective
style's timing. The decoration always holds the target and recording draws the eased
value. GPUI's `linear`, `quadratic`, `ease_in_out` and `ease_out_quint`
(elements/animation.rs:490,495,500,510) are the curves. A transition's clock starts at
the first frame that draws it. Each painted frame then drops every transition its final
recording did not draw, so hidden, culled, detached and unrealized nodes snap and
request nothing. Reduce motion snaps without requesting. Because rehover can start a
transition after prepaint found nothing animating, paint reads the clock again before
each recording when prepaint did not (`ensure_clock`). Paint-field frames do no Taffy work.

Margin transitions share the same storage, eligibility, after-change timing, interruption
and cancellation rules. Only styles with a positive transition duration read the old
margin from the existing converted layout style (or the in-flight tween target); no
margin cache is retained. NodeState stays 208 bytes. Before `convert_styles`, layout samples active margins at
`begin_frame` time and queues exactly their nodes for restyle. The sampled point edges
override the target margins using the same device scaling as `container_style`. Taffy
recomputes the dirty ancestor path and sibling positions; hit regions and accessibility
bounds follow layout. Dropping an undrawn margin queues restoration of its target style,
so a revealed or re-realized node cannot retain a stale sampled layout. Measured
(estimated-mode) row descendants snap to avoid remeasurement every frame; fixed-extent
row descendants animate within the unchanged row extent. Edges interpolate linearly
in points; only point-to-point edges animate. v17 accepts no auto or percentage margin
edges, so there are no mixed-unit margin transitions. Switch declares 150 ms ease-out
on its track background and thumb margin; all frames run natively and reduce motion snaps.
Opacity over text uses the public paint scope in §2: animation frames reuse cached
shapes, without `shape_text`, paragraph rebuilds or measurement.

Arc geometry uses `PathBuilder::stroke`, `arc_to` and `build`
(path_builder.rs:88,155,244), then `Window::paint_path` (window.rs:5005), which applies
the recorded content mask and scales the vertices. The arc is clipped to its content
box and ancestors. Tests in `src/tests/animation.rs` advance the fake executor clock
(executor.rs:215), inspect scene vertices and run `simulate_next_frame`
(window.rs:2952). They cover paint-phase requests, culling, phase continuity, reduce
motion and zero style/layout writes on a JS-free surface. Pin upgrades must also run
`measured_rehover_defers_a_second_compute_to_the_next_native_frame` and the
incremental, hover, focus and scroll suites. Delivery while occluded or minimized and
the on-screen appearance remain unverified.

### 8. Atlas retirement through `App::drop_image`, deferred past the frame

`App::drop_image(image, current_window)` removes atlas entries from every window and
must receive the leased current window explicitly (crates/gpui/src/app.rs:3217); the
window removes every frame key (crates/gpui/src/window.rs:5427). Atlas upload is keyed
by image identity, independent of the Rust Arc lifetime (crates/gpui/src/window.rs:5329),
so dropping our Arc alone never frees GPU data. When the decoded-image cache evicts an
entry, Tansy clears the node references at once and calls `drop_image` in a `cx.defer`
effect that runs after the enclosing GPUI update, so no sprite of the frame being
assembled is removed (crates/tansy-gpui/src/application.rs:162-165). We rely on deferred
effects running after that update's paint, and on `drop_image` removing the atlas
entry immediately. Test: `eviction_defers_actual_atlas_drop_until_after_current_update`
(crates/tansy-gpui/src/tests/image_loading.rs:534) checks the real atlas entry before
and after the deferred effect. Not proven: that physical VRAM shrinks (driver
behaviour). Upstream ask: automatic atlas retirement tied to image lifetime, or a
documented explicit retirement contract.

### 9. Quad-run layers depend on scene ordering

Scene layers share an order; primitives are sorted/batched by kind and order
(crates/gpui/src/scene.rs:98; crates/gpui/src/scene.rs:151).
Tansy groups maximal consecutive quad runs into a layer bounded by their visible
union, never combining sprites or paths with that run. `PaintOp::Path` ends a quad
run just as text and images do, preserving the arc between its background and border
(crates/tansy-gpui/src/retained/paint.rs:874). Changing overlap/order calculation or
primitive tie ordering can move borders/backgrounds across text/images. Catch with
scene oracle and image order cases (crates/tansy-gpui/src/tests/oracle.rs:85;
crates/tansy-gpui/src/tests/images.rs:252). Upstream ask: documented painter-order
layer semantics or a bulk quad API that preserves arbitrary insertion order.

### 10. Layout rounding and rectangular clipping are mirrored

Tansy duplicates crate-private half-toward-zero/device/stroke rounding and absolute
edge snapping (crates/tansy-gpui/src/retained/layout.rs:444;
crates/gpui/src/util.rs:130; crates/gpui/src/taffy.rs:356). The persistent Taffy tree runs
in device pixels with Taffy rounding disabled; GPUI-compatible snapping happens later
(crates/tansy-gpui/src/retained/layout.rs:614). Rectangular ContentMask clips
primitives; rounded corners do not create rounded descendant clips
(crates/gpui/src/window.rs:2458;
crates/tansy-gpui/src/retained/paint.rs:17). A GPUI/Taffy conversion, rounding or
clipping change can make retained geometry differ from divs. Catch differential,
styles, bounds, paragraph, scroll and scaled-image cases
(crates/tansy-gpui/src/tests/differential.rs:1;
crates/tansy-gpui/src/retained/tests.rs:132;
crates/tansy-gpui/src/tests/scroll.rs:482). Upstream ask: public style conversion and
snapping helpers, plus a documented mask coordinate/shape contract.

Long clipped child lists cache a split per layout generation. Absolute children and
children declaring any non-zero point/percent inset in their base or hover/pressed/focus
styles go into a side list (even when the overlay is inactive). Direct native-list rows
are exempt because their own position/inset is ignored. The remaining flow extents must
have non-decreasing starts and ends; negative margins and overflowing descendants still
trigger the geometry fallback. At most 128 side children are probed per frame; larger
sets scan the original child list once. This caps exception work while allowing the
100 exceptions in the 10,000-row `many_absolute` benchmark. Both paths are O(N) worst
case, never quadratic. Ordered flow candidates and side entries merge by tree index
using iterators and the retained traversal stack, preserving paint and hit order without
per-frame allocation. A stable clipped frame examines O(log N + visible + side) extents.
`render_timing --position-only` reports mount, unchanged and scroll frames for 10,000
rows with no absolute children, one middle absolute child, or every hundredth absolute.

### 11. Retained shaping, alignment hit tests and headless probes

GPUI rotates and clears two layout-cache generations each frame
(crates/gpui/src/text_system/line_layout.rs:584). Tansy retains WrappedLines and caches
unwrapped/last wrapped widths; it adjusts hit-test x for each aligned wrapped row
(crates/tansy-gpui/src/retained/text.rs:100;
crates/tansy-gpui/src/retained/text.rs:482;
crates/gpui/src/text_system/line.rs:530).
Font-cache/lifetime, wrapping or alignment changes could leave stale measurements or
incorrect span targeting. Run paragraphs, incremental, oracle and memory cases
(crates/tansy-gpui/src/tests/paragraphs.rs:65;
crates/tansy-gpui/tests/memory.rs:163). Headless glyphs rasterize nothing; tests use
underlines to expose text color/geometry (crates/tansy-gpui/src/tests/probe.rs:1;
crates/gpui/src/platform.rs:1647). Scene success cannot establish real
font rasterization or presentation. Upstream ask: stable retained text-layout handles,
alignment-aware hit testing and inspectable headless glyph paint data.

### 12. Image byte format and frame-index preconditions

GPUI RenderImage stores BGRA despite image::Frame's RGBA-named container
(crates/gpui/src/assets.rs:42); paint_image expects a valid frame index and can panic
on invalid caller-supplied data (crates/gpui/src/window.rs:5335). Tansy independently
bounds dimensions/area/byte length, constructs one frame and always paints frame zero
(crates/tansy-gpui/src/retained/image.rs:30;
crates/tansy-gpui/src/retained/image.rs:119). A format/channel-order or frame contract
change can swap colors or invalidate upload assumptions. Catch bitmap seam rejection
and BGRA preservation tests (crates/tansy-gpui/src/retained/image.rs:491), then view a
red/blue/translucent image on screen. Upstream ask: typed BGRA frame constructor and
fallible frame validation at the public paint boundary.

### 13. macOS adapter focus state, platform filter and AXFocused=false

Tansy's update is correct at the source: the focus-host div is GPUI's focus
(crates/gpui/src/elements/div.rs:2427; crates/gpui/src/window/a11y.rs:564), its
active descendant is the Tansy node (crates/tansy-gpui/src/retained/a11y.rs:708), and
the consumer resolves that to the focus (accesskit_consumer-0.38.0/src/tree.rs:544).
The macOS adapter still reports nothing focused. GPUI makes the window key inside
`open_window` (crates/gpui_macos/src/window.rs:1314; crates/gpui/src/window.rs:1677)
and only then calls `a11y_init` (crates/gpui/src/window.rs:1755), which creates the
adapter with the view marked unfocused (accesskit_macos-0.26.3/src/subclass.rs:157).
Only a later become/resign-key updates that state
(crates/gpui_macos/src/window.rs:3251). Until then the consumer has no focus
(accesskit_consumer-0.38.0/src/tree.rs:540): every AXFocused is false, the view's
focused element is null (accesskit_macos-0.26.3/src/adapter.rs:248), and no
AXFocusedUIElementChanged is raised. Measured on 2026-11-11 with a packaged app at
the same pin: AXFocused=true on a field moved Tansy focus but kept reading false; after
another app was made frontmost and the window back, it read true and the notification
arrived. The application's AXFocusedUIElement was the AXWindow throughout, even after
that cycle. The adapter subclasses the content view
(accesskit_macos-0.26.3/src/subclass.rs:229), while GPUI's first responder is a subview
(crates/gpui_macos/src/window.rs:1224). That probably explains it, but it is not
verified. Tansy cannot reach the adapter: it is private to gpui_macos and the
workspace forbids unsafe code. Upstream ask: seed the adapter with
`isKeyWindow` right after it is created, and expose focus from the first responder.

The adapter exposes only children that pass `common_filter`
(accesskit_macos-0.26.3/src/node.rs:1332). A child outside a clipping parent survives
only if it is focused, or if its nearest sibling on one side intersects the parent
(accesskit_consumer-0.38.0/src/filters.rs:18;
accesskit_consumer-0.38.0/src/filters.rs:66). A list row that holds focus beyond the
neighbour row fails both tests, so the adapter destroys the row's subtree, focused
node included (accesskit_macos-0.26.3/src/event.rs:253). That happens even while the
host is focused, and it also drops a focused row while the view is unfocused. A list
therefore waives `clips_children`, which only this filter reads, while one of its
published rows holds focus (crates/tansy-gpui/src/retained/a11y.rs:330;
crates/tansy-gpui/src/retained/a11y/lists.rs:90). A list
declared `none` keeps its bare Group either way, so its rows never move.

AXFocused=false sends Focus to the root only when the root is focusable
(accesskit_macos-0.26.3/src/node.rs:639). GPUI's root Window has no Focus action and
is never the tree focus, so nothing reaches GPUI. AppKit documents that false cannot
unfocus, so Tansy keeps Blur for platforms that send it. These are adapter mappings,
not gaps in what Tansy publishes (crates/tansy-gpui/src/retained/a11y.rs:665;
crates/tansy-gpui/src/retained/a11y.rs:675):

- A checkbox maps to `toggled != False`, so mixed reads true
  (accesskit_macos-0.26.3/src/node.rs:325).
- A Tab without a selection reads false (accesskit_macos-0.26.3/src/node.rs:330).
- 0.26.3 has no expanded or busy accessor.
- The adapter raises focus, value, title, selection, destroyed and announcement
  notifications, but never AXLayoutChanged (accesskit_macos-0.26.3/src/event.rs:60;
  accesskit_macos-0.26.3/src/event.rs:295).

Catch: `an_off_window_focused_row_is_published_and_is_the_consumer_focus` walks the
filtered hierarchy with the host both focused and unfocused
(crates/tansy-gpui/src/tests/accessibility.rs:1147). Then repeat the key-window probe
on macOS: launch, set AXFocused before any activation change, and read it back.

List content lengths, scroll maxima, offsets, anchors and wheel remainders use
f64 logical points without a separate 2^24-point content cap. The existing row
count and per-row extent bounds keep content below 2^50 points, including gaps
and padding. Fixed, measured and windowed rows subtract their logical offset
before narrowing to f32 device coordinates; paint, hit testing and accessibility
consume those relative placements. Indicator ratios also stay f64 until their
viewport-relative geometry is narrowed. Ordinary ScrollView geometry retains
its Taffy f32 content limit.

A windowed list's logical rows (`retained/list_logical.rs`) are run-length chunks
on the leaves of one summary tree, with empty leaves between chunks (a
packed-memory array). The first measurement in a never-measured run densifies
its 64-row window by a local rewrite of that chunk and its two neighbours. Only one
small aligned window of leaves moves to make room, so a measurement pass that opens k
windows costs O(k (64 + log² C)) amortized for C chunks, whatever C is. Cap
eviction finds the first and last evictable chunks through the tree and forgets
them the same way. Two cases still rebuild the whole store in O(C): a batch that
opens at least C / 16 windows, which is O(64k) anyway, and every commit with
splices. A JS that prepends on every commit therefore pays one O(C) pass per
commit, never one per measurement pass. Nothing here depends on GPUI.

The 4 MiB per-list and 16 MiB per-surface caps bound real allocation. The charge
is the heap of every Dense chunk's rows (5 bytes a row) plus 112 bytes a leaf: a
64-byte `Option<Chunk>` slot and two 24-byte tree nodes. Leaves are counted as the
allocated capacity, but at least 8/3 per chunk. That floor is the hysteresis. A
growth doubles the leaves at 3/4 full, which leaves 3/8 of them full, so after a
growth the floor already covers them and the charge does not jump. Without the
floor, one pass would forget a third of the remembered rows. A shrink only lowers
the charge. A 1M-row scroll-through plateaus at 433,856 remembered rows, charged
4,194,240 bytes, of which 4,004,288 are really allocated.

Every commit edits the index in place: every range answer, every hide or unhide
of a mounted row, every estimate change and every splice. Before the edit, the
anchor restore reads everything it needs from the old rows: the old offset, the
anchor row's old extent and the old start of the fallback row. While the index is
still unedited, `PendingEdits` decides whether the anchor survives the commit's
splices and stays visible, and otherwise which row is the fallback. It reads the
commit's splice map, its sorted collapse edits (in rows after the splices) and the
new estimate, in O((S + M)(log S + log C + 64)) for S splices and M edits.

The fallback is the nearest old row after the anchor (else before it) that
survives the splices and will be positive. With no survivor, the list keeps its
current offset, clamped to `0 ..= max(0, total - viewport)` in the new content;
an emptied list therefore lands at 0. Inserted rows never qualify. Splices
and edits keep every survivor's remembered extent and state, so it is the nearer
of two candidates:

- the nearest survivor that is positive under its old visibility and the new
  estimate and that no edit collapses. The search jumps over removed ranges and
  steps past rows the edits collapse;
- the nearest edit that unhides a survivor with a positive extent.

Each value comes from the same call on the same index that a restore over a copy
would make, so the offset is bit-identical to that restore. A seeded property test
checks this over 200 to 1M rows. Its commits mix inserts, removals and moves
(including of the anchor row) with collapse edits and estimate changes. Deriving
the old start from the new one minus the edits' summed deltas would not be
bit-identical: f64 sums depend on the summary tree's shape, which the edits change.
In that test, 205 of 1,116 collapse-only fallbacks differed in their low bits.

No commit copies the index. A copy at the 1M-row cap took 0.38 ms, about twice
`apply`'s O(C) rebuild of the store for a splice. Without it, the release
`list_windowed_splice` shape's 1M commit frame (a 10-row prepend after a
scroll-through) fell from 0.58 to 0.25 ms median. A renderer test counts copies
across mounts, hides, an estimate patch and splices.

### 14. Windowed-list range requests leave the frame through `App::defer`

Native `list_range` requests are computed once per drawn frame from final geometry,
at the end of the surface element's paint, after a possible rehover layout
(crates/tansy-gpui/src/retained/element.rs:127;
crates/tansy-gpui/src/application.rs:476). The event callback may re-enter the
surface, so it must not run while the surface entity is leased. Tansy hands the
events to `cx.defer` (crates/gpui/src/app.rs:2480). GPUI draws inside an app update
whose final `finish_update` flushes effects, and a defer effect runs its callback
there (crates/gpui/src/app.rs:1437; crates/gpui/src/app.rs:2299), after the lease
and the frame end and before the next platform event. Rendering diagnostics use the
same path. If GPUI ran deferred effects inside the draw, the callback could re-enter
the leased surface. Catch with the headless request tests, which record events
through the production callback (crates/tansy-gpui/src/headless.rs:207;
crates/tansy-gpui/src/tests/list.rs:6149), and the runner's end-to-end windowed tests
(crates/tansy-runner/src/tests/windowed.rs:591). Upstream ask: a documented
end-of-frame hook that runs outside entity leases.

Windowed reservoir trimming (SEC-5b) ignores a mounted one-row run only when
it is the current focus row or the governing sticky marker at the visible start.
`Windowed::request` queries the existing `RowIndex`'s `StickyIndex::active` in
O(log H), including nonsticky boundaries and regardless of drawable state. A pin
outside the trim interval therefore does not cause requests during covered travel.
A stale focus/header pin, any other singleton, or a larger run still triggers
trimming normally. Coverage/layout gaps, requested range and focus calculation,
viewport-travel hysteresis and identical-request suppression are unchanged. Native
regressions in `src/tests/windowed_hostile.rs` simulate reservoir answers with the
SEC-11 predecessor pin and compare requests across a 5,000-row section against a
list without metadata, plus distant focus, stale header and unrelated singleton cases.

### 15. Multiline TextInput scrolling keeps its own offset, not a `ScrollHandle`

GPUI's `ScrollHandle` is state of one `div` (crates/gpui/src/elements/div.rs:4343). The
div's own wheel listener adds the whole delta to its offset and passes no remainder
outward (crates/gpui/src/elements/div.rs:3444). The div clamps the offset against its
laid-out children. `uniform_list` keeps a separate handle with its own item-height
model (crates/gpui/src/elements/uniform_list.rs:80). Tansy draws one custom element
with no GPUI divs inside. Neither handle gives innermost-first routing with an
outward remainder (docs/protocol.md, Events), and neither can take an extent from a
text model.

Multiline measurement, painting, caret/IME queries, hit testing and scroll extents
all wrap at the unsnapped logical content width minus `CARET_WIDTH`
(`multiline_content_width` in `input.rs`); only the painted clip follows snapped box
edges. Deriving the width from snapped absolute edges let a paragraph at an exact
threshold measure two rows and paint one (MTI-WRAP).

A multiline input therefore stores its vertical offset in the same retained
`OrdinaryScroll` as a ScrollView (crates/tansy-gpui/src/retained/scroll.rs:29). The
renderer gives it vertical scroll state whatever its props say
(crates/tansy-gpui/src/retained/mod.rs:1627). Paint records it as a scroll region
inside its nearest scroll ancestor (crates/tansy-gpui/src/retained/paint.rs:864).

- **Clamp.** The extent is rows at the measured width times the snapped line height,
  minus the content-box height. Rows come from `InputLines`, not Taffy's scroll size,
  and the clamp runs in the same pass as the containers' clamp
  (crates/tansy-gpui/src/retained/mod.rs:1264).
- **Auto-grow.** An auto-growing input below `max_lines` has extent zero. It passes
  the whole wheel delta outward.
- **Caret reveal.** Only the focused input reveals its caret. The caret row is
  recomputed only when the edit revision, the measured width or the wrap generation
  changes, so a wheel position survives idle frames. After a native edit or caret
  move (`post_text_change`), layout reveals the caret row in the input's scroll
  ancestors through `reveal_rect`, not the input's border box
  (crates/tansy-gpui/src/retained/input.rs:2226;
  crates/tansy-gpui/src/retained/focus.rs:412). Horizontally, that rectangle spans
  the content box, because the caret's x needs a shaped row and layout has none.
- **IME queries.** The inner reveal is one function, `MultilineState::reveal_caret`
  (crates/tansy-gpui/src/retained/input.rs:1570), which an IME query (§6) also
  runs, after clamping, so a query between a native edit and the next paint answers
  with the offset that paint draws. The query runs no layout. It uses the last
  layout's content box height, or, for a field whose last box was exactly its
  measured content height, the height its current rows give
  (crates/tansy-gpui/src/retained/input.rs:1544). The reveal is keyed like
  layout's, so layout finds it done and a wheel position survives repeated queries.
  If layout then produces another viewport height, it reveals again against its
  own, and §6's invalidation sends AppKit back for the moved caret. The outer
  (ancestor) reveal stays in layout.
- **Paint.** Only rows inside the scrolled clip are shaped and painted. The
  placeholder's wrap is retained per width, so an idle empty field wraps and shapes
  nothing (crates/tansy-gpui/src/retained/input.rs:1864).
- **Non-finite deltas.** A NaN or infinite wheel component is ignored for every
  container before routing (crates/tansy-gpui/src/retained/mod.rs:1385).

Tests: crates/tansy-gpui/src/tests/multiline_scroll.rs. If a later GPUI pin gains a
remainder-passing nested scroll API, it still could not drive this retained element.
Recheck only GPUI's `ScrollDelta::pixel_delta` conversion
(crates/tansy-gpui/src/retained/element.rs:172).

### 16. Multiline TextInput keys and pointer use no GPUI text-editing API

Pinned GPUI has no text view or line-navigation API to reuse. Its only per-row hit
primitives are `LineLayout::x_for_index` and `closest_index_for_x`
(crates/gpui/src/text_system/line_layout.rs:109, :79), which act on one shaped line.
Keys reach the surface as raw `Keystroke`s in its key listener
(crates/tansy-gpui/src/application.rs:982). Tansy maps them itself
(`multiline_key_action`, crates/tansy-gpui/src/retained/input.rs:1422) before
platform text input sees them. A handled key stops propagation, as on a single line.

- **Rows.** Up/Down, Page Up/Down, Home/End and Cmd+Left/Right resolve against the
  `InputLines` index at the last painted width, which is the wrap the user sees
  (`MultilineState::caret_plan`, crates/tansy-gpui/src/retained/input.rs:1881).
  Core damage first reaches the index, as for an IME query (§6). Core applies the
  target as `EditCommand::MoveTo`. A row move shapes at most two rows: the head's row
  when no goal is held, and the target row. Painted rows are reused while they show
  the live text. Lookups are binary searches over chunks.
- **Goal x.** It is stored with the edit revision that the vertical move produced
  (`Goal`, crates/tansy-gpui/src/retained/input.rs:1599). Any later revision drops
  it, whether from typing, a click, an undo or a JS acknowledgement.
- **Affinity.** End, Cmd+Right, a vertical move or a pointer hit that lands on its
  row's end sets Upstream for the resulting revision. At a soft wrap, the caret then
  draws at the end of the upper row. `affinity_for(revision)` resets it on the next
  revision.
- **Edges.** Up from the first row goes to the text start. Down from the last row
  goes to the text end. Cmd+Up/Down go to the text ends, and Option+Up/Down to the
  paragraph ends (core `Home`/`End` and `ParagraphStart`/`ParagraphEnd`).
- **Pages.** A page is the content-box height less one row, rounded down to whole
  rows, and at least one row. Page Up/Down move the caret that many rows with the
  goal x. They also move the offset by the same amount, clamped, so the caret keeps
  its place in the viewport (`finish_caret_move`,
  crates/tansy-gpui/src/retained/input.rs:1143). Past either end, the caret goes to
  the text start or end. This is design question Q4 ("move the cursor"). Strict
  AppKit only scrolls.
- **Cmd+Backspace** deletes the selection, else from the head's visual row start to
  the head as one ranged `Replace` (`line_start_deletion`,
  crates/tansy-gpui/src/retained/input.rs:1982). At any row start, including a
  paragraph start immediately after LF, it does nothing, matching TextEdit.
- **Enter.** In `newline` mode, Enter, Shift+Enter and Option+Enter insert LF. In
  `submit` mode, Enter posts `submit` and inserts nothing, and Shift+Enter or
  Option+Enter insert LF. Cmd+Enter submits in both modes. LF goes through core's
  validated edit path, so a read-only input refuses it.
- **Pointer.** A press or drag maps y to a row through the live offset: the row top
  is row × line height − offset, from the content top
  (`MultilineState::hit`, crates/tansy-gpui/src/retained/input.rs:2487). The row
  need not be painted. A drag past the viewport's top or bottom edge therefore
  selects into the scrolled-away rows at that distance, clamped to the first and
  last rows. The hit shapes only that row. Each pointer move reveals the selection
  end by moving the input's viewport. There is no timed autoscroll while the pointer
  stays still; that would need timed frames (§7).

Tests: crates/tansy-gpui/src/tests/multiline_keys.rs.

**Release hand bench (MTI-9a, base 2d59625).** `render_timing --multiline-only` uses
the native typing field: 10,000 one-row paragraphs, a controlled 40-row viewport, the
caret about 5,000 rows down. Each sample is one key-down or drag step through
`Window::dispatch_event` to the production handler, plus its one drawn frame. There
are 250 samples per metric and the warm-up is excluded. The figures are the median of
3 run medians / median of 3 run p95s, in ms; `command` is the dispatch alone.

| Path                                |         Total |     `command` |         Frame |
| ----------------------------------- | ------------: | ------------: | ------------: |
| Up/Down, caret rows unpainted       | 0.792 / 0.872 | 0.736 / 0.815 | 0.055 / 0.067 |
| Page Down                           | 0.842 / 0.929 | 0.784 / 0.868 | 0.055 / 0.084 |
| Cmd+Backspace mid-row               | 1.698 / 1.805 | 1.620 / 1.715 | 0.077 / 0.116 |
| Drag step to a row out of view      | 0.799 / 0.876 | 0.738 / 0.812 | 0.060 / 0.098 |
| Native typing (same run, for scale) | 0.105 / 0.115 | 0.029 / 0.038 | 0.075 / 0.081 |

At that base none met the 0.3 ms native typing target. `/usr/bin/sample` put the
excess in the `change_text` snapshot that a controlled or `change_text` input posts
on every selection change. The snapshot copied the whole text and made four
scalar-by-scalar scans up to the caret: two `utf8_to_utf16` calls, then two UTF-16
boundary checks in `TextChange::new`. Cmd+Backspace added core's ranged-replace
costs: `utf16_range_to_utf8`, a prefix scan, and `History::record` →
`Affixes::between`, a whole-text affix scan.

**MTI-11 (base 722794d).** Nothing JS receives changed:

- The renderer builds the snapshot with `TextChange::from_edit_state`
  (crates/tansy-core/src/protocol.rs). It converts anchor and head in one scan and
  skips the re-validation that `EditState` already guarantees. `TextChange::new`
  still validates every untrusted value.
- The UTF-16 conversions in `editing` count 64-byte blocks in vector registers: a
  lead byte weighs its scalar's UTF-16 units and a continuation byte weighs nothing.
  They are still linear, but about 15 times faster: 12 µs instead of 190 µs for
  300 KB of ASCII.
- The history derives its fallback affixes by widening the replaced range's outside
  (`Affixes::widen`). It no longer diffs the whole text scalar by scalar.

Property tests prove each one equal to the code it replaced
(crates/tansy-core/src/editing/offset_tests.rs). Same field and caret, 4 alternating
release rounds against the base, median of run medians / of run p95s, in ms:

| Path                           |    Base total |  MTI-11 total | MTI-11 `command` |
| ------------------------------ | ------------: | ------------: | ---------------: |
| Up/Down, caret rows unpainted  | 0.887 / 5.976 | 0.105 / 0.122 |    0.052 / 0.059 |
| Page Down                      | 0.952 / 2.590 | 0.106 / 0.119 |    0.052 / 0.059 |
| Cmd+Backspace mid-row          | 1.847 / 3.087 | 0.153 / 0.173 |    0.079 / 0.088 |
| Drag step to a row out of view | 0.846 / 0.956 | 0.111 / 0.127 |    0.052 / 0.060 |
| Native typing                  | 0.110 / 0.210 | 0.107 / 0.130 |    0.030 / 0.040 |

The snapshot at byte 301,300 now costs about 20 µs, 7 µs of it the 570 KB text copy.
The copy stays because the wire carries the whole text. Its scan grows with the
caret's offset, to about 30 µs at the end of this text.

## Ordered pin-upgrade checklist

1. Record the old revision and current test baseline. Update both workspace pins and
   inspect the lockfile together (Cargo.toml:36; Cargo.lock:1927). Check platform and
   test features against both upstream manifests before compiling.
2. Diff the upstream files below, including platform code and paired AccessKit versions.
   Re-run the searches against Tansy, classify newly introduced methods and update
   this map. Follow re-exports, deref methods and generated styled/refinement APIs;
   grep alone does not infer Rust receiver types.
3. Review the thirteen dependencies above before mechanical compilation fixes. In
   particular check view topology, candidate bounds, synthetic callback phase, opacity,
   scene ordering, rounding, text-cache lifetimes and atlas retirement.
4. Run `pnpm install --offline`, then
   `CARGO_TARGET_DIR=/tmp/tansy-target-gpuidoc pnpm check` from this checkout. Use a
   fresh, task-specific target directory for a new upgrade. This runs build, rustfmt,
   Clippy with warnings denied, Rust workspace tests, Biome, directive lint,
   TypeScript checks and Vitest (package.json:6).
5. For diagnosis, narrow with `cargo test -p tansy-gpui --all-features <filter>` using
   the same isolated target dir, then repeat the full check after fixes. Coverage map:

   | Test files under crates/tansy-gpui                                                     | Reliance                                                                                                                                     |
   | -------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------- |
   | src/tests/composition.rs, typing.rs, input.rs                                          | Session gate/reset seam, UTF-16 queries, stale candidate bounds, grapheme carets, selection/mark paint                                       |
   | src/tests/accessibility.rs; src/retained/a11y.rs and a11y/{actions,semantics,lists}.rs | Synthetic IDs/hierarchy, focus host, action eligibility/delivery, clipping and list semantics; consumer validation                           |
   | src/tests/images.rs, image_loading.rs; src/retained/image.rs                           | BGRA validation, atlas admission/reuse/culling, opacity/radius/order, stale requests and latched paint failures; **no retirement assertion** |
   | src/tests/{differential,oracle,styles,bounds,paragraphs,rendering}.rs                  | Div parity, scene order, snapping, wrapping, alignment, underline probes                                                                     |
   | src/tests/{focus,hover,scroll,list,incremental,hidden,depth}.rs                        | Native interaction, one-frame notifications, culling/virtualization, invalidation and retained geometry                                      |
   | src/tests/windowed_{measured,focus,accessibility,hostile}.rs                           | Windowed lists: remembered extents, budgets, pending Tab traversal, logical and placeholder accessibility                                    |
   | src/tests/{transport,lifecycle}.rs; tests/{memory,mount_storage}.rs                    | Foreground lease/channel teardown, quit hooks, retained caches and storage bounds                                                            |

   These files are the coverage entry points; the exact assertions and limits are
   cited in the corresponding workaround above.
6. On macOS, run an actual app containing TextInputs and exercise Japanese/Chinese
   composition across Tab, clicks, removal/hiding, programmatic focus, scrolling,
   resizing and window activation. Candidate placement must remain at the field
   before and after repaint. Confirm native view lookup succeeds. Headless reset-hook
   tests do not execute AppKit discard (workarounds 1 and 6).
7. With VoiceOver active, inspect nested role/name/value/state, active descendant,
   focus/Blur, Click, ScrollIntoView and offscreen virtual rows; disable/re-enable it
   and check listener counts/focus. Headless tests do not activate the adapter
   (crates/tansy-gpui/src/tests/accessibility.rs:1).
8. Present images with distinct red/blue channels, transparency, all resize modes,
   clipping, radius, ancestor opacity and border/text overlap at multiple backing
   scales; replace/destroy repeatedly and inspect atlas/GPU memory. Headless scene
   inspection checks primitive data, not GPU output or retirement (workarounds 8/12).
9. Exercise Linux Wayland/X11 and Windows input, fonts, scale and accessibility before
   claiming cross-platform validation. Recheck any new frame scheduling while JS is
   stalled; native input/layout/paint must remain independent of JS (AGENTS.md:13).

Suggested read-only upstream diff (run inside the verified Zed checkout; NEW_REV is
the proposed commit available in that checkout):

```sh
git diff 58e29b637c8670770817245e05e08bd9bd19b408 NEW_REV -- \
  crates/gpui/Cargo.toml crates/gpui/src/gpui.rs \
  crates/gpui/src/app.rs crates/gpui/src/app \
  crates/gpui/src/window.rs crates/gpui/src/window/a11y.rs \
  crates/gpui/src/element.rs crates/gpui/src/elements \
  crates/gpui/src/styled.rs crates/gpui/src/style.rs \
  crates/gpui/src/geometry.rs crates/gpui/src/taffy.rs crates/gpui/src/util.rs \
  crates/gpui/src/scene.rs crates/gpui/src/text_system.rs crates/gpui/src/text_system \
  crates/gpui/src/input.rs crates/gpui/src/interactive.rs crates/gpui/src/assets.rs \
  crates/gpui/src/executor.rs crates/gpui/src/platform/test \
  crates/gpui_macros crates/gpui_platform crates/gpui_macos \
  crates/gpui_apple crates/gpui_linux crates/gpui_windows crates/scheduler \
  Cargo.toml Cargo.lock
```

Mechanical discovery used from the Tansy root:

```sh
rg -n 'gpui::|use gpui|GPUI' crates/tansy-gpui
rg -n 'window\.|cx\.|context\.' crates/tansy-gpui
rg -n 'drop_image|request_animation_frame|closest_index_for_x|bounds_for_range' crates/tansy-gpui
rg -n 'gpui_platform|accesskit|objc2|raw_window_handle' crates/tansy-gpui Cargo.toml Cargo.lock
```

## Verification limits

This document is a source audit at the stated pin, not evidence that a future upgrade
works. Automated checks do not establish actual AppKit IME behavior, VoiceOver
presentation, GPU image output/retirement, or Linux/Windows behavior. No live checks
of those surfaces were performed for this document. The atlas-retirement gap is
reported for follow-up; this docs-only change does not fix it.

## macOS Reduce motion

Tansy reads `NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion`
when the production surface starts and whenever its window becomes active, then
updates `App::set_reduce_motion`. ActivityIndicator becomes a static arc and native
transitions snap without requesting animation frames. Reads run on GPUI's main
thread outside layout/paint. Headless surfaces use an injected reader in tests.

At objc2-app-kit 0.3.2, `NSWorkspace::sharedWorkspace` (generated/NSWorkspace.rs:50)
and the setting getter (generated/NSAccessibility.rs:166) are safe bindings, enabled
by `NSWorkspace` and `NSAccessibility`. Notification registration in the paired
objc2-foundation 0.3.2 requires unsafe calls (generated/NSNotification.rs:145,212),
so Tansy uses activation refresh: changing the setting while Tansy stays active is
observed on its next activation. Non-macOS readers leave GPUI's default flag alone.

The fake-clock activation tests exercise a preference change during an in-flight
background/margin transition, snapping both to their targets, then starting another
transition while reduced motion is enabled. Disabling the preference on a later
activation restores interpolation and frame requests. These tests validate the
activation-to-renderer path; they do not validate delivery of macOS setting changes.

## Slider paint and pointer drag

A Slider draws three ordinary quads (track, fill, thumb) between its background and
border, recorded by `record_slider` (crates/tansy-gpui/src/retained/paint.rs) from
geometry in crates/tansy-gpui/src/retained/slider.rs. `Window::paint_quad` snaps quad
bounds to device pixels (crates/gpui/src/window.rs:4934;
crates/gpui/src/window.rs:3525), and the scene drops a quad whose clipped bounds are
empty (crates/gpui/src/scene.rs:87), which is why a zero-length fill is not recorded.

The drag needs no GPUI drag API. AppKit keeps sending `mouseDragged:` to the view that
took the press while the button is held, even outside the window; GPUI converts it to a
`MouseMoveEvent` with `pressed_button` set and window coordinates that may lie outside
the window (crates/gpui_macos/src/events.rs:298). `Window::dispatch_mouse_event`
calls every registered mouse listener regardless of hit testing
(crates/gpui/src/window.rs:6215), so the surface element's move listener sees the
whole drag and clamps it to the track. The up listener drains `slide_end` and delivers
it before any press the same release completes
(crates/tansy-gpui/src/retained/element.rs:256). Headless tests cover the event path
through `simulate_mouse_*` (crates/gpui/src/app/test_context.rs:935); real pointer
capture outside the window on macOS was not exercised.

## Slider keys and accessibility

Keys reach a focused slider through the surface's ordinary key listener. After
`Renderer::key` has queued `key_down`, `dispatch_key` calls `Renderer::slider_key`
(crates/tansy-gpui/src/application.rs), so JS sees the key before the value change it
caused. GPUI names the keys `right`, `left`, `up`, `down`, `pageup`, `pagedown`,
`home` and `end` (crates/gpui_macos/src/events.rs:382), and it reports no Function
modifier for them (crates/gpui_macos/src/events.rs:361). A key held with Control,
Option, Command or Function is left alone; Shift is ignored.

`Window::on_a11y_action` hands every listener the request's `Option<&ActionData>`
(crates/gpui/src/window.rs:7314; crates/gpui/src/window.rs:7332). The paint closure
decodes it with `AccessibilityAction::request`, and `SetValue` acts only on
`ActionData::NumericValue`. accesskit_macos 0.26.3 sends a number as `NumericValue`
and a string as `Value` (src/node.rs:556). It offers `AXIncrement`, `AXDecrement` and
a settable value only when the node advertises the matching action (src/node.rs:1216;
src/node.rs:1238), and it reads `AXValue` from `numeric_value` when the node has no
string value (src/node.rs:335). A slider never advertises Click. accesskit_macos then
sends no `AXPress` for it (src/node.rs:668), so GPUI's synthetic mouse down and up
fallback for an unhandled Click (crates/gpui/src/window.rs:7350) cannot jump the value.

The value changes without a commit or a relayout, so neither the a11y dirty flag nor
the snapshot cache key notices it. `Renderer::a11y_values_changed` marks the cached
values stale. On the next quiet frame `SharedSnapshot::build` rewrites only the
`numeric_value` of each published slider (`Snapshot::sliders`), in place through
`Rc::make_mut`, so a drag frame does not rebuild the snapshot. A changed frame
rebuilds from the tree as before. A focused slider inside an unrealized list row is
published by `lists.rs` with its role but without numeric values or adjust actions.
Real VoiceOver adjustment has not been exercised; the headless tests call the
listener body.

## Native sticky boundary queries (SEC-4)

`retained/list_sticky.rs` builds `StickyIndex` in O(H) space/time from validated
v23 `ListMetadata`, reusing `list_logical::LogicalRow`. Sorted header boundaries
(including nonsticky headers) and sticky item markers form one interval index;
decorations form no boundaries. `active` selects the predecessor only if sticky,
while `next_boundary` selects the strict successor, including hidden boundaries.
Every query and per-marker `set_drawable` update is O(log H). `drawable_active`
checks exactly one governing marker: collapsed/zero-extent boundaries terminate
previous intervals without drawing or searching backward through hidden sections.
Unknown/unmounted markers default to drawable for later placeholder realization.
On metadata replacement, rebuild and replay known collapse/zero-extent states;
restore drawable state when a marker becomes positive and uncollapsed.

`non_item_rank` counts all headers/decorations before a logical row; `item_rank`
returns a distinct `ItemRank`, counting sticky items as items. These are declared
ranks including hidden rows; visible accessibility ranks still require collapse
summaries in the accessibility stage. The pure `sticky_origin` function computes
`min(max(start - offset, 0), next_start - offset - extent)` in f64, with no successor
represented by positive infinity. S5 must supply geometry, synchronize drawable
state, realize the active row/placeholder, and invalidate placement on metadata,
marker or extent changes. This module alone changes no layout, paint, input,
focus or accessibility behavior.

## Fixed sticky realization and placement (SEC-5)

Fixed lists retain one boxed `StickyState` on `RowIndex`, outside the 200-byte
`NodeState`. It holds the shared immutable metadata identity, sparse `StickyIndex`,
and one optional `StickyPlacement`, exposed by `RowIndex::sticky_placement`.
Metadata replacement builds O(H); mounted-order rebuilds move this state, including
when the previous index lives in an anchor snapshot. Historical geometry clones
omit sticky caches, so anchor materialization cannot copy the O(H) table. The
anchor snapshot variant is boxed to keep its enum compact. Reservoir-only commits and
quiet frames do not rebuild it. Selection refreshes the governing marker's drawable
bit from current native collapse/extent state in O(log H), without replaying or
scanning the table; other markers' cached drawable bits are not read until refreshed.
Hidden/zero-extent governing markers yield no placement and never fall back.

Each fixed layout selects the logical row at the leading padding edge and seeks
the governing marker and its strict successor. Fixed prefixes supply natural and
successor starts even for unmounted rows. The additional sticky work costs
O(log H + log N) per pass (the logical backend uses its existing chunk seeks).
`StickyPlacement` stores the logical row, optional mounted node, f64 translated
origin, clipped occupied rectangle and mounted-and-laid-out readiness. Geometry is
in logical points relative to the leading padding edge; x/y are physical axes.
Horizontal lists pin at the left edge. Main-axis subtraction precedes narrowing;
no successor means no push-up, including while trailing padding scrolls past all
row ends. The occupied rectangle clips to the list padding box, including the padding
through which a pushed header can pass before reaching the border; mounted-row
cross margins constrain its occupied cross extent. Coordinates can be negative
inside leading padding. An unmounted active row has geometry but is unready;
no old section's identity is substituted.

The active mounted header is admitted outside its ordinary fixed window and stays
realized while governing. Focus destination, header, viewport/leading anchor and
overscan share the existing per-list 512 admissions. Viewport and overscan gathering
are each bounded to 512 candidates, deduplicated before admission. Fixed row layout
uses declared extents and consumes no intrinsic computations, preserving the shared
32-token surface budget for measured lists. Ordinary tree order and natural Taffy
row placements are retained. Nonmetadata lists keep their previous realization path.
The fixed placement memo includes metadata identity, active logical marker and extent,
index revision, geometry and focus, and is dropped by row work on that list (see
LBP-4 below). Quiet later phases skip;
metadata, interval, collapse, extent and row readiness changes invalidate reuse.

This stage deliberately publishes state only. Paint, hit testing, focus/reveal and
accessibility still use existing natural row geometry. The off-window header is not
yet drawn at its translated origin, and an unmounted pin draws no new placeholder
quad. S7 must consume this placement once, share its transform/clip with input, and
avoid ordinary-row duplication. Measured lists use the same placement contract as
specified below. No per-frame JS, wire change, GPUI API addition or per-node field
is introduced.

## Measured sticky realization and placement (SEC-6)

Mounted and windowed estimated-extent lists publish the same `StickyPlacement`
fields and coordinate system as fixed lists. Selection uses the existing measured
seek at the leading padding edge and sparse predecessor/successor queries. Header
extent, natural start and successor start come from the measured/estimated prefix;
an unmounted windowed header keeps its remembered extent until the existing memory
caps evict it, then uses the estimate. An unmounted successor still pushes the header.
Hidden and measured-zero governing headers terminate their intervals without fallback.
The additional selection work is O(log H) plus existing prefix/seek work, with no
metadata or logical-row scan. Tests exercise 1M logical rows and 10k section markers
with deterministic boundary-comparison and chunk-work bounds per selection.

A mounted active header enters candidate admission outside the ordinary window.
Deduplication precedes the 512-row cap. Surfaces with estimated-list metadata use
five shared measurement phases: focus, sticky header, natural leading anchor,
viewport, overscan. Surfaces without such metadata retain their four phases. Every
phase shares the existing 32 intrinsic computations per surface frame; a header
gets no extra token. The candidate cache includes the phase policy so adding or
removing metadata on another list cannot reuse a differently phased cached order.
A measured pin is ready only when its ordinary row measurement and layout are valid
and it belongs to the published ready set. Otherwise its placement is unready.
Unmounted headers do not request measurement continuations.

Measurement correction uses the existing natural leading-row anchor, never the
pinned screen origin. A taller header can cover more content while the natural
leading item stays at the same screen position. The current header's first intrinsic
measurement can correct its estimate and the offset once; the same signature then
reuses its measurement. Regression tests count header computations and pending
continuations. Remembered geometry survives reservoir removal, with the ordinary
per-list and per-surface remembered-extent caps unchanged.

Window keys and placement memos include metadata identity, active marker/occupied
extent, mounted-index revision, geometry, offset and focus; row work drops them.
Index revision also invalidates on an extent change that clipping could hide from
the occupied rectangle. Windowed measured placement now shares quiet-phase memo
skips; surface-cap eviction drops the evicted list's entry because logical prefixes
can change independently of the mounted index. Readiness is refreshed after normal
placement and is not written into natural Taffy geometry.

S7 must consume this state once for both ready subtrees and unready placeholders,
including remembered/estimated unmounted pins and headers larger than the viewport.
Keep its fields and logical padding-relative coordinate interpretation unchanged.
S8 must preserve the natural anchor contract, then apply explicit focus reveal;
header growth alone does not move an item to the bottom of the overlay. Paint,
hit testing, focus/reveal and accessibility presentation remain integration work in
their respective stages. No new GPUI, Taffy or JS API is used here.

## Per-list placement invalidation (LBP-4)

`PlacementMemo` no longer keeps a surface-wide epoch. Invalidation drops memo
entries instead, and only the entries that could have read the changed state. A
placement of list L reads only L's rows (slots, Taffy dirtiness, forced bounds),
L's children and admission, and L's remembered extents when L is windowed. The tree
is immutable during a `layout_list_set` pass, and `convert_styles` runs before the
pass, so inside a pass that state changes only through these events:

- Realizing, laying out or releasing a row of L, or running L's placement, drops L's
  entry and the entry of every list that encloses L. A realization stops at nested
  lists and every row is its own Taffy root, so no other list's rows change. The
  enclosing lists are dropped because L's rows sit inside one of their rows. Each
  list's nearest enclosing list is cached per pass, so this costs O(1) per enclosing
  list.
- Releasing a row also drops the entry of every list nested in it, because the
  release retires those lists and their rows.
- Surface-cap eviction from L drops L's entry only, since no other placement reads
  L's remembered extents.
- Outside a pass (commit-time releases), row work drops every entry. Those releases
  may run after a moved row's former parent is retired, so no parent chain is read
  there. Entries stay readable after a pass ends and the next pass clears them.

Sibling lists therefore skip each other's later phases. All three placement-memo
skip paths (mounted measured, windowed measured and fixed sticky) replay placement
in test builds and assert that children, forced row bounds, admission, pending
measurement and sticky placement remain unchanged. The replay restores the memo,
its enclosing-list cache and work counters, so verification does not change later
skips or reported work. This verification is compiled only under `cfg(test)`; release
builds return immediately on a memo hit.

**Release A/B (base d316eac, 4 alternating rounds, high machine load).**
`two_windowed_lists` at 10k rows went from 0.100 to 0.072 ms for `mount_frame`
(4/4 rounds), from 0.102 to 0.081 ms for `fling_frame` and from 0.083 to 0.049 ms
for `continuation_frame`; 100k and 1M rows match. Single-list windowed and mounted
measured shapes are level: in the quietest round `list_windowed_measured`
`mount_frame` was 0.082/0.082 ms, and the fixed control shapes, which never reach
the memo, move with them by the same few percent in every round. All `counters` and
`wcounters` rows are identical to base.

## Fixed sticky painting and input (SEC-7)

`retained/paint.rs` queues a list-local `Visit::Sticky` after ordinary rows and
before deferred scroll indicators and the list border. The ordinary child walk
skips that placement's node, including when its natural row is visible. The
sticky visit bypasses ordinary row culling and enters the same subtree once at
an absolute translated origin. Natural Taffy geometry is unchanged; main-axis
placement is taken directly from the viewport-relative f64 origin before
narrowing, avoiding cancellation against a distant natural row coordinate.
The occupied rectangle is intersected with the list and ancestor clips. Cross
margins, padding, outer scrolling and backing scale are applied once. Missing
or unready headers draw only the list background in that rectangle.

`HitIndex::occlude_sticky` shares the pointer occlusion used by modal `occlude`,
without raising the modal wheel floor. The list's scroll region is repeated over
the occupied rectangle above ordinary-row scrollers, with the original outer
link. Header descendant scrollers and pointer regions follow it. Thus a handlerless
or transparent header still blocks row presses/hover, wheel reaches its list and
outer chain, and a row pressed before scrolling under the header cannot complete
there. The existing bounded rehover recording handles a stationary pointer.
Modal occlusion retains its existing wheel floor and stays above list overlays.

The translated traversal stamps `Painted` bounds and records paragraph, image,
focus-ring and input geometry through their existing paths. A header TextInput's
paint, pointer mapping, caret and IME bounds therefore read one translated input
frame, with no new per-node storage. Tests live in `src/tests/sticky_paint.rs`,
registered from the paint module to keep this stage inside its owned paths.

S8 must use the presented bounds for header focus/reveal and reserve sticky
occupancy for ordinary-row reveals; gap-aware Tab order remains its responsibility.
S12 must publish one header identity with these transformed bounds and clipping;
this stage creates no accessibility node or duplicate identity and does not change
the separate accessibility geometry traversal. Measured lists (SEC-6) publish the
same placement and take the same overlay path, with no measured-specific paint or
hit code (SEC-7M). Their tests cover mounted and windowed lists on both axes: one
paint at the pinned origin while the natural row is visible, push-up by a measured
successor, inert placeholders sized by the estimate or remembered extent, a corrected
extent painted in the commit's frame, header hits, wheel and press identity, and an
unchanged scene without sticky metadata. Do not ship the sticky public API until
focus/reveal and accessibility integration are complete.

Sticky paint keeps the ordinary traversal context unchanged: a dedicated pinned
visit interprets its parent origin as absolute for that header alone, and neither
state is inherited by descendants. Non-list clipping nodes bypass the
sticky-placement map lookup.

Sticky paint adds no work to the visit every node pays (SEC-7R2). The sticky visit,
the placement lookup and the header's removal from its list's queue are cold,
out-of-line functions; the shared child queue (`push_children`) is the base code
with no per-child check. Instead, the list path removes the header's ordinary
enter from the rows it just queued, O(rows queued) once per sticky list per frame.
The per-node body (`record_node`) has exactly one call site, in the loop, so it
and its single-caller helpers (native leaves, decorations, paragraphs, inputs)
inline there; a pinned enter differs only by one flag on that inlined path. Do
not give that body a second caller, for example a const-generic pinned copy:
measured release frames then lose that inlining and every node pays for calls
(+30-70% on `5000 siblings` frames). Forcing `#[inline(always)]` on the helpers
instead was still +6-24% on the same rows.

## Section accessibility publication (SEC-12)

Section metadata changes accessibility membership, independently of layout rank:
only item rows carry `position_in_set`, and the list's `size_of_set` counts visible
items. For a logical prefix, visible item count is its visible layout count minus
metadata non-item count plus collapsed non-item count. `StickyIndex` stores a Fenwick
summary over metadata markers; mounted visibility changes update one marker in
O(log H). Metadata generations initialize this summary from native indexed visibility.
Existing rebuild/rebind walks replay visibility without an additional row scan.
Accessibility-hidden items retain membership; display-hidden mounted items do not.
Unmounted visibility remains visible by default.

Publication merges the current pin with viewport rows, neighbours and focus, deduplicates
it, and keeps logical order. The same header identity and its descendants use translated
geometry clipped to the occupied rectangle and ancestor viewports. Its absolute main
origin is list border-box origin + leading border/padding + `StickyPlacement.origin`;
the cross origin remains the natural row origin. Occupancy is leading padding origin
plus `occupied`, intersected with ancestor clips. Large main-axis prefixes are never
subtracted after narrowing to f32. Natural layout is unchanged.

Unmounted headers publish childless, busy, unnamed Heading nodes with only
ScrollIntoView. A mounted header without a declared label is named by its content
summary (`lists::Scope::Content`: text and labelled non-controls, nested controls
skipped), because the AccessKit consumer names only buttons, checkboxes, links, menu
items and radio buttons from descendants and macOS `AXTitle` reads that name. The
pinned, natural and unlaid paths share `derived_name`; names are cached per
`Tree::revision`, so scroll, focus and hover frames cost one lookup per published
heading and a batch costs at most 512 nodes and 4096 bytes per published heading.
Item placeholders remain busy ListItems with item ranks. Unmounted decorations are omitted; mounted decorations require meaningful semantics and never
receive an item position. ScrollIntoView validates live core/binding identities and
reveals a pinned header's displayed occupied box through outer scrollers, excluding
its owning list, so the request does not jump back to its natural row.

Headless tests cover item membership, hidden markers/items, both axes and extent modes,
windowed and mounted pins with descendants, far focus, plain-list tree equality and
bounded publication for one million rows / ten thousand sections. S14 must compare
live Swift AX-tool frames/order/uniqueness/actions against the painted SEC-7 header,
and test VoiceOver navigation and announcements. macOS VoiceOver counts published
children rather than honoring logical set-size fields; neither complete spoken logical
counts nor announcements on every wheel scroll are guaranteed.

## Sticky-aware Tab and focus reveal (SEC-8)

**Gap-aware Tab.** `traversal_at_edge` (`list.rs`) intercepted only traversal out of
a windowed list's mounted edges. A distant header pin (or focus pin) leaves a logical
gap between two mounted siblings, and Tab from the pin jumped over it to the
reservoir. While focus is inside the list, a step from mounted row `i` into another
mounted row `j` of the same list now waits when `|j - i| > 1`
(`traversal_gap`). The wait targets `i + 1` (Tab) or `i - 1` (Shift+Tab) through
the existing `PendingTraversal`. The request, placeholder reveal, consumed repeat
Tabs, key-up routing and cancellation rules are unchanged. Mounted children are
in logical order, so every row strictly between them is unmounted. The check costs
one ancestor walk from `following` to its row and two binding lookups, only when a
step crosses rows. When the destination row mounts without a focusable node, the
continuation can wait again at the next gap or edge. Headers stay unfocusable;
their descendants use normal focusability. There is one tree node per header, so
each header is visited once, in logical order. No overlay node enters focus order.
As with the edge rule, entering a windowed list from outside does not wait.
Nested lists (SEC-8N): a step that leaves an inner list at its real edge (no
logical row beyond its mounted run in that direction) defers to the enclosing
lists, so an outer gap or mounted edge still waits; the innermost list with a row
to wait on wins.
`docs/protocol.md` "Tab at the mounted edge" describes only edges; it needs one
sentence for gaps (shared file, not edited here).

**Sticky-aware reveal.** All four reveal decisions call `Renderer::sticky_reveal`:
`reveal_list_row`, `reveal_traversal`, `reveal_placeholder`, and
`reveal_rect` through `list_reveal` for each list ancestor. A list without row
metadata keeps the natural rule bit for bit; `reveal_rect` does not call it at all.
Otherwise, for a target span `[a, b)` of logical row `r`, in row-prefix
coordinates, at offset `s` with viewport `V` and leading padding `p`:

- `placement(s)` is `sticky_placement` evaluated at the candidate offset `s`. It is
  the same function and clip that SEC-5 and SEC-6 publish.
- `usable(s) = s + p + lead + len` when `placement(s)` names a row other than `r`
  with clipped main-axis occupancy `len > 0` starting at `lead` (relative to the
  leading padding edge). Otherwise `usable(s) = s`.
- If the header pinned at the current offset is `r` itself and occupies a positive
  length, the result is `Pinned`. The offset stays (no scroll back to the header's
  natural start). `reveal_rect` replaces the natural main-axis position with the
  translated one, `s + p + origin`, for outer scroll containers.
- If `a >= usable(s)` and `b <= s + V`, the target is in view and the offset stays.
- Leading alignment: let `h = active(r)`, the target's section marker. If `h == r`,
  the offset is `start(h) - p`, where the header's natural position equals its
  pinned one. Otherwise it is `a - p - extent(h)`, accepted only when
  `p + extent(h) < V` and `placement` at that offset names `h`. That offset puts the
  leading edge at `a - extent(h)`, inside `h`'s section. The next boundary starts
  after `a`, so `h` pins at origin 0 and the formula is exact (piecewise linear in
  the header extent and next-boundary prefix). A hidden, zero-extent or
  viewport-filling header, or no marker, falls back to the natural `a`.
- If `a < usable(s)`, the target is above or covered: use the leading alignment.
  Otherwise the target ends past the viewport. Try `t = b - V`, re-evaluating the
  header that applies at `t`. Accept `t` when `a >= usable(t)`, else use the leading
  alignment (a long row aligns its leading edge to the usable edge).

At most three `sticky_placement` evaluations run per reveal decision, each
O(log H + log N). There is no walk across headers, and scroll clamping applies
afterwards as before. Reveal decisions run only while a reveal or traversal is
pending, so quiet frames do no extra work. `sticky_placement` refreshes the
governing marker's drawable bit, the same idempotent update `update_sticky` makes.
`sticky_reveal` first runs the metadata identity synchronization that
`update_sticky` repeats, so a reveal in the frame after a table replacement never
reads the old table.

If a header fills the viewport, focus is kept and the target's leading edge aligns
naturally to the viewport start, under the header. Nothing claims the target is
visible. A target inside a pinned header that is pushed partly off screen keeps the
offset too. Anchoring is unchanged: restore runs before `reveal_list_row` in
`layout_list`, so an explicit focus reveal wins. Anchors never use the pinned
origin.

**Pinned-header bounds.** The translated main-axis start of a pinned header,
relative to the list's inner border edge, is `p + origin` logical points (`origin`
from `StickyPlacement`). Its cross axis keeps the natural row position. This matches
`record_sticky` in `paint.rs` (`leading = parent + border + padding`, absolute
main-axis start `leading + origin * scale`) and the accessibility bounds of SEC-12.
Focus-ring painting and caret/IME bounds of a focused descendant inside the pinned
header come from the paint path, not from the reveal.

## Sticky section release probes (SEC-13b)

`render_timing --sticky-only` extends List C with 10k/100k/1M logical rows and
100/1k/10k headers, fixed/measured extents, scales 1/2, horizontal 10k controls,
empty/hidden/zero/tall headers, flings, section edits, measurement corrections,
stalled replies, nested placeholders and isolated accessibility publication.
Four alternating metadata-free/sticky rounds assert logarithmic selection work,
32 intrinsic computations, 512 admissions/realizations, three reservoir runs,
nonrepeated requests and exactly one newest-range answer after a stall. On the
SEC-12 base (`a5beac0`), 1M-row vertical scale-1 quiet frames were 0.0267–0.0269 ms
fixed versus 0.0174–0.0175 ms controls (1.53–1.55×), and 0.0445–0.0457 ms measured
versus 0.0384–0.0387 ms (1.16–1.18×). The 10% warm-frame overhead target is missed.
Across the matrix, maxima were 60 comparisons per selection, 81 realized/admitted
rows, 32 intrinsic computations and two mounted runs. These are headless CPU
frames with test-support counters, excluding GPU presentation and real glyph
rasterization; accessibility measures modeled publication, excluding the adapter.
SEC-13e adds `--sticky-focus-only`: four alternating metadata-free/sticky rounds
at the same row/section sizes, fixed/measured and horizontal at 10k (scale 1).
Production key dispatch covers adjacent Tab, both gap directions, three consumed
repeat Tabs per wait and a separate mounting/landing frame; each wait posts once.
Native accessibility Focus requests cover a row under the header, a section
boundary and a pinned-header descendant without scrolling. At 1M, round 3,
adjacent key median/p95 was 0.015250/0.015542 ms fixed versus
0.012062/0.012375 ms control, and 0.039896/0.040250 ms measured versus
0.025875/0.042500 ms control. Thirty of 32 adjacent-key median pairs exceed 1.10×.
Whole reveal-frame selection maxima are 5 fixed and 23 measured, including layout
and ordinary sticky updates. SEC-13f separately scopes placement counts to each
`sticky_reveal` decision and gates every decision at three evaluations, including
covered, boundary, pinned-header, measured and both Tab-gap paths. It also times
production accessibility ScrollIntoView for an unmounted item, paired with a
metadata-free control: a drawn frame, one nonrepeated range request containing the
target, unchanged focus and placement below the painted pinned header are gated.
All four rounds reached a per-decision maximum of three for sticky focus/Tab
and two for AT placeholders (zero for metadata-free controls). At 1M, round 3,
placeholder median/p95 was 0.006729/0.007500 ms fixed versus
0.005625/0.007166 ms control, and 0.015500/0.015792 ms measured versus
0.011584/0.011833 ms control. Thirty-one of 32 placeholder median pairs exceed
1.10×. Accepted (17th manager): the absolute cost is at most about 4 µs on a rare,
user-initiated accessibility action, not a per-frame or per-key path.
Publication and platform delivery remain outside the timed listener/frame interval.
Live desktop/VoiceOver acceptance awaits SEC-14.

SEC-13d removes the duplicate viewport gather and full-row deduplication/sort for
fixed windows that fit the admission cap, resolves a marker and successor together,
and reuses the per-pass placement memo for selection and settled sticky measurement
phases. Test builds replay skipped work and compare native state. Selection now
uses two binary searches, bounded by `2*ceil(log2(H+1))+2`; the old `+32` accommodated
two additional searches for drawable refresh and successor lookup at benchmark sizes.
`--sticky-extra-row` adds a metadata-free absolute row with the same one-node colored
subtree, isolating extra drawing from bookkeeping. It covers ordinary vertical
fixed/measured shapes at scale 1; measured controls keep the initial 35pt height
while later headers vary 35–61pt with the same quad count. Release A/B results are
recorded in the SEC-13d report. A quiet 1M/scale-1 A/B round measured fixed
quiet/boundary frames at 0.0189/0.0188 ms versus 0.0181/0.0180 ms extra-row
controls (1.049/1.043×); measured frames were 0.0270/0.0297 ms versus
0.0399/0.0425 ms (0.677/0.697×). Settled-phase reuse saves measured work that the
metadata-free control still performs, so those ratios describe net frame cost.
Four steady rounds met the 10% target for every ordinary extra-row pair; a disturbed
round and its misses remain in the report. These remain CPU frame probes, not GPU
or desktop acceptance measurements.

## Popover layout and placement (MENU-S2)

Popover Views remain direct root children and paint among the root's layers in
mount order. They use content-sized absolute Taffy layout with auto insets, zero
margins and neutral flex-item fields. Their declared size and min/max apply;
maximum dimensions are capped to the window. Top/bottom `match_width` raises the
minimum width from the anchor's latest painted width. A width change schedules
one native continuation frame to update layout, including changes painted after
layout in the current frame.

Anchor validity is refreshed after structural, hidden or layer changes, once per
popover with at most 256 parent steps. Missing, detached, foreign-root, root,
hidden and self/subtree anchors are invalid. Each new/valid-to-invalid transition
posts one `request_close`; invalid popovers and their descendants do not paint or
record hits. A valid node that has never painted supplies no placement and skips
that frame. Point anchors are always valid.

Placement mirrors the arithmetic in GPUI at the pin's
`elements/anchored.rs:186-285`: compare overflow on the preferred side's axis,
flip only for strict improvement, then snap right/bottom followed by left/top.
Oversize boxes align to the window's top/left. Translation rounds to device
pixels. A dedicated layer visit enters the existing pinned-subtree path, so
painted bounds, input geometry and descendant hits share the translation.
Node anchors read their latest `Painted` border box, including earlier content
in the current frame; anchors in later layers can lag one frame.

Popover-only state is held in a surface map. Root layer queue partitioning and
placement are cold helpers used only when popovers exist. The per-node record
body has one call site; `Context`, `Visit` and `NodeState` remain 28, 40 and 200
bytes. `render_timing --popover-only` reports quiet 5k/20k sibling frames, a
20-item popover over a 10k logical-row windowed List, and a 1,000-anchor structural
whole-frame probe (including apply/layout/paint, not isolated validation).
`TANSY_POPOVER_CONTROL=1` omits the menu for the windowed baseline.

This stage leaves modal blocking, focus scope and accessibility publication
unchanged. MENU-S3 will generalise blocking and dismissal; MENU-S4 owns focus
and keyboard, and MENU-S7 owns accessible popover geometry/publication.

## Enter auto-repeat (ENTER-REPEAT)

A focused pressable node activates on a non-repeat Enter key-down. Holding Enter
still delivers repeat `key_down` events to JS, but posts no additional `press`;
releasing and pressing Enter again activates again. TextInput submit behavior is
unchanged: repeated Enter key-downs can still submit.

## Popover blocking and light dismissal (MENU-S3)

The topmost blocking layer is the last shown open modal or valid popover in root
layer paint order. Invalid popovers are skipped. The same identity scopes native
focus eligibility, Escape routing and accessibility background omission. MENU-S4
adds menu-specific initial focus/navigation; MENU-S7 adds popover roles and placed
accessibility geometry.

Only the topmost popover records a full-window dismiss occluder and a placed-box
occluder before its descendants. The full-window region also raises the wheel
floor, blocking ScrollViews and Lists below. A valid never-painted anchor still
records this window region, even though its box cannot yet be placed. Outside
hover clears the background hover chain and uses the arrow cursor. Dismiss and
box tags fit in existing region padding; `Region` remains 56 bytes.

Any mouse button down on the dismiss region queues one `request_close` before
composition, focus, caret, slider or pressed-state handling. The press is consumed,
so its release cannot activate the trigger or background. Padding consumes input
without closing. Non-left presses elsewhere retain their previous ignored behavior.
No context-menu events are added here. Escape targets only the topmost blocking
layer; an active-to-inactive window transition requests close only when that layer
is a popover. Repeated inactive notifications do not request another close.

## Tooltip accessibility (TIP-T4)

A declared `accessibility.tooltip` reaches assistive technology on the node that
declares it. `describe` in `retained/a11y.rs` applies the accname `title`
fallback. A node is named by its tooltip when it has no declared label, is not
Label-role and has no content. Content means a paragraph's text, an unrealized
row's subtree summary, the derived name of a Switch or Heading, or for any other
realized node a non-empty content-only summary (`lists::Scope::Content`, the
unlabelled-header rules: at most 512 nodes and 4096 bytes, nested controls
skipped). A TextInput's live value is not content. Every other node gets the
tooltip as its description, unless a hint is declared, which wins. A named node
never repeats the tooltip as its description. A Text keeps its visible text as
its value and gets the tooltip as its description. A button with text content
still publishes no name of its own; the consumer names it from its children, and
the tooltip is its description. Without a declared role, a View with a tooltip
publishes as a Group and an Image with one as an Image, as with a label.

AccessKit's `tooltip` property is not set, and no Tooltip-role node is
published. Accessibility-hidden nodes publish nothing, so they publish no
tooltip either. At the pins, macOS reads the consumer's name as `AXTitle`
(accesskit_macos 0.26.3 `node.rs:306-313` and `509-516`; the adapter
implements no `accessibilityLabel`, so the name is never `AXDescription`) and
the description as `AXHelp` (`node.rs:315-317` and `518-524`). The consumer's
`label()` is the node's own label, or for Button, CheckBox, DefaultButton, Link,
the menu-item roles and RadioButton the labels of its Label and Image children
(accesskit_consumer 0.38.0 `node.rs:693-725` and `731-777`). The adapter never
reads AccessKit's `tooltip` property.

The content test runs only for published, unlabelled, non-Label nodes with a
tooltip and no text of their own. The renderer cache keeps its result for each
tree revision, in the map that heading names already use (`ContentNames`), so
scroll, focus and hover frames do not walk the subtree again. A tooltip-only
change still takes the renderer's accessibility-only fast path
(`retained/mod.rs` `accessibility_only`; T2 changes that for hover interest).
`Renderer::apply` marks the snapshot dirty for every live change, so the next
active frame rebuilds it. TIP-T4 changed nothing in `mod.rs`.
`a_tooltip_only_patch_rebuilds_the_cached_snapshot` covers this through the
production surface.

## Combobox and declared value publication (PICK-P3a)

`accessibility.value.text` publishes as AccessKit's string value independently of
its label. Label-role nodes keep their text/label value; TextInput and Slider keep
their live values even when a declaration changes their role. Realized nodes and
list nodes without layout share this policy in `describe`. A combobox publishes
`Role::ComboBox`, its declared label and value, and Click when pressable. Children
follow the ordinary hidden-subtree rules: hiding the trigger content leaves the
combobox childless, without hiding content on behalf of the app. Nested comboboxes
are controls for content-only summaries, so their labels and text do not enter an
outer heading's name.

Verified against the pinned registry source, accesskit_macos 0.26.3:
`src/node.rs:102` maps ComboBox to `NSAccessibilityPopUpButtonRole`;
`src/node.rs:332-333` returns the consumer's string value after toggled/Tab state
and before numeric value; `src/node.rs:536-553` serves `accessibilityValue`, with
`Value::String` converted to `NSString` at line 548. Thus an ordinary combobox with
value "Medium" exposes `AXValue = "Medium"`. The adapter gives toggled state
precedence if an app also declares it. This is source verification, not a live
VoiceOver speech or AppKit attribute probe; those remain PICK-P6 work.

Consumer tests cover the combobox's name/value/actions, hidden and visible content,
absent values, native-value precedence and nested-control heading summaries.
`a_value_only_patch_rebuilds_only_the_cached_snapshot` applies patches through the
production surface, checks zero derived work and no dirty layout or generation
change, and checks a fresh snapshot and subsequent cache reuse. A commit still
requests a GPUI frame, as label changes do; it does not restyle or invalidate the
retained layout or paint data.

## Popover focus and menu navigation (MENU-S4)

The surface records Pointer on primary/secondary press-down (including consumed
popover presses), and Keyboard on every key-down. A newly topmost menu uses that
modality: keyboard opens focus the first focusable descendant with focus-visible;
pointer opens focus the focusable layer without focus-visible. Tab popovers keep
modal initialization and wrapping. Both modes reuse the blocking scope's return
chain, including menus opened above dialogs.

Menu Up/Down traverse native tree links in pre-order, skip hidden subtrees and
unfocusable items, wrap without selecting the layer, and request the same scroll
ancestor reveal as Tab. From the layer, Down selects first and Up selects last.
Home/End select the extremes; repeats navigate. Tab and Shift+Tab retain key event
routing without traversal; Left/Right have no menu default. Enter's repeat guard
and Space's release activation remain unchanged. The MENU-S5 hook precedes
activation for future type-ahead.

Only real MouseMove dispatch calls menu pointer focus. The placed layer box gates
it; the innermost eligible hit ancestor becomes focus-visible, padding falls back
to the focusable layer, and leaving keeps focus. Post-layout re-hover only changes
hover, so scrolling or keyboard navigation beneath a resting pointer cannot
reselect its item. Existing focus changes emit at most one blur/focus pair.
No GPUI focus API or JS round trip is used for item navigation. Hot paint record
sizes remain unchanged. `render_timing --menu-keys-only` measures production native
Up/Down dispatch with 1,000 items inside a ScrollView, excluding the resulting
reveal/layout/paint frame; it discards 200 warm-up keys and keeps 1,000 samples.

## Menu type-ahead (MENU-S5)

The native key path searches only the topmost `navigation: "menu"` popover,
before activation. Printable single-character names (including Unicode), plus
GPUI's named `space`, append to that popover's lowercase prefix. Control, Alt,
platform and function modifiers bypass type-ahead; Shift and repeats participate.
Space activates when the prefix is empty or expired (a gap greater than one
second); at exactly one second it still extends the prefix. Key-down/up events retain their
normal routing, and a consumed Space starts no pressed state or release press.

Each popover retains its prefix and previous type-ahead timestamp across commits;
removing it drops both. The renderer captures `BackgroundExecutor` during commit
and reads `now()` on each type-ahead key. A gap strictly greater than one second
restarts the prefix. There is no task or timer, and tests advance the fake executor
clock directly. Navigation, focus-visible and scroll reveal need no JS response.

A forward tree-link scan begins after the focused item, wraps once, skips hidden
subtrees and unfocusable items, and keeps focus when there is no match. Names reuse
the list-row policy: declared accessibility label first, otherwise the existing
512-node/4096-byte subtree summary. Comparisons stream Unicode lowercase scalars
without allocating a folded name. Subtree prefix matching shares the summary
writer, stops at the first mismatch or completed prefix, and reuses traversal
storage across candidates rather than allocating a summary String per candidate.
The prefix is capped at three times the name
byte budget (the maximum Unicode lowercase expansion); overflow cannot match and
stays unmatched until expiry. Subtree summary stack expansion respects the existing
node budget rather than enqueuing every sibling. No per-key collection scales with
the number of menu items.

The tree-link scan is linear in the menu subtree's nodes. Ordinary sibling items
have disjoint summary subtrees. Nested focusable items can overlap: with N menu
nodes and F candidates, summaries visit at most 512F nodes and emit at most
4096F name bytes before lowercase expansion. Each visited node can enqueue up to
512 children, so a conservative work bound is O(N + 512²F + 4096F), still linear
under the fixed summary caps, rather than an unbounded quadratic walk of nested
subtrees. Pending summary storage is bounded by 512² entries and reused for the
whole key scan.

`render_timing --menu-typeahead-only` dispatches a nonmatching printable key over
1,000 labelled items in a ScrollView, forcing one complete native scan per key.
`--menu-typeahead-text-only` uses 1,000 unlabelled focusable Views, each with one
Text child containing raw text, as emitted by Menu.Item. Both discard 200 warm-ups
and report median/p95 for 1,000 samples, excluding the subsequent layout/paint
frame. MENU-S5R compares both shapes against the MENU-S5 delivery, so both sides
perform type-ahead search.

## Menu initial focus on the checked item (PICK-P3b)

`initial_focus: "checked"` runs inside MENU-S4's initial-focus step in
`settle_modal_focus` (`retained/focus.rs`), which runs when a `"menu"` popover becomes
the topmost blocking layer and no restored return target is eligible. `checked_item`
walks the layer's descendants in pre-order with the same `next` link walk the arrow keys
use, so hidden and closed-layer subtrees are skipped, and returns the first node that
`can_focus` and declares `accessibility.state.checked == true` (any role; `mixed` does
not count; the layer itself is not an item). The walk stops at the first match and
allocates nothing. When it finds an item, that item takes focus for both modalities;
`last_input` still decides focus-visible (visible after a keyboard open, not after a
pointer open) and the step sets `focus.reveal` as before, so the next layout scrolls the
item into view in every scroll ancestor. When it finds none, or the field is `"first"`,
the MENU-S4 rules apply unchanged. `"tab"` popovers never reach this branch. Nothing
waits on JS: the focus, ring and reveal are native, and the queued focus event is only
a notification.

A checked item inside a virtualised List row that JS has not mounted is not found,
because the walk visits mounted nodes only; the menu then opens by the `"first"` rules.

`render_timing --menu-open-only` opens a 1,000-item menu in a ScrollView by keyboard,
with the last item checked, by unhiding the layer; each sample is the commit plus the
one frame Headless draws for it. A same-run row opens the same menu with `"first"`, and
a `focused_item` row records which item each open focused.

## Menu gallery and fresh mount probe (MENU-S9)

Gallery card 18, “Menus”, exercises File/Edit/View dropdowns, disabled choices,
separators, a controlled checkbox/radio group, pointer-anchored View and inline
Text context targets, 64 scrolling commands, a menu above a dialog, and a companion
Picker. Each action updates a visible counter and last-action line (also inside
the dialog). Long-menu rows mount only while open. Triggers accept Up/Down as well
as native Enter/Space activation. This is a row of independent dropdowns; horizontal
menu-bar traversal is not implemented. Placement, focus, reveal and dismissal use
the existing native behavior.

`render_timing --menu-mount-only` creates a fresh headless window per sample and
submits one batch that creates a visible 20-item menu, its ScrollView and each
item's Text/Raw label. Setup, batch construction and submission precede the timer;
`apply_next` includes atomic apply and the first render/layout/paint frame. Each
sample checks that exactly one frame drew and the menu has placed bounds. It drops
20 warm-ups and reports median/p95 from 200 samples; the target is at most 1 ms.
Unlike `--menu-open-only`, it measures creates rather than unhiding retained nodes.
Headless text metrics exclude real font shaping and GPU presentation. The existing
popover, key, type-ahead and checked-open benchmark rows are unchanged.

The menu panel, its text, marks, separators and highlight follow the window's
appearance; see "Picker and Menu follow the appearance (PICKER-DARK)" at the end.

## Controls retain their keys inside menus (MENU-S4b)

`Renderer::key` reports consumption by menu navigation or type-ahead. The
production dispatcher then skips slider and input defaults and stops propagation,
so Up/Down cannot edit the old input or adjust the newly focused slider. Key
events keep their existing targets and ordering. TextInput and Slider focus bypasses
menu type-ahead and Home/End navigation: inputs retain their editing commands,
Space and printable text, and sliders retain Left/Right, Home/End and page keys.
Other menu items, tab popovers and windows without popovers keep their existing
behavior. Production GPUI dispatch tests cover control keys, focus movement and
unchanged text/caret/value on menu navigation; no wire or JS change is involved.

## Picker gallery and CPU probes (PICK-P5)

Gallery card **19 · Pickers** follows Menus in the rightmost column. It contains
Size (Medium selected, Large disabled), a disabled control, an unselected optional
size, 250 country/territory choices (ISO 3166-1 plus Kosovo), a Picker inside a
Modal, and Pickers inside List rows. Each specimen has a named accessibility
trigger and a visible `selected:` line. The production/development gallery heap
tests exercise choosing, cancelling, lazy country-menu mounting and dialog use. The
trigger's face, text, chevrons and placeholder follow the window's appearance; see
"Picker and Menu follow the appearance (PICKER-DARK)" at the end.

Run the new shapes with:

```sh
CARGO_TARGET_DIR=/tmp/tansy-target-pickp5b cargo run --release -p tansy-gpui --features test-support --example render_timing -- --picker-only
CARGO_TARGET_DIR=/tmp/tansy-target-pickp5b cargo test --release -p tansy-js closed_picker_quickjs_rerender_benchmark -- --ignored --nocapture
```

`--picker-only` compares three sets of 50 controls in one binary over five rounds,
rotating which set runs first: closed Picker-shaped comboboxes, Pressable+Text
buttons, and `buttons50_same_content` buttons with exactly the Picker's nodes
(hidden content View, label Text, chevron Text) and no value. Controls occupy the
same 5×10 grid. Each set measures 200 quiet frames and 200 explicitly rebuilt
accessibility snapshots after 20 warm-ups. Snapshot timing includes modeled publication, excludes
its preceding text edit/frame and the platform adapter. Each mount size uses 32
fresh windows after eight warm-ups: one batch, atomic apply and exactly one placed
first frame. Menus contain a ScrollView content wrapper, radio rows, mark columns,
checked-last glyph and title Text/Raw nodes. Fixed 150×200 menu boxes and 20-point
rows keep the native work reproducible; this is a native shape, not an end-to-end
JS opening measurement. Existing benchmark shapes/rows are unchanged.

Release results (P5b, five round medians of one clean run; the two existing-shape
rows are P5's `--menu-open-only`/`--menu-keys-only` runs; milliseconds):

| Shape                                     |      Median range | Worst p95 | Design §6 target                                             |
| ----------------------------------------- | ----------------: | --------: | ------------------------------------------------------------ |
| 50 buttons, quiet                         | 0.013292–0.013417 |  0.013792 | comparison                                                   |
| 50 same-content buttons, quiet            | 0.022375–0.022542 |  0.023250 | comparison                                                   |
| 50 closed Pickers, quiet                  | 0.022167–0.022625 |  0.023041 | **passes** +2% against same content: −1.7…+0.7%              |
| 50 buttons, snapshot + publication        | 0.015083–0.015542 |  0.016000 | comparison                                                   |
| 50 same-content buttons, snapshot + publ. | 0.008875–0.009084 |  0.009375 | comparison                                                   |
| 50 comboboxes, snapshot + publication     | 0.009959–0.010125 |  0.010458 | median passes +5% against buttons; +10–13% over same content |
| Open 20                                   | 0.114479–0.119042 |  0.134000 | passes ≤1 ms                                                 |
| Open 250                                  | 1.209250–1.232020 |  1.366250 | passes ≤8 ms                                                 |
| Open 1,000                                | 4.894125–4.983604 |  5.185500 | observational                                                |
| Existing checked-last open, 1,000 (P5)    | 0.024584–0.025750 |  0.026750 | whole open bounds ≤0.1 ms scan/reveal                        |
| Existing Up/Down, 1,000 (P5)              | 0.002292–0.002458 |  0.003333 | passes ≤0.1 ms                                               |

The checked-last open focuses item 999 in every round; first-focus controls select
item 0. These headless CPU results exclude GPU presentation and real font shaping.
P5's quiet-frame "miss" (+68–71% over plain buttons) was the comparison shape:
against buttons with the same nodes, closed Pickers are level in every round of
two further runs too (−0.6…+0.3% on a slower, loaded run). The extra cost is the
second paragraph and wrapper per control, not the combobox role or value. The
snapshot's steady +10–13% over same-content buttons is the published value text.

The ignored JS probe reuses the existing QuickJS host and `bundle_app` harness,
with production React. A parent press forces a closed Picker render using 1,000
child elements, either one stable array or an equal fresh copy per render (copied
outside the timed region). An embedded `performance.now()` pair surrounds the real
Picker function body; it excludes parent child creation, logging and React
reconciliation. After 20 warm-ups it reports 200 samples, with no timing assertion.

P5 measured 5.2 ms, missing the 2 ms estimate. Phase timing found: React's
`Children.forEach` with the item checks 3.0 ms (0.8 ms of it with an empty
callback), building 1,000 `Menu.Item` elements a closed menu never renders 1.8 ms,
type and selection scans under 0.1 ms. Most of the checks' cost was the
uniqueness `Set`: QuickJS-NG (rquickjs-sys 0.14) hashes number keys from their
float64 bits so that small integers share a few buckets, making integer keys
quadratic (1,000 `Set` inserts 1.9 ms, 10,000 inserts 42–46 ms; string keys 0.10
and 1.0–1.2 ms). Picker now parses its items once per `children` reference
(`useMemo`; a throwing render caches nothing, so bad children still throw on every
render), walks arrays of elements directly and leaves anything else to React's
visitor, keys number values by their string form, and builds menu rows only while
open. Five release runs, medians:

| Closed re-render, 1,000 items |  Before (P5 code) |             After |
| ----------------------------- | ----------------: | ----------------: |
| Stable children               | 5.154583–5.613167 | 0.014917–0.015667 |
| Fresh children (equal copy)   | 5.150584–5.712833 | 0.622583–0.673000 |

Using MENU-S9's production esbuild settings and gzip level 9, adding Picker to a
direct renderer+Menu API export increases gzip from 56,287 to 57,286 bytes:
**999 bytes**, within the 1.2 KB target. P5b's re-render work adds 168 bytes
(57,286→57,454), so Picker now costs **1,167 bytes**, still within the target. The
public barrel increment is only 8 bytes (57,453→57,461), because it already
retains Picker; that number alone does not measure feature cost. Gallery specimen/data code adds 2,172 gzip bytes
(69,751→71,923); P5b adds 184 more (72,107). No runtime dependencies were added.

The unchanged 32 MiB production heap gate passes. Baseline peak was 26,767,536
allocator bytes; the extended card script peaks at 29,073,408 with the country menu
open (4,481,024 bytes below the gate). Development peak grows from 47,836,584 to
53,198,200 under its existing development limit. Both bundles mount through the
runner Session/headless path in one frame without render diagnostics. Desktop,
VoiceOver and real NSPopUpButton parity remain the separate P6 check.

## Menu regression fixes (MENU-FIX)

Pointer movement means a change from the surface's last stored pointer position.
A replay at the same position returns before hit testing, hover recomputation or
menu highlighting. This is the general movement rule, including for future tooltip
handling. A later changed position still follows the menu item under the pointer;
layout re-hover keeps its existing independent path. This covers macOS GPUI's
held-button synthetic MouseMove replay without a timer or JS work.

Up/Down/Home/End consume menu navigation but preserve focus when no descendant is
focusable. Type-ahead searches after focus for a single-character prefix, so a
repeated single-character search cycles matching items. Longer prefixes first test
the focused item: typing "save" over Save / Save as keeps Save selected. A failed
match still preserves focus, and expiry remains strictly greater than one second.
These rules supersede MENU-S4/S5's unconditional search-after-focus wording.

Production key dispatch supplies `Keystroke::key_char` to type-ahead when present,
falling back to `key`; JS key events and activation/control defaults retain `key`.
At the pinned Zed revision `58e29b637c8670770817245e05e08bd9bd19b408`,
`crates/gpui/src/platform/keystroke.rs:22-32` documents the ASCII-equivalent key
versus typed character. `crates/gpui_macos/src/events.rs:464-473` builds `key_char`
with Shift/Option modifiers, and `crates/gpui_macos/src/window.rs:2813-2817`
uses it for text insertion. Thus Shift+1 searches "!", and non-ASCII layouts use
their typed character, without changing the key name sent to JS.

Anchor validation also rejects a node inside a closed modal, immediately at apply,
including while the modal's exit animation can still paint. It uses the same
at-most-256-step ancestor walk as hidden-anchor validation. Invalid popovers draw
and block nothing and post one request_close per new/valid-to-invalid transition;
reopening the modal rearms that transition. This extends MENU-S2's invalid list.

Deterministic regressions cover empty-menu navigation, stationary pointer replay
and subsequent movement, growing prefixes and repeated-character cycling, typed
punctuation/non-ASCII input with unchanged JS key-down/up names, and closed-modal
anchors on mount and close/reopen transitions. Existing MENU-S4b control-key tests
remain unchanged.

## Context-menu input (MENU-S6)

The mouse-down listener in `retained/element.rs` routes a secondary press-down, or a
primary press-down with Control, to `Renderer::context_press` (`retained/context_menu.rs`)
after the MENU-S3 popover consumption and before composition, focus, caret, slider and
pressed-state handling. That keeps the macOS convention: Control-click never presses.
Target resolution is `HitIndex::context_target`, which walks `under()` topmost
first, so it inherits occluder truncation. Regions carry no context-menu flag: it
asks the renderer whether each candidate's node is live and declares `context_menu`
now, which it must ask anyway because regions are a frame old, and passes the rest.
Paragraph regions offer the innermost interested span under the pointer (ranges
built by `paragraph::styled` exactly like press ranges), then the paragraph. Nothing
is marked, so the release completes no press.

`Interest::context_menu` makes `Interest::any` true, so a context-menu-only View gets
a region and occludes hover and the cursor below it, as press interest does.
`Region` (56 bytes), `Context`, `Visit` and `NodeState` (28, 40 and 200) are
unchanged, and `HitIndex::push` still takes only the press flag.

Quiet-frame cost (MENU-S6R). Three S6 changes cost frames that show no context menu;
the last two were each measured by an A/B that toggled only that change:

- A paragraph's context-menu ranges and own id sat inline in `text::Targets`, which
  every paragraph allocates once, growing it from 112 to 176 bytes. Paragraph-heavy
  frames were 8 to 15% slower in some processes and not in others. The ranges now sit
  behind `Option<Box<..>>`, `None` unless the paragraph or a span declares
  `context_menu`, so `Targets` is 120 bytes (`targets_stay_120_bytes`).
  `ParagraphState` caches `press` and `any` beside the `Rc` (in existing padding, still
  192 bytes), so paint reads no `Targets` field.
- The per-region `context_menu` flag cost one store for every region of every frame,
  about 1.5% of a 20k-sibling focus frame. It was redundant with the live check.
- `context_target` walked `under()` through an iterator adaptor. That instantiated a
  new `Vec<RegionIndex>` `IntoIter` fold and changed how the per-frame hover path
  compiled, about 2% of the same frame. It is now a plain loop like `press`.

AccessKit `ShowContextMenu` is advertised and listened for only where `context_menu`
is set. The request runs the shared `actionable` revalidation and posts at the
bottom-left corner of the node's box from the latest painted frame. A culled or
never-painted node has no box, so the request is a no-op. The macOS adapter does not
route this action (Menu design §1), so on macOS it is reachable only through
AccessKit directly.

## Popover accessibility (MENU-S7)

A popover layer publishes implicit `Menu` for `navigation: "menu"` and `Dialog` for
`"tab"` (`semantic_role` in `retained/a11y.rs`); a passive `"none"` popover has no role
of its own and publishes as the ordinary View it is (CB-5). Neither carries the modal flag, which
stays modal-only: a menu is not a dialog, and a `"tab"` popover does not make the
window modal. A declared role wins and the declared label is the name, as on every node.

**Bounds.** One pure helper, `popover::placement` (`retained/popover.rs`), computes where
a popover layer goes: the anchor's latest painted box (or its point), `popover::placed`,
then the translation rounded to whole device pixels. `paint::place_popover` calls it with
the frame's content mask, and `Snapshot::queue_layer` (`retained/a11y/popovers.rs`)
calls it through `Renderer::popover_placement` with the surface bounds. Neither has its
own copy of the arithmetic, so the two cannot drift (MENU-S7b). Like SEC-12's pinned
header, the translation is applied once to the layer's walk input and nowhere else.
Every descendant places itself relative to its parent, so all of them move by the same
translation, just as paint's pinned enter moves them. Tests compare the published box
with the painted box for the layer and one item after a flip at the bottom edge and
after a snap at the right edge.

**Not drawn, not published.** `placement` returns `None` exactly where paint draws
nothing (`popover::drawn` decides validity and visibility for both): an invalid or hidden popover, or a node anchor that has never painted.
Such a popover publishes no node and no subtree. An invalid popover is not the topmost
blocking layer, so the page publishes as usual. A valid popover whose anchor never
painted is still topmost, and paint and hit testing still block the window, so the page
stays unpublished. This matches what a sighted pointer user sees: nothing is drawn, and
the page does not respond. Publishing the items without bounds would put controls in
front of VoiceOver that are not on screen.

**Background.** Under the root, while any layer blocks, `queue_children` queues only the
topmost blocking layer and the layers after it. This is the modal rule generalised by
MENU-S3's `topmost_blocking`. The trigger is not published while its menu is open, and a
dialog under a menu comes back when the menu closes.

**Invalidation.** A change of topmost layer already sets `a11y_dirty` (MENU-S3). A
popover's placed box depends on its anchor's latest painted box, and that can move with
no commit, no layout change and no scroll: for example, an anchor inside a sliding
modal. So the cache keeps one `PlacedPopover` (ID, parent origin, placed box) for each
popover the last build visited. A quiet frame recomputes each one in O(1) and rebuilds
only when one differs. With no popovers this costs nothing.

**Paint catches up the published box (MENU-S7b).** The snapshot is built in prepaint,
before the frame's paint, so it places against the anchor's box from the previous paint.
Paint places against the box it has just drawn. In a frame that moves the anchor (a
commit that moves it, or the last frame of a scroll or slide), the snapshot published
that frame is one frame behind. Each build pass, whether it rebuilt or reused the cache,
leaves a `Validated` marker (its viewport and scale). The paint that follows takes the
marker and re-places each recorded popover against the boxes it has just drawn
(`Renderer::a11y_popover_moved`). If any differs, it marks the cache dirty and requests
one animation frame. That frame's build records exactly this paint's boxes, so it
publishes the painted box. The frame after it asks again only if its own paint moved a
popover again, which is a real placement change. A quiet frame finds every record
current and asks for nothing. A paint with no build pass since the last paint (assistive
technology off, or the window never asked for a snapshot) has no marker, so stale
records never request frames. The check costs one `Option::take` per paint, plus O(1)
per popover the last build placed.

**Items.** `menuitem`, `menuitemcheckbox` and `menuitemradio` publish their roles with
`state.checked` as `Toggled` and `state.disabled` as `disabled`, through the ordinary
declaration path (no new code). In the pinned `accesskit_macos` 0.26.3 all three map to
`NSAccessibilityMenuItemRole` (`src/node.rs:52`, `:139`, `:140`). The checked state
reaches macOS only as `accessibilityValue`: `NodeWrapper::value` returns
`Value::Bool(toggled != False)` for any node with `toggled` (`src/node.rs:323-326`), and
it is boxed as an `NSNumber` (`src/node.rs:536-552`). The adapter has no
`AXMenuItemMarkChar` anywhere in its sources, so VoiceOver may not announce "checked"
on a menu item. MENU-S10 should listen for it on screen.

**ShowContextMenu without layout.** A node in a List row outside the realized window
(an estimated row, or the focused node published under one) does not advertise
`ShowContextMenu`. The action posts at a box painted in the latest frame, which such a
node never has, so advertising it would offer an action that always does nothing.
`Actions::unpainted` clears the one flag where `unrealized_actions` builds the set, so
`Actions::of` stays free of any walk. A realized node culled by an ancestor clip still
advertises it and gets a no-op; telling those apart would need the paint frame, which
the snapshot does not have yet.

## Assistive press focuses its target (AX-PRESS-FOCUS)

An AccessKit Click on a `press` node that can take focus (focusable, shown, in the
current focus scope) now moves focus to it before the press is queued.
`accessibility_click` (`retained/a11y/actions.rs`) calls the pointer path itself,
`Renderer::pointer_focus` (`retained/focus.rs`), with the target as the hit. Because the
target is eligible, that walk stops at the target. Eligibility, the single blur/focus
pair and the pointer rule that leaves focus-visible off are therefore the pointer's
own, not a copy. The blur and focus events queue before `press`, in the same ordered
queue. So when JS opens a popover from that press, `prepare_modal_focus` records the
pressed node as the return target, and closing returns focus there. Before this
change, focus stayed on the previous node, which MENU-S10 found with AXPress on a
Picker. A `press` node that cannot take focus keeps focus where it is. A TextInput
keeps its keyboard-visible focus with reveal. Revalidation (`actionable`) is unchanged.

The Click does not set the surface's last input to Pointer, so the modality that
chooses a newly opened menu's initial focus is still whatever the user last did. Real
VoiceOver AXPress has not been exercised for this stage. The tests drive the listener
body through `application::accessibility_action`.

## Closed Picker type-select (PICK-P7)

A focused, enabled closed Picker handles printable JS `key_down` events using the
host's monotonic `performance.now()`. The next enabled label with the lowercase
prefix is selected without opening, wrapping after the controlled selection; a
placeholder starts at item zero. Shift and repeats participate, while Control,
Alt, platform and function bypass matching. Keys at most 1,000 ms apart extend
the prefix. A larger gap restarts it; repeated single characters cycle matches.
Longer prefixes keep a matching current item, and no match sends no callback.
Blur and opening reset the prefix. The controlled owner still decides whether to
apply `onValueChange(value, index)`.

Lowercase labels and their maximum length are cached alongside parsed items per
`children` reference. Each key scans at most one item cycle without allocating an
item collection or folded labels; the prefix is bounded by the longest folded
label plus one unmatched unit. Closed re-renders retain the cached parsing path
and do no item scan. No timer, Rust change, wire change or dependency is needed.

Space extends a live non-empty prefix, otherwise retains normal opening. Native
Space still applies its pressed overlay and posts key-up followed by a separate
press. Picker records a consumed Space and ignores that release press, leaving
later pointer activation available. JS cannot suppress the native pressed overlay
or its default dispatch. Up/Down and ordinary Enter/Space activation keep their
existing opening behavior; open-menu type-ahead remains native. Closed matching
receives the protocol's `key` string, so it cannot use GPUI's separate `key_char`
that native open-menu matching uses for keyboard-layout-specific typed text.

## Native tooltip ownership and timing (TIP-T2)

`Interest::tooltip` records hover-only regions, including on plain Views, Images,
Text and TextInput; it never adds press interest. Inline spans remain excluded.
Tooltip changes leave the accessibility-only fast path and refresh this interest.
Ownership is the nearest tooltip-bearing rendered ancestor of the hover target,
resolved when that target changes or a declaration in the current chain changes.

A surface retains tooltip state behind `Option<Box<Tooltip>>`. A real pointer move
starts a 500 ms wait. Shown tooltips switch owners immediately and leaving a shown
owner preserves warmth for strictly less than 500 ms. Rehover can hide but cannot
start a wait or show. The existing same-position move filter applies unchanged.
The frozen show point is retained for TIP-T3; this stage paints no tooltip box.

One separate surface task uses `BackgroundExecutor::now` and `timer`, alongside
the existing modal exit task. Replacing or clearing its deadline drops the old task.
Keeping the tasks separate avoids coupling tooltip input dismissal to layer exit
lifetimes. Presses of any button, wheel, key-down, deactivation and window exit
clear warmth and cancel the wait. A press suppresses that owner until ownership
changes. Held buttons and inactive windows prevent showing. Losing an owner on a
commit or rehover hides cold; changing its text preserves its shown point.
No tooltip transition posts an event or enters JS. Headless `advance_clock(ms)`
and `tooltip()` expose deterministic timing and the shown owner/text for tests.

The interest record keeps four booleans: context-menu declarations share the
hover-only flag (their old dedicated flag was used only by `any()`), leaving the
fourth flag for tooltip ownership. Press interest remains independent.

## Numeric accessibility values (PB-1, protocol v26)

The declared `progressbar` role maps to AccessKit `ProgressIndicator`, which the
pinned macOS adapter maps to AXProgressIndicator. `describe` publishes validated
numeric value, minimum and maximum for realized and unrealized nodes alike.
For a numeric ProgressIndicator it omits the string value: accesskit_macos 0.26.3
reads string before numeric AXValue (`src/node.rs:322–338`), so retaining both would
hide the NSNumber progress value. Optional text is still retained and budgeted.
Other declared-value roles publish both; Label-role nodes, TextInput and Slider
keep their native values. Picker text values continue to publish AXValue strings.

Numeric-only commits use the accessibility-only fast path, rebuilding snapshots
without layout, style or paint derivation. Whole-object replacement removes stale
numbers. Consumer and production-surface tests cover these policies and estimated
list rows. This verifies modeled publication and pinned adapter source, not live
AX attributes, VoiceOver speech or update announcements; those remain a live
acceptance gate. No component, animation, native control state or new action is added.

## Committed menu scope and ordered anchors (MENU-FIX2)

The element records the blocking scope represented by each completed paint.
Pointer-down consumes input when a committed blocking layer differs from that
painted scope, before composition, focus or pressed handling. Its release is
consumed too; no light dismissal is guessed from stale geometry. Surface release
also checks current scope, so a background press begun before opening cannot
activate through a new popover or modal. GPUI's pinned key dispatcher already
draws a dirty window before key routing; Down and Escape retain that behavior.

Anchor validation now rejects anchors inside the same or a later popover layer,
and inside an earlier invalid popover. A commit builds a layer-order lookup once;
each anchor still uses at most 256 ancestor steps with constant-time lookups.
Validation proceeds in layer order so invalidity propagates forward without
recursive anchor walks. Mutual anchors therefore invalidate both layers, post
one request_close each per transition, and stop scheduling width continuations.
A later submenu anchored inside an earlier valid menu still matches its width.
These rules supersede MENU-S2's allowance for anchors in later popover layers.

Real pointer movement changes menu highlight only if the actual topmost hit
belongs to the menu subtree. A closing modal can still block its restored menu;
moving across that occluded menu preserves the restored item. Once the exit
deadline passes, pointer-follow resumes, including the layer fallback over padding.

Production headless regressions exercise input in the same outer GPUI update as
apply, with frame counters proving pointer dispatch precedes paint, and fake-clock
modal exits. Cycle and valid-submenu tests count continuation callbacks after
settling. No per-node paint record, JS scheduling or wire declaration changed.

## ProgressBar component (PB-2)

`ProgressBar` is JS composition over two Views, with no native state. The track
declares role `progressbar` and the numeric value `{now, min: 0, max: 1}`, which PB-1
publishes as one ProgressIndicator. The fill is accessibility-hidden and absent from
the semantic tree. Its width is the fraction of the track's content box as a percent
length. `value` clamps finite numbers to 0..1, so rounding just past an end never
throws; NaN, infinities and non-numbers throw during render. Very small fractions
print in exponent notation (`"5e-7%"`); `"N%"` lengths accept the CSS number grammar
including exponents (STYLE-EXP), so the fill uses the fraction directly.

Fill changes snap: width has no native transition, and a static bar requests no
frames. The fill keeps radius 2 whatever the track's radius, and the overflow clip is
rectangular, so a custom track radius is not traced by the fill. A progress update
is one batch: one style patch for the fill and one accessibility patch for the
track. Scene tests cover fill bounds at 0, 0.4 and 1 at 1x and 2x, a custom size,
hidden bars and the published semantic. The component adds 287 bytes gzip to a
minified bundle that already uses View. A live AX dump and VoiceOver check remain
open.

## Selectable Text pure units and geometry (SEL-S2)

`editing::word_at` shares TextInput's UAX #29 word segmentation and AppKit colon
split, retaining whitespace and punctuation segments for double-click selection.
It scans at most 4 KiB on either side of the scalar-clamped offset, then narrows
that window at LF; a longer word is cut at scalar-safe window edges. At boundaries
the following segment wins; EOF uses the preceding segment. `paragraph_at` reuses
TextInput's LF searches and includes a trailing LF, with linear paragraph cost.

`TextHit::closest_boundary` lazily builds hard-line tops and byte starts only on a
selection query. Subsequent hard-line lookup is logarithmic, followed by GPUI's
linear glyph lookup on that line. It corrects wrapped-row alignment with the same
`row_shift` as press hits, compares cluster-edge and neighbor distances as
TextInput does, and returns grapheme boundaries. Above/below clamp to paragraph
ends; horizontal overshoot clamps to row ends; non-finite points return no hit.
The pinned APIs are `WrappedLineLayout::closest_index_for_position` and
`LineLayout::x_for_index` in Zed `58e29b6`, `text_system/line_layout.rs`.

`selection_rects` returns y-sorted leaf-local fragments using the already snapped
paint line height. Continuation across soft wraps or hard LF fills to the leaf's
right edge; an empty range yields no rectangles. It walks wrap references directly
and makes only two full glyph-position lookups per hard line, so many wrapped rows
cannot cause quadratic glyph scans. These helpers add no selection state, input
routing or paint integration; later stages consume them.

## Public native alerts (AL-3)

`Alert.alert(title, message?, buttons?, options?)` returns void and
`Alert.show(...)` returns a Promise of `{kind: "button", index}` or
`{kind: "dismissed", reason: "window_closed" | "native_cancelled"}`.
Omitted/empty buttons become one `OK` button. Supply one to three buttons, with
nonempty `text`, optional `style: "default" | "cancel"` (at most one cancel), and
optional `onPress`. Order is preserved: put a safe Return default first and Cancel
last. Destructive styling and RN-only fields such as `isPreferred` and `cancelable`
are rejected. `options.level` is `info` (default), `warning`, or `critical`;
critical is a severity, not destructive styling.

Use event handlers/effects, with an acknowledged running session and exactly one
startup window. Invalid input and Busy throw synchronously from both APIs. No
requests queue behind an active alert. Native close/cancellation calls only
`options.onDismiss`; a selected Cancel button calls its own `onPress` instead.
Callbacks stay in JS, snapshot at call time, and run with discrete React flushing.
`show` invokes the callback before resolving; callback throws reject its Promise.
Async native failures reject with an Error whose `code` is `submission` or
`invalid_button`. For `alert`, `options.onError` receives async failures; absent
that callback they are logged once. Callback failures use the caught/error policy.
A completion callback can open the next alert.

Alerts use the host service lane, emit no tree batch, and have no total ordering
with queued node events. In particular, completion can overtake earlier text input;
do not assume it seals the latest native text. The gallery's Alert card demonstrates
Info, Warning with Cancel, three buttons, and last-result state. Native sheet
presentation and macOS keyboard/focus/accessibility acceptance are separate from
facade tests; those tests submit to a native test double.

## Native alert presentation (AL-2, protocol v28)

`Handle::alert_blocking` puts an `AlertRequest` on the same bounded queue as commits.
The queue carries `Command::Commit(Batch) | Command::Alert(AlertRequest)`, so a commit
submitted before an alert is applied before the sheet is requested, and one submitted
after it applies after the request. There is no second queue. An alert changes no
node and no tree revision. Like `submit_blocking`, the call is for the JS thread only.
`close_submissions` wakes a blocked call, which gets its request back and receives no
completion.

`prompt::Controller` holds at most one pending alert per window. When the command loop
dequeues an alert, the controller calls `Window::prompt` from an ordinary
`WindowHandle::update`. Render, layout and paint never touch the controller. Levels
map one to one. Buttons keep their order: `default` becomes `PromptButton::Other` and
`cancel` becomes `PromptButton::Cancel`, which the macOS backend binds to Escape. A
second alert while one is pending, or an alert for a root other than the window's,
completes with `submission` and never reaches `Window::prompt`. This also avoids
GPUI's reentrant-prompt `unreachable!`.

Native answers, receiver cancellation and window closure all go through
`Controller::finish`. It accepts only the pending token and calls `Callbacks::alert`
exactly once, with no controller borrow or surface lease held:

- index `i < buttons` gives `Button { index: i }`; any other index gives
  `invalid_button`.
- a canceled receiver gives `native_cancelled` while the window is live and
  `window_closed` once it is gone.
- `on_window_closed` resolves the pending alert as `window_closed` and drops the
  answer wait without waiting for AppKit. Later alerts resolve the same way.
- after the window goes, the command loop keeps draining, so an alert queued behind
  a failed commit still resolves `window_closed`.

Late or duplicate answers do nothing. The runner forwards `Output::AlertRequest` with
`alert_blocking` and forwards completions to `tansy_js::Handle::alert_result`, whose
reliable slot does not depend on event-queue room. A failed session submits no
alerts.

Before presenting, the controller hides the tooltip the same way window deactivation
does, and ends a held press without completing it (see the AL-2b section). GPUI's
test platform keeps only labels, so tests check the level, cancel mapping,
cancellation and out-of-range indices through a presenter seam inside the crate.
Title, detail, single invocation and label answers are checked against the real
`Window::prompt` on the test platform.

Open for macOS acceptance (AL-4): the sheet and its AX tree, Return/Escape/Space,
whether the parent window deactivates (it would then also close popovers through the
existing path), and close after presentation. The pinned backend runs
`answer.try_into().unwrap()` on the `NSInteger` response. A negative response there
would panic in GPUI, which is a release gate.

## Button component (BUTTON)

`Button` composes one Pressable and one Text. Its required string `title` is the
visible text and default accessible name; `aria-label` wins over
`accessibilityLabel`, which wins over the title. Hint and tooltip pass through.
The named-props-only API fixes role `button` and accepts `onPress`, `disabled` and
`color`; there is no `testID` convention in this package.

The default accent is #007AFF with white 13-point text, radius 6 and vertical /
horizontal padding 4 / 12. Hover and press darken the accent RGB to 90% and 80%,
preserving alpha. Native overlays own those states and keyboard focus; no JS
interaction state or per-frame callback is involved. A reserved transparent
2-point border becomes a pale blue focus ring without moving content. Disabled
buttons use half opacity and the default cursor, declare disabled for accessibility,
and remove press interest, focus and all interaction overlays. Already queued
presses then have no handler. Equal declarations, including replacement callbacks,
emit no batch.

The forced-inclusion production bundle grows by 323 bytes gzip (1,008 minified
bytes) over an otherwise identical bundle already retaining Pressable and Text.
Reconciler tests exercise native-event delivery and the gallery's Button card;
live pointer/keyboard visuals and VoiceOver acceptance were not exercised here.

## Cancelled presses (AL-2b)

A held press ends without completing when its release will go elsewhere: when the
alert controller presents a sheet (next to the tooltip dismissal) and when the window
becomes inactive.
`Renderer::cancel_press` clears the hit layer's press marks, so no later release
completes the press, and clears the pressed chain of a pointer or Space press, the
held-button flag that suppresses tooltips, the consumed-press marker of a press made
before a new modal's first frame, and a TextInput drag, which keeps its selection. It
ends a slider drag as a release does: the drag posted `slide_start`, so JS receives
exactly one `slide_end`, after the last `value_change`, and a held-button move no
longer drags. No `press` is posted. The surface delivers the queued events after its
entity lease, as other surface events. A call with nothing held changes nothing and
asks for no frame, so the alert and deactivation paths may both run.

## Default app menu bar, Quit and Hide (MB-M0a)

`tansy-gpui` installs a native menu bar for every app at startup (`app_menu.rs`),
with no protocol change and no JS API. The app menu holds Services, Hide _Name_,
Hide Others, Show All and Quit _Name_. The Edit menu holds Undo, Redo, Cut, Copy,
Paste and Select All, each with its `OsAction`. The Window menu holds Minimize, Zoom
and Close Window. `AppKit` makes the menu named exactly "Window" the window list.
_Name_ is `Options::app_name`: the runner takes `<Name>` from an executable at
`<Name>.app/Contents/MacOS/<file>`, else the window title, else "Tansy". The bold
first title in the bar is `AppKit`'s (the bundle or process name), not this name.

Shortcuts (⌘H, ⌥⌘H, ⌘Q, ⌘Z, ⇧⌘Z, ⌘X, ⌘C, ⌘V, ⌘A, ⌘M, ⌘W) are label-only. Every
binding requires the `tansy_menu_label` context, which no element declares, so GPUI
never matches one at key time. Keys keep their earlier route: JS `key_down`, then the
focused TextInput's own clipboard and undo keys. The macOS backend still shows each
binding as its item's key equivalent, because it falls back to an action's first
binding. Only a key nobody consumed (`performKeyEquivalent:` returns NO) reaches the
menu bar, and `AppKit` then validates the item and dispatches its action. Bindings
load only through `KeyBinding::load` and `KeyBindingContextPredicate::parse`. A
failure is `RunError::Menu`, returned before any menu, binding or listener is
installed.

Hide, Hide Others, Show All and Quit are app-level `on_action` listeners. They are
available with no window, no focus and while an alert sheet is up, and they never
wait on JS. Quit goes through the runner's exit (AL-5), then `cx.quit()`. On macOS
that is `terminate:`, then `applicationWillTerminate:`, then `App::shutdown`. The
existing `on_app_quit` teardown closes transport, which releases a JS thread blocked
in `submit_blocking`.
The runner's shutdown then interrupts and joins JS and exits. Quit has no veto. The
platform calls go through `PlatformEffects`. The headless harness counts them
(`Headless::menu_effects`), because GPUI's test platform does not implement hiding.
Edit and Window items have no listener in this stage, so validation reports them
unavailable and the native menu shows them disabled. Their listeners and About come
in the next stages.

Headless tests cover: the bar's structure; that every default shortcut loads with
the label predicate; that a bad shortcut is a typed error and installs nothing; that
⌘Q, ⌘H, ⌥⌘H, ⌘M and ⌘W on a focused Pressable post `key_down`/`key_up` and run no
effect; that ⌘C and ⌘X on a focused TextInput still copy and cut through the key
path, after `key_down`, even with Copy and Cut listeners registered; that each app
item runs its effect exactly once and is available without focus or a window; and
that Quit reaches the teardown and releases a blocked submitter. The last test
stands in for `AppKit`'s terminate by calling `App::shutdown`, because the test
platform's `quit` does nothing. Nothing here was run on screen.

## Quit and window close with an alert sheet up (AL-5)

`AppKit` does not terminate while a sheet is attached, even to a closed window, so
before AL-5 neither the last-window close nor Quit exited with an alert up (AL-4b).
Every quit the runner makes now goes through one helper, `application::Exit`:
the last-window close, the JS quit channel (`Handle::quit`), the Quit menu item, the
quit Apple Event that `AppKit` delivers for Dock Quit, logout and scripted quits
(QUIT-1, see "Quit Apple Event hook" below), and the startup failures (before the
window exists, so there is nothing to end). The
runner never removes its window itself. A quit runs `prompt::Controller::tear_down`,
then asks the platform to quit:

1. It resolves the pending alert `window_closed`, the reason the window-closed path
   already gives, so the result is the same whichever runs first. Later requests
   resolve the same way without presenting.
2. It ends the sheet the controller presented, if still attached, with
   `endSheet:returnCode:`. This runs in a later main-thread task, outside every GPUI
   update, because `AppKit` may call GPUI's window callbacks back from inside it. The
   task also comes after GPUI's own deferred `beginSheet`, so a quit right after a
   presentation still finds the sheet. The platform quit runs after it. With no
   sheet to end, the platform quit runs at once.

The return code is `NSModalResponse::MAX`. Bare `endSheet:` answers
`NSModalResponseStop` (-1000), and the pinned backend's completion runs
`answer.try_into().unwrap()` (`gpui_macos/src/window.rs:1791`), which panics on a
negative value. The chosen code converts, and it is larger than every button tag GPUI
assigns (`setTag(ix)`, `window.rs:1770`), so even if it were delivered it would map
to `invalid_button`, not to a button. It is not delivered: the request is resolved
before the sheet ends, which drops the answer receiver. GPUI's send then fails, and
the backend ignores that failure.

The controller finds the `NSWindow` by identity at presentation, as `input_method.rs`
finds its view, with no `unsafe`. It holds the window until the answer arrives or a
teardown ends the sheet, because GPUI closes the window on removal while the sheet
stays attached. GPUI's test window has no `AppKit` view. There the presenter prepares
no sheet work and teardown only resolves the request.

Escape: the pinned backend gives Escape only to a `cancel`-style button
(`window.rs:1772`), so an alert with no `cancel` button stays open when the user
presses Escape (measured in AL-4). Return still answers the first button.

Quits that `AppKit` starts on its own (Dock Quit, logout, restart, shutdown, a
scripted quit) arrive as the quit Apple Event. Since QUIT-1 that event's handler is
Tansy's, and it routes through `Exit` like menu Quit. Before QUIT-1, `AppKit`'s own
handler refused the event while a sheet with two or more buttons was attached, and
with a one-button sheet it pressed that button. See "Quit Apple Event hook (QUIT-1)".

## Programmatic list scrolling (SC2, protocol v29)

`Renderer::apply` copies each accepted `ChangeSet::list_scrolls` entry into
`list_scrolls: HashMap<NodeId, ScrollTarget>`, latest per list, including across
commits while the list is hidden. A request cancels the older native intents of its
own list: a pending or settling focus reveal of one of its rows and a Tab waiting on
one of its rows. It never moves keyboard focus and posts no event. A scroll-only
change set names no live node, so apply sets `a11y_dirty` itself. Destroying the list,
or a commit that leaves it without a `list` config, drops its waiting request.

The request is consumed in that list's next `layout_list`, after windowed splice
restore, keyed anchor restore and the clamp, and before `reveal_list_row`. So the
request replaces the anchor of its own commit, and only a reveal that native input
started after the commit can still move the list. A hidden list is not laid out, so
its request waits. The offset is absolute and `place_logical` clamps it:

- `index`: `start - view_position * (viewport - extent) - view_offset`. Row starts
  include the leading padding. A hidden row has no extent and starts where the next
  shown row does. An index that a later commit put past the end aligns the last row.
  A list with no rows goes to 0.
- `offset`: as given. `end`: `length - viewport`.
- Sticky lists (`row_metadata`) use `sticky_aligned`. At `view_position` 0 it is
  `sticky_reveal`'s leading alignment: a header aligns its own start, an item starts at
  its section header's trailing edge. A positive `view_position` keeps the natural
  offset unless the header pinned there covers the row, and then uses the same leading
  alignment. That is at most two placement evaluations. `view_offset` applies
  afterwards. A header that fills the viewport leaves the natural row start.

Fixed lists are exact: one `rank` in `LogicalRows` for a windowed list (the 1M-row test
asserts the same chunk-step count as at 1k rows and no mounted-index walk), and one
`logical_node` plus one prefix walk for a mounted list. A windowed request clears
`last_posted`, so the frame's `list_range` posts without travel hysteresis. Unmounted
rows in the new viewport are placeholders until JS answers. Nothing waits on JS.

Measured lists start a hold for `index` and `end` requests, stored in
`Focus::scroll_holds` beside `revealed`. While it lasts:

- the two measured correction sites keep the target row's screen position (or the
  end) instead of the leading row's, whether or not the target is mounted;
- the mounted held destination joins focus-destination admission, ahead of the
  sticky pin, anchor, viewport and overscan, under the same 512-admission and
  32-measurement budgets. An unmounted target consumes no tokens. A list has at
  most one hold; candidate construction looks up that list's hold once, never
  scans other lists' holds, and includes the destination in the order cache key;
- each measurement pass that accepts extents re-solves the target before placing
  rows, including the final overscan phase. This accounts for the target row's
  own `view_position * delta_extent` as well as changed prefixes and the end.
  With no accepted measurements this adds no solve or layout pass.

The hold ends when every window is ready and the target row is mounted (a mounted list
always is). It also ends on any `cancel_reveal` (wheel movement, a primary press, any
focus change), a newer request for the list, a splice, a `list` change, a mounted-list
child change, or destruction. A commit that only mounts rows of a windowed list keeps
the hold. A hold whose target JS never mounts asks for no frames.

Cost when no request is waiting: layout checks two empty maps per laid-out list.
`NodeState` is unchanged at 200 B. A waiting request costs 24 B per list
(`ScrollTarget`) plus the map key, and a hold costs 24 B (`ScrollHold`).

## Edit menu routed to the focused TextInput (MB-M0b)

The Edit menu's Undo, Redo, Cut, Copy, Paste and Select All act on the focused
TextInput. Each item runs the input's key path (`Surface::run_input_action`, the
part of `input_key` after the key is mapped), with the `KeyAction` its shortcut maps
to: Undo and Redo `Edit(Undo | Redo)`, Cut and Copy `Copy { cut }`, Paste `Paste`,
Select All `Edit(SelectAll)`. It then settles the composition and notifies, as a key
does. So clipboard writes, the paste byte budget, read-only and length refusals,
history grouping, controlled-input revisions and replies, marked text and multiline
behave exactly as for the key. An item is not a key: it posts no `key_down` or
`key_up`, only the edit's own `change_text` and selection events.

Enabled state: `AppKit` validates an item with `App::is_action_available`, which
asks whether the action has a listener on the active window's focused dispatch path
in the last drawn frame, or a global listener (`gpui/src/app.rs:2885`,
`gpui/src/window.rs:3581`, `gpui/src/key_dispatch.rs:382`). The Surface host div is
that path, because the Surface keeps GPUI focus. `Surface::render` registers an
item's `on_action` listener only while the item applies, by one rule,
`Renderer::edit_availability`: no item without a focused input (nothing focused, a
non-input focused, or an input hidden or outside the top modal's scope); Select All
for any focused input; Copy with a non-empty selection; Paste, Undo and Redo when
`editable`; Cut when both. Undo and Redo do not check for history: an empty history
is the key's no-op. The rule is one frame old at most, since every focus, selection
and prop change notifies. It decides only the greyed look. A chosen item re-resolves
the focused input when it runs and does nothing if there is none, so an item offered
by a frame whose input has since been destroyed changes nothing.

The label-only shortcuts are unchanged: ⌘C and the rest still reach JS and the input
as keys, and reach the menu only when nobody consumed them, which a focused input
never leaves to the menu. Not in this stage: withdrawing the items while an alert
sheet is up (M0c), and a window text selection as a Copy and Select All target (it
extends `edit_availability`). Nothing here was run on screen.

## Window menu and native About sheet (MB-M0c)

Minimize and Zoom use window listeners and `PlatformEffects`, so tests never call
GPUI's unimplemented test-platform methods. Close Window removes the window; the
existing last-window observer uses `application::Exit`, including AL-5 sheet teardown.
The M0a availability test now activates its window before querying availability;
the test platform does not activate windows automatically.

The controller owns one shared `alert_open` flag. While either kind of native sheet
is pending, the Surface withdraws Edit, Close Window and About listeners; it keeps
Minimize and Zoom, and the global Quit and Hide listeners remain available. The
Edit gate wraps the existing `edit_availability` rule once. Stale Edit and Close
listeners also check the flag when dispatched. Sheet completion notifies the Surface
to restore listeners in its next frame.

About is first in the app menu, followed by a separator. Its conditional listener
lives on the Surface: GPUI's global listeners cannot express conditional availability.
It presents the app name, "Built with Tansy" and OK through the existing Presenter,
with no JS token or completion. One JS request may wait behind About; another is
refused with `submission`. After About answers, the waiting request presents through
the same controller and completes normally. Close or Quit resolves a waiting request
`window_closed`, cancels the About wait and ends its attached sheet through AL-5.

Headless tests cover both window effects, close/exit, sheet availability with an
active window and selected input, the About display data, one-entry deferral and
refusal, normal completion exactly once, and close/Quit during About. Native AppKit
menu tracking and window behavior still require M0d on-screen verification.

## Selectable Text gestures (SEL-S3)

A selectable paragraph records a hover hit region and defaults to the I-beam.
One boxed window-local selection holds grapheme-boundary byte endpoints in its
flattened text. Primary drag crosses spans; double-click selects words and
triple-click selects hard paragraphs including LF, using SEL-S2's bounded word
units and closest-boundary geometry. Unit drags keep the origin unit in either
direction. Shift-click preserves the anchor within the same paragraph; another
paragraph starts fresh. Native press targets win, including inline spans and
Pressable ancestors. Explicit cursors keep their usual precedence.

Primary presses elsewhere clear. Secondary and Control presses preserve the
selection. Release, a move without the primary button, and AL-2b's `cancel_press`
end a drag while preserving its range. Content changes and owner loss (hidden,
detached, destroyed, turned into a span or no longer selectable) clear it at
commit. Font and colour restyles preserve it. Modal and popover hit occlusion
applies before selection routing. Gestures neither post events nor change the
consumer accessibility tree or Tab order. Selection paint, keys, clipboard and
autoscroll remain for later stages.

`Headless::press_down_with(position, clicks, shift)` sends actual GPUI mouse events;
`text_selection()` reports the owner, byte range and selected string. GPUI at
`58e29b6` provides `MouseDownEvent::click_count: usize` and the Shift/Control flags
in `interactive.rs` and `platform/keystroke.rs`. TextInput's existing anchor and
clamped drag pattern is reused; it still has no double/triple-click handling.
No NodeState storage changes; tests pin it at 200 B and ParagraphState at 240 B
with its test-only painted-lines record. The boxed selection is 96 B before any
future painting cache.

## JS menu declarations and window titles (MB-M2, protocol v30)

Accepted `ChangeSet::menu_bar` changes map the retained root declaration to native
menus in the apply task. The App menu always retains About, Services, Hide, Hide
Others, Show All and Quit; `app_items` follow About. Custom menus, submenus, checked
commands, native roles and standard Edit/Window placement follow the declaration.
No declaration restores the exact stage-0 bar. Roles reuse the existing actions and
conditional listeners, including the native-sheet gate.

Enabled shortcut commands use `MenuCommand`; disabled shortcut commands use
`MenuDisabled`, which has no listener (AppKit validation overrides GPUI's disabled
bit). Global command listeners post ordered, discrete `menu_select` events targeted
at the root. They also post stale tokens: GPUI retains old native tags, and JS owns token lifetime/filtering.
Shortcut strings come only from core's validated grammar and load fallibly as
label-only bindings; replacement clears and reinstalls the owned keymap.

The startup bar counts against the session budget. Native rebuilds occur at most
once per accepted batch and once per 250 ms, including the startup interval. A single
foreground timer reads the latest retained declaration, coalescing intermediate
changes. The cumulative cap is 2,000,000 action items, including duplicate native
roles and every startup action. On exhaustion one final rebuild restores the exact
stage-0 bar and keymap, removing custom commands whose JS handlers may already be stale. Its fixed 14-action cost may
exceed the cap. No further rebuilds occur; later commits still validate and retain,
and one typed `MenuBudget` diagnostic is deferred.
This bounds GPUI's never-cleared macOS `menu_actions` allocations (roughly 64 MB at
the design's estimated 32 bytes per action; not a measured process-memory bound).
A closed-grammar loading failure is an internal assertion plus a typed
`MenuShortcut` diagnostic in release builds and leaves the previous bar intact.

Window changes defer `set_window_title` and `set_window_edited` to a window update
outside the surface lease. No declaration restores the launch title and clears the
edited indicator. These changes introduce no JS calls in render, layout or paint.
Headless tests use GPUI's fake clock and the platform-effects/presenter seams; no
native AppKit on-screen verification was performed in this stage.

## Imperative list-scroll benchmark (SC5)

`render_timing --list-scroll-only` adds isolated `scroll_list` commit shapes. Existing
modes and CSV rows are unchanged. Index shapes use 48 golden-ratio jumps in each of
three windows; the first window warms up, leaving 96 timing samples. All 144 intents
are checked. Fixed/measured shapes cycle positions 0, 0.5 and 1. Sticky fixed shapes
have exactly 10,000 markers and cycle 0 and 0.5. The mounted append shape starts with
5,000 measured rows and sends 1,000 append-plus-end commits (20 timing warm-ups).
`scroll_frame` includes apply/layout/paint; `mount_frame` separately times the
simulated JS `list_rows` answer. `scounters.max_settle_frames` counts subsequent
continuation frames. No GPU presentation or real JS execution is timed.

One successful release run on the shared machine, 2026-11-13; starting load averages
23.22 / 23.73 / 28.74. These are informational CPU timings, with no timing gate or
A/B claim. Command:

```sh
CARGO_TARGET_DIR=/tmp/tansy-target-sc5-rel cargo run --release -p tansy-gpui --features test-support --example render_timing -- --list-scroll-only
```

|    Rows | Shape                      | Metric         | Median ms | p95 ms | Samples |
| ------: | -------------------------- | -------------- | --------: | -----: | ------: |
|   10000 | `list_windowed_jump_fixed` | `jump_frame`   |     0.017 |  0.019 |      96 |
|   10000 | `list_scroll_index_fixed`  | `scroll_frame` |     0.017 |  0.018 |      96 |
|   10000 | `list_scroll_index`        | `scroll_frame` |     0.023 |  0.025 |      96 |
|   10000 | `list_scroll_index_sticky` | `scroll_frame` |     0.018 |  0.019 |      96 |
|  100000 | `list_windowed_jump_fixed` | `jump_frame`   |     0.017 |  0.018 |      96 |
|  100000 | `list_scroll_index_fixed`  | `scroll_frame` |     0.017 |  0.019 |      96 |
|  100000 | `list_scroll_index`        | `scroll_frame` |     0.024 |  0.028 |      96 |
|  100000 | `list_scroll_index_sticky` | `scroll_frame` |     0.019 |  0.020 |      96 |
| 1000000 | `list_windowed_jump_fixed` | `jump_frame`   |     0.018 |  0.020 |      96 |
| 1000000 | `list_scroll_index_fixed`  | `scroll_frame` |     0.018 |  0.021 |      96 |
| 1000000 | `list_scroll_index`        | `scroll_frame` |     0.024 |  0.027 |      96 |
| 1000000 | `list_scroll_index_sticky` | `scroll_frame` |     0.019 |  0.023 |      96 |
|    5000 | `list_scroll_end_append`   | `commit_frame` |     0.174 |  0.201 |     980 |
|    5000 | `list_scroll_end_append`   | `commit_total` |     0.174 |  0.202 |     980 |
|   20000 | `list_scroll_mounted`      | `scroll_frame` |     0.060 |  0.063 |      96 |

Raw per-solve maxima (all list sizes): fixed windowed 5 tree visits / 0 mounted
prefix walks; measured windowed 28 / 0; sticky fixed 15 / 0 and 1 placement evaluation
(≤3); mounted fixed 0 / 1. Append-end reads neither tree nor prefix. Each windowed
intent posts exactly one range in its scroll frame; mounted shapes post zero. Measured
index holds settle in at most 3 continuation frames and append-end in at most 1
(≤16). The largest total measurements per intent are 62 and 40 respectively;
every individual frame is separately gated at 32 measurements and 512 admissions.
The counters include warm-ups and fail the process on a bound violation.

Against §6.2 of the scroll design: fixed frame medians are level with wheel-jump
controls at the printed 0.001 ms precision. The 1M p95 is 0.021 versus 0.020 ms;
shared load precludes a 5% timing claim. The logarithmic work and ≤16-frame estimates
hold. The literal fixed-tree estimate `2*ceil(log2 C)+4` misses one root/count read:
a single occupied chunk gives 5 visits, not 4. The benchmark reports this raw count
and gates the source-derived bound `2*ceil(log2 capacity)+5` (7 here, capacity 2).
Measured solves use `3*ceil(log2 capacity)+5` (29 here). Sticky bounds additionally
allow one marker query and three placements, each with at most six logical queries;
placement count itself remains capped at three. No product scrolling logic changed.
Core-apply latency, quiet-frame overhead and JS per-call latency are not measured by
these shapes. The runner's deterministic real-bundle acceptance test separately
jumps via a List ref to row 500,000 of 1M rows, checks the exact 10,000,000-point
offset, answers native ranges and verifies mounted rows and viewport coverage.

## Menu bar review fixes (MB-FIX, amended v30)

Commands without shortcuts use separate enabled/disabled action types that never
enter the keymap; enabled selections share the same event listener behavior and
disabled selections have no listener. The declaration accepts at most 128 custom
shortcuts, including disabled commands. GPUI scans bindings by action type during
native menu construction, so payload comparisons are bounded by 128² plus fixed
native-role work rather than by the square of all commands. A deterministic test
drives the production mapper and pinned Keymap with 10,000 commands and 128 shortcuts.
Enter and Tab are excluded because the pinned macOS key-equivalent conversion does
not map them. Omitted Edit is inserted after App; omitted Window is appended last.
Cap exhaustion installs the default bar once, including its fixed 14 actions beyond
the budget if necessary. These changes have headless regression coverage; no new
physical-keyboard or AppKit on-screen verification is claimed.

## Native window environment (H2a, protocol v31)

Before starting JS, `run_with_environment` captures the sole root's effective window
appearance, logical content viewport and device scale on the main thread. Revision
starts at zero and font scale is exactly one. Invalid initial values fail startup.
Bounds and appearance observers share a 100 ms minimum publication interval, with
one fixed trailing deadline and the newest pending tuple. Movement alone sends
nothing; device scale changes do publish. Invalid later samples keep the last good
value and report once per invalid episode; revision exhaustion reports once and
keeps the final snapshot. Window close and fatal apply cancel observers and timers.
No sampling occurs in rendering, layout or paint, and native layout is never delayed.

`RunHooks::environment` receives owned later snapshots outside rendering. The runner
currently retains only its latest native sample; live JS environment delivery awaits
the separate engine lane. Startup already uses the actual captured snapshot. Legacy
`run` keeps its ready callback signature and discards the initial snapshot there.

## Tooltip shaping, placement and paint (TIP-T3)

The shown tooltip draws one box: 12 pt default-family text in near-black, padding
4 pt vertical and 8 pt horizontal, a 97% white background, a 1 pt 75% grey border
and radius 4, with no shadow. Its size is the shaped text plus padding, rounded up to
device pixels and clamped to the window. Text that still overflows is clipped to
the box.

Shaping uses `WindowTextSystem::shape_text` at wrap width 300 pt with `line_clamp`
20. At the pin, `line_clamp` limits only wrap boundaries within each hard line
(`text_system.rs` `shape_text`, `line_layout.rs` `compute_wrap_boundaries`). Every
`\n`-separated line is still shaped and returned, so a 4,000-newline tooltip
produced 4,001 lines. The drawn copy therefore ends before the 20th `\n`, and only
the lines that start within the first 20 rows are kept. The box is at most 20 rows
tall. Accessibility still publishes the full text.

The memo is held in the `Shown` phase of the surface's tooltip state, so every way out
of `Shown` drops it. It is keyed by owner, the text allocation's address and length,
and the display scale. A commit that changes a hovered tooltip while the owner stays
the same marks it stale, because a freed allocation can come back at the same
address; the next frame treats a stale memo as a miss and replaces it. The commit
only sets that flag: dropping the memo there put its drop glue on the commit path,
which measured 20k-row list insert and remove frames 4–15% slower (TIP-T3R2). A shown tooltip is shaped once per showing, once more per text change, and
once more per scale change. A shaping failure stores an empty memo: nothing is drawn,
and it is not retried while the same tooltip stays shown.

Placement goes through `popover::place`, the arithmetic behind popover `placed`
(MENU-S2/S7b), so the two cannot drift. The anchor is a zero-size rect at the
frozen show point, with side bottom, align start and offset 18 pt. The box flips above
on strictly less overflow, snaps right/bottom then left/top, and goes to the window's
top-left when it fills the window. Its origin rounds to device pixels. A
zero-area box (a zero-size window) draws nothing.

`Renderer::paint` calls `paint_tooltip` right after `emit` returns, once `rehover`
has settled ownership. It draws the box quad and then the lines straight from the
memo; the tooltip is not a `PaintOp`, and `emit` and the op list are the same code
whether or not a tooltip is shown. Two op encodings were measured and rejected. An op
holding an `Rc` of the lines gave every `PaintOp` drop glue, which made quiet 5k/20k
sibling frames about 7% slower. A plain `Copy` op plus an extra `emit` parameter
still made frames that repaint text about 11% slower, in shapes with no tooltip.
The box and lines are drawn after every root child and layer, under the window's
content mask (the text also under the box), and never under a node clip. No hit region is recorded: a point inside the box hits
what is below. A frame with no tooltip state costs one `Option` test. Frames that
keep a tooltip shown allocate exactly what the same frames allocated before it
showed (memory.rs). The `tooltip_timing` example reports the §6 rows: a
quiet frame over a 10k windowed List, resting versus shown, and cold shows of 40-byte,
4,096-byte and 4,000-newline tooltips. It also reports raw `shape_text` cost for
the newline string with only `line_clamp` versus truncated, with the test shaper
and with platform text.
It is a binary of its own: compiled into `render_timing`, these shapes made that
binary's 5k `app` `text_width_update` row bimodal from run to run (0.76 ms in some
rounds, 0.85–0.89 ms in others) over the same library.

## Engine environment attachment (H2b, protocol v31)

The runner now forwards `RunHooks::environment` snapshots to
`tansy_js::Handle::environment`. A single retained value bridges initial capture and
engine attachment; after spawn the runner flushes it without overwriting a newer
pre-attachment sample with startup. Subsequent publications replace the engine's
independent latest slot. This completes the live delivery deferred in the H2a section.
No GPUI callback waits for JS execution; native layout and scrolling remain independent.

## Tooltip layers, lists and declaration costs (TIP-T5)

`tests/tooltip_layers_lists.rs` uses the production headless surface and fake
executor clock. Open modals and the topmost Menu popover hide a previously shown
background tooltip on the next frame, suppress later background moves, and allow
an item inside the layer to show after the cold delay. A fading modal keeps the
background blocked through 199 ms of exit and releases it at 200 ms; rehover alone
still cannot arm a tooltip. Wheel scrolling hides a row tooltip and repeated
frames with a resting pointer cannot show it again. A pinned header owns the
hover above the row it occludes. A row mounted by the test windowed-list source
shows a tooltip, and replacing its reservoir destroys the owner and hides it
without any pointer input.

The single allocator-observing `memory` test compares complete core heaps for
10,000 plain rows, rows with 20-byte hints, and rows with 20-byte tooltips.
Hint and tooltip heaps are equal; each declaration adds 84 bytes per row,
including its text, below the 100-byte bound. Windowed lists with 10,000 and
1,000,000 logical rows retain exactly 100 tooltip declarations when the source
mounts 100 rows, including after distant reservoir replacements. Existing size
assertions remain Region 56, paint Context 28, Visit 40 and NodeState 200 bytes.
There is no new per-node renderer storage or product behavior in this stage.

`tooltip_timing --cost-only` adds the remaining ownership shapes; add
`--hover-style` for the control. Both modes create identical sibling geometry
and hover-region populations. The quiet shape has 20,000 overlapping absolute
siblings, with the pointer resting and no tooltip shown. The move shape has
1,000 separate siblings in a 50 by 20 grid; every move checks the expected hover
target. Each process reports 200 quiet-frame samples after 20 warm-ups and 1,000
move samples after 20 warm-ups. The test-only `Headless::timed_move_pointer`
reuses the existing timed-dispatch seam: move timing covers native GPUI input dispatch, excluding the resulting
frame. The helper flushes and draws before returning, outside the timed interval.
Timing is informational, without assertions.
The default mode and existing `render_timing` shapes are unchanged. Run at least
five rounds, alternating tooltip/control order and printing `uptime` each round.

## Selectable Text selection paint (SEL-S4)

The selection owner's `PaintOp::Text` draws the selection quads first, inside the
op's content mask, so the glyphs land on top. Other text ops pay one slot compare
while a selection exists; the owner's slot is looked up once per frame. The drawing
is a `#[cold]`, out-of-line `TextSelection::paint`, so the replay loop barely grows.
TextInput and selectable Text fill with the system selection colours (see
SEL-COLOR at the end of this file): the active one while that selection is the key
responder of the active window, the inactive one otherwise. The colour's alpha is
multiplied by the op's opacity, so a fading modal or a translucent ancestor fades the
selection with its text.

Fragments come from SEL-S2's `selection_rects` (one per row, filled to the leaf's
right edge across soft wraps and LF). They are cached in the boxed selection in
leaf-local coordinates, sorted by y. The key is the hit geometry (held as an `Rc`,
so a new shaping, alignment, line height or scale replaces it), the range, the leaf
width and the scale. A frame with an unchanged selection does a few compares and two
binary searches against the clip and draws only the rows that meet it. A select-all
on a 20,000-row paragraph in a ScrollView draws the visible rows. Scrolling, sticky
pinning and modal motion move the leaf, not the cached fragments. The computation
skips hard lines before the range with one addition each and stops at the range end.

Paint and hits share one geometry. A press reads the owner's exact leaf bounds and
wrap width from the latest recorded text op. It does a linear scan over that
frame's ops, once per press. Each painted frame then stores the op's leaf bounds and
hit in the selection for drags. SEL-S3 rebuilt the leaf origin from the snapped
border box. That is off by a device pixel when an origin crosses zero at a half
pixel, for example a 0.25pt scroll at 2x. A test covers that case.

Right-to-left text maps logical byte ranges through GPUI's `x_for_index`. A full
select of a Hebrew and Latin line draws one fragment from the leaf's left edge to
the line's width. A partial range inside the Hebrew run draws one fragment between
the two logical x positions, which may not match the visual extent. No panics.

Production sizes: `NodeState` 200 B and `ParagraphState` 192 B, both unchanged;
`TextSelection` 152 B, up from 96 B (compile-time assertion). Test builds add
`PaintedLines::selection`, which records each frame's drawn quads and colour.

## Tooltip ownership and memo corrections (TIP-FIX)

Losing a hidden, detached or closed-layer owner invalidates hover resolution, so
restoring it in another batch before a frame still lets the next real move start a
cold wait. Cold hides synchronize the retained tooltip owner; a press suppresses
only that owner, and window exit counts as leaving it. Rehover still never starts
a wait or shows a tooltip.

The shown memo retains the full bounded tooltip text (at most 4096 bytes). After
a declaration allocation changes or a stale mark is set, paint compares its content
once and refreshes the allocation key when equal. Label-only patches reuse shaping;
real text and scale changes reshape once. Unchanged frames still compare only the
key, and the per-node paint loop is unchanged.

Correction to TIP-T3 above: pinned GPUI's `text_system.rs:728–791` accumulates wrap
boundaries across hard lines when applying `line_clamp`; it is not a separate clamp
per hard line. Hard rows still need counting, and the drawn-copy newline bound and
20-row height bound remain in place.

## Explicit Clipboard and Linking services (H3b, protocol v31)

`Clipboard.setString(text): Promise<void>` submits one plain-text clipboard item,
including empty text, embedded NUL and Unicode, up to 1,048,576 UTF-8 bytes. Lone
surrogates and oversized strings reject before the native payload copy. Success
means best-effort GPUI submission, not guaranteed pasteboard persistence.
`Clipboard.getString(): Promise<string>` rejects `permission_denied` by default;
a native read grant still rejects `unavailable` because H7 did not establish a
bounded reader. Neither path calls the platform reader.

Packagers control `tansy_gpui::Options::host_api_policy` (`HostApiPolicy`); defaults
deny reads and permit writes. Bundles cannot change grants. Clipboard calls share
one busy slot and a native-clock bucket of 10 admissions/second, burst 2. Await
one call before making the next; even sequential calls can reject `rate_limited`.
Denied or invalid calls consume no token. Granted reads consume a token even
though their backend remains unavailable.

`Linking.openURL(url): Promise<void>` and `Linking.canOpenURL(url): Promise<boolean>`
are exported now; both reject `unavailable` until H4b installs a native adapter (done:
see the H4b section below).
All four facades normalize synchronous admission throws into Promise rejections
and preserve the stable own `Error.code` from the raw host. Calls emit no tree
batch, revision or node event. Writes run in the commit/Alert FIFO, may run while
an alert sheet is up, and are cancelled before execution on window close or fatal
session revocation. Full-queue submission rejects promptly. Native Edit Copy/Paste
and selection behavior remain independent of these explicit services.

## Selectable Text keys, clipboard and Edit menu (SEL-S5)

With no focused TextInput, `dispatch_key` maps a key-down through the input's own
`key_action`, so the same chords count: Cmd+C (no Shift, Option, Control or Fn) and
Cmd+A (no Shift). Cmd+C writes the selection's `content[range]`, across spans and
LFs, with `cx.write_to_clipboard(ClipboardItem::new_string(..))` (pinned GPUI
`app.rs:1868`, `platform.rs:3154`) and stops propagation. Cmd+A selects the whole
owner, ends any drag and stops propagation; a plain click's collapsed selection is
enough, as in `AppKit`. A collapsed or absent selection writes nothing and leaves
Cmd+C unconsumed, and so does every other key. A focused input keeps both keys. The
branch runs after the focused node's `key_down`, so a focused Pressable, or a menu
item under an open Menu, still gets its key events while the copy runs. A menu
consumes no platform-modified key, so Cmd+C under an open Menu copies.

`edit_availability` stays the single Edit rule. A focused input wins. Without one,
it returns `TextSelection { selected }`: Select All is available whenever there is an
owner, Copy when the range is not collapsed, and Cut, Paste, Undo and Redo never.
`menu_edit` resolves the target when the item runs (input, else selection) and
shares `Surface::run_selection_action` with the keys. The alert-sheet gate applies
unchanged. Menu items post no key events.

SEL-S4 doubted that a press inside a popover box redraws after it clears the
selection. It does: the mouse-down handler notifies before the popover branch
(`element.rs`, added by TIP-T2). A test pins that the next frame draws no selection.
Removing that notify does not fail the test: something else in the test's GPUI
dispatch still draws a frame (I did not trace what).

The gallery's card 25 has an error message, an address with a bold span and a
link span, an article in a ScrollView, a selectable line in a modal and a Pressable
row. It adds about 59 KB to the production gallery heap; the heap test peak is
32,911,696 bytes against its 33,554,432-byte bound.

## Native Linking (H4b, protocol v31)

On macOS, explicit Linking requests join the bounded commit/Alert FIFO. Native launch
policy allows HTTPS by default; HTTP and address-only mailto require native grants.
Denied queries resolve false without handler discovery. The adapter constructs NSURL
from the exact core-checked input and requires identical absolute serialization plus
matching scheme, host and port and absent credentials/base URL. A parsing disagreement
rejects `invalid_argument`; the same retained object is queried or opened.
NSWorkspace handler lookup returns a boolean; open resolves only for the real OS BOOL
acceptance and rejects `open_failed` otherwise. A successful query cannot guarantee a
later open. Other platforms reject `unavailable`. No URL enters diagnostics.

Native elapsed time drives H4a's limiter: queries allow 10/s with burst 2; opens allow
1/s with burst 1 and 60 admissions per session, including subsequent OS failures.
Full or closed transport consumes no rate token. Queued work retains its admission
ordinal and rechecks policy, root and fatal/window liveness before any OS call. The
sixtieth admitted open remains executable. Clipboard now uses the same core limiter
implementation, with its existing shared read/write bucket and read restrictions.
Unit/fake-platform tests use mock handler/open seams; they never open real apps.
System-call latency and real browser opening remain on-screen QA work.

## Focus group accessibility (SEG-4, protocol v32)

A published node with `focus_group.orientation: "horizontal"` or `"vertical"`
carries the corresponding AccessKit orientation; `"both"` and an absent group
leave orientation unset. This uses the common realized/estimated-node semantics
path, including groups in list rows outside the layout window. Existing role and
transparency rules still apply: the focus declaration does not infer an
accessibility role. A focus-group-only patch invalidates the snapshot through
`NodeChange::focus_group` in the renderer's existing live-change invalidation;
it performs no style conversion, paint, layout writes or text work. Replacing the
orientation or resetting the declaration rebuilds the snapshot, so no old
orientation survives in the quiet-frame cache.

The pinned `accesskit_macos-0.26.3/src/node.rs` maps RadioGroup to AXRadioGroup
(line 147), RadioButton to AXRadioButton (57), TabList to AXTabGroup (166), and
Tab to AXRadioButton (165) with AXTabButton subrole (276). AXValue reads `toggled`
for radio checked state (324–326) and `selected` for tabs (327–331). Orientation
maps to AXOrientation (610–619). Although `both` leaves the raw orientation
unset, `accesskit_consumer-0.38.0/src/node.rs:570–578` supplies horizontal for a
TabList with no orientation; macOS therefore receives horizontal for that role.
Other roles without a default map absence to unknown. The adapter
reads neither `position_in_set`, `size_of_set` nor the `radio_group` relation;
this stage adds none of those fields. Radio and tab items must declare their
accessible labels, since the consumer does not derive them from contents.

Consumer tests cover both group/item role pairs, horizontal/vertical/both,
true/false/absent checked or selected state, and child order. The production
surface cache test covers orientation replacement, both and reset, compares
cached publication with a fresh snapshot, and asserts unchanged layout generation
and zero derived-work counters. These headless checks validate the data supplied
to the adapter; VoiceOver and Accessibility Inspector acceptance is SEG-6.

## Native Tab entry into declared focus groups (SEG-2)

A View with `focus_group` is one native Tab stop. Entry selects the first eligible
stop declaring `checked: true` or `selected: true` in forward tree order. Without
one, Tab enters the first member and Shift+Tab the last; an empty group is skipped,
or focuses itself when its own `focusable` is true. Hidden subtrees and unfocusable
members are skipped. Nested groups are individual stops: their selection is resolved
only when entry reaches them. Tab from any member leaves its outermost group within
the current blocking scope. There is no remembered member or JS round trip.

`retained/focus.rs` shares one link walk for nodes and group stops, preserving the
hidden/closed-layer rules. Modal and tab-popover initial focus and pending List-row
search use the same group entry rule. Menu navigation keeps its existing node walk;
pointer and accessibility focus can still target individual members. Entry visits
mounted nodes only, so it cannot find a checked member in an unmounted List row.
Selection and fallback each scan a group's stops at most once; nested groups are
resolved only during fallback, keeping entry linear in the mounted subtree size.
Start normalization walks ancestors once, and leaving a group skips its subtree.
Tests in `src/tests/focus_group.rs` cover native entry, scope and List integration,
the unchanged no-group Tab sequence, and visit counts over 1,000 members.

**Declared entry (CAL-ENTRY, protocol v52).** A group View may also declare
`focus_entry`, the position of one of its direct children. Entry tries that cell first,
for Tab and Shift+Tab alike, and takes its stop as a grid cell's: the cell itself, a
nested group's entry, or the first stop inside it in forward pre-order. Hidden children
and children with no stop count as positions. A position past the last child, or a
cell with no stop (hidden, unfocusable, closed, passive), yields nothing, and the rule
above decides unchanged. `group_entry` reads the declaration once per group entry: a
group without one costs no extra visit, and its walks are the ones above. A declared
group costs one visit per sibling hop plus the cell's stop walk, so entry stays linear
in the position, never a scan of the group; the hops end at the last child whatever the
position. Every entry path shares it: Tab, Shift+Tab, a scope that is itself a group,
modal initial focus and an arrow onto a nested group. Tests in
`src/tests/focus_entry.rs`.

## Native focus-group arrows and automatic activation (SEG-3)

Declared groups handle Left/Right for horizontal orientation, Up/Down for vertical,
and all four for both. Home/End select the first/last eligible stop in every
orientation. Repeated key-downs navigate; Shift participates, while Control, Alt,
platform and function modifiers bypass group navigation. An unaccepted axis bubbles
to the first accepting ancestor group within the blocking scope. Nested groups are
one stop and resolve their own declared selection on entry. TextInput and Slider
keep their editing keys. Menu type-ahead and menu navigation run first.

The shared stop walk skips hidden and closed subtrees and unfocusable members.
Arrows wrap only when declared; a no-wrap edge consumes the key without moving or
activating. Movement sets focus-visible and requests scroll reveal. Automatic
activation posts exactly key_down(old), blur(old), focus(new), press(new), with press
only when the destination is pressable and is not an editing control. Tab never
activates. Key-up retains the original key-down target. The existing production
consumed-key branch skips Slider and input defaults and stops GPUI propagation.
All navigation works without a JS responder, over mounted nodes only; no unmounted
List rows are requested. No group state, maps or per-key member vectors are added.
One ancestor walk and one stop scan, including disjoint nested entry scans, keep
per-key work linear; deterministic tests bound visits across 1,000 members.

`render_timing --group-keys-only` alternates Home/End and `--group-tab-only`
alternates group entry/exit, at 10, 100 and 1,000 members. Each row keeps 100 samples
after 20 warm-ups and measures production dispatch alone, excluding the resulting
frame; timing is informational. These flags add independent shapes and leave the
existing rows unchanged. Tests also dispatch through Headless to prove menu keys
win and a group key landing on a Slider cannot adjust its value on that same key.

## Selectable Text autoscroll, lists and costs (SEL-S6)

While a selection drag holds the primary button and the pointer is beyond the
viewport of one of the owner's scroll ancestors, along an axis that ancestor can
still move towards, that ancestor scrolls. The walk goes innermost first, up to and
including the nearest layer, and each axis goes to the first ancestor that can take
it, so a nested ScrollView moves before its container. The viewport is the
ancestor's padding box as the latest frame painted it, cut to the window. Speed is
10 points per second per point of overshoot, from 40 to 2,400 points per second.

It runs on animation frames. The element's prepaint advances the offsets before
layout by the executor clock's time since the previous frame (`BackgroundExecutor::
now`, at most 100 ms per frame, none on the first). Its paint requests the next
frame while autoscroll stays active. The owner's `TextSelection::paint` then moves
the head to the boundary under the still pointer against the geometry it just
painted, so the head follows in the same frame. A pinned sticky header does not
move, so its head stays put. Offsets change through `ScrollState::consume`, as a
wheel does. That includes windowed-list range requests through `windowed_scrolled`,
the accessibility dirty flag and cancelling a pending reveal. Nothing goes to JS.

Autoscroll stops on release, on a move without the button, on `cancel_press`, on
Select All, when the pointer comes back inside, when no ancestor can move further
(the frame after the extent), and when the selection clears. It restarts on the next
held move outside. A frame with no autoscrolling drag pays two branches and reads no
clock. Tests count autoscroll steps and drain GPUI's requested frames to show that
nothing runs or is requested otherwise. A JS unmount of the selected windowed row
clears the selection in that commit and ends autoscroll. A press on a pinned header
selects the header's own text.

`TextSelection` grows from 152 B to 176 B (compile-time assertion); `NodeState` and
`ParagraphState` are unchanged. The memory test adds two rows. A selectable Text costs
the core tree exactly what a plain one costs: 8,276,532 bytes for 10,000 rows either
way. Frames that keep an unchanged selection shown allocate a constant amount, but
it is 8 to 10 allocations a frame above the same frames without a selection (67
against 75 for two rows and 77 for 37). The fragments are not recomputed, so I
think the extra allocations come from GPUI's scene work for the added quads. I have
not traced them. The test asserts that the cost is constant and at most 16, not zero.

`render_timing -- --selection-only` adds the design's cost shapes: quiet frames over
5,000 and 20,000 plain, selectable and `hover_style` Text siblings; a quiet frame with
a select-all of a 1 MiB, 20,000-row paragraph against none; Cmd+C of that selection;
a drag step over a 100,000-line paragraph; and a double click in a 1 MiB line with no
spaces.

## Selectable Text review fixes (SEL-FIX)

Rows: one expression, `row_top(line_top, line_height, row) = line_top + line_height * row`,
places every wrapped row and hard line in selection fragments, selection hits and the
paragraph's paint loop. With `row` equal to the row count it is bit-identical to adding
GPUI's `WrappedLineLayout::size` height, so a hard line starts exactly where the last row
of the previous one ends. A fragment spans `row_top(row)..row_top(row + 1)`, with its
height reduced by one unit in the last place when `top + height` would round above the
next top. Fragments therefore never overlap at any display scale; before, rows
accumulated by addition while hard lines advanced by multiplication, and at 1.25x a
16.8pt row overlapped the next hard line by 8e-6pt and tripped the cache's debug check.
A selection hit picks the row by division, corrected by one against `row_top`, and asks
GPUI for the glyph at that row's centre. GPUI's own glyph rows still accumulate by
addition; glyphs are snapped to device pixels, so that difference is not visible.

Grapheme endpoints: selection endpoints are boundaries of the owner's whole flattened
content. `TextHit::pointer_boundaries` (behind `closest_boundary`) maps the end of a hard
line ending in CR to before the CR, since CR LF is one cluster and hard lines exclude the
LF. `editing::word_at` checks both ends of its unit. An end inside a cluster (a CR LF
split at the LF, the colon split before a combining mark, a 4 KiB window cut) widens to
the cluster edge within another 4 KiB, else narrows towards the offset; a unit inside
one longer cluster collapses to the offset. Each boundary test is constant time except
for regional-indicator parity, so the word lookup stays bounded. `TextSelection` debug
checks the invariant whenever a press or move sets endpoints.

Shift-click keeps the anchor and keeps the unit, as SEL-S3 said, and now also makes the
anchor the gesture's origin and applies the unit at the press: after a double-click,
Shift-click extends by words from the kept anchor, and a move that stays put changes
nothing. Double-click picks the word whose glyph contains the pointer (the cluster
start left of the nearest boundary when the pointer is left of it), so the right half of
a word's last letter selects that word. Single-click and character drags keep the
nearest boundary; past a row's end the word lookup uses the row end as before.

## Accessibility live regions (DND-A8, protocol v33)

`accessibility.live` maps `polite` and `assertive` to AccessKit's live priorities;
absence leaves announcements off. A live View publishes as a Group even without a
role, label, value or nonzero bounds, so an initially empty status node can receive
later `value.text` updates. Accessibility-only commits invalidate the cached snapshot
without layout or paint work. Hidden subtrees and explicit `role:none` retain their
existing semantics.

The pinned accesskit_macos 0.26.3 announces a live node's published string value when
it appears or its value or live priority changes. Give a status View `value.text`;
its label names it and does not supply the announcement. Existing text, input and
slider value ownership remains in force. Consumer tests verify the adapter's
announcement predicate; actual AppKit notifications and VoiceOver speech require
the DND-G10 screen check. Custom reorder actions remain unavailable at this adapter
pin.

## Drag-and-drop declarations (protocol v33)

`View` and `Pressable` accept `onFileDrop` and `dropStyle`. Callback presence declares
file acceptance; native applies the overlay to the resolved target without JS move
events. The callback receives window coordinates, capped file metadata and the total
offered count. Paths are null unless the packager grants `reveal_dropped_paths`.
Opaque session handles can be passed to `Image` as `source={{ dropped: file.handle }}`;
unknown or evicted handles report the sanitized image `not_found` error.

`List.onReorder({item, from, to, input})` requests an application data update; `to`
is the destination index after removal. Stale outcomes whose row no longer has the
committed `from` index are ignored. Windowed lists mount the drag source alongside
the range, focus and sticky pins, in at most four runs. Keyboard reordering needs
focusable row content; rows receive a default Option-arrow hint unless the app
supplies one. An accepted keyboard move announces the default destination/count,
or `getReorderAnnouncement(item, to, count)`, through a zero-size polite live node
after the data commit. Pointer moves announce nothing. SectionList reordering is
deferred.

The JS API and wire are available at this stage. Native file sessions/payloads,
dropped-image resolution, reorder gestures/preview/auto-scroll/keyboard handling,
and live-region publication are delivered by the separate DND-F2/F3/R4/R5/R6/K7/A8
stages. This JS stage does not add a file reader or per-frame JS work.

## File drags from other apps (DND-F2, protocol v33)

GPUI turns an AppKit file drag into pointer input (gpui `window.rs` 5933-5976 at the
pin): `Entered` stores a GPUI drag holding the `ExternalPaths` and, like `Pending`,
becomes a `MouseMoveEvent` with the primary button held; `Submit` becomes a primary
`MouseUpEvent`; `Exited` and `Ended` stay `FileDropEvent`. Tansy never starts a GPUI
drag, so the surface treats `cx.has_active_drag()` as "a file drag is over the
window". `retained/drag.rs` keeps one `Option<FileDrag>` on the renderer: whether
the native policy grants `file_drops` and the current target. With no drag, every
hook is one `Option` check.

The first such move starts the session. Hover, the cursor and a shown or pending
tooltip turn off, as GPUI turns hover off in its own divs during a drag. Until the
session ends, moves skip hover, menu pointer focus, tooltips and the input, slider
and selection drags. Each move resolves the target: the node hover resolution finds
under the pointer (topmost region, so a modal's occluder and a popover's dismiss
region hide what is behind them), then its nearest ancestor-or-self that declares
`drop` and is shown. A `drop` declaration gives a View a hit region even without
other interest, as `context_menu` does. Under `file_drops: false` the session still
suppresses hover but never resolves a target.

`drop_style` applies to the target only, after `style`, `focus_style`,
`hover_style` and `pressed_style` (`overlay::Activity::drop_target`). A target
change restyles at most the old and the new target, through the same
`restyle_state` path as hover, so layout fields relayout and paint-only fields only
repaint. Paint's rehover pass re-resolves the target at the still pointer instead of
hover, so a commit that moves, hides or withdraws `drop` from the target retargets
in its own frame. A commit that changes the target's `drop_style` restyles it like a
hover overlay change on a hovered node.

The session ends with nothing posted on `Exited` or `Ended` (the element's
`FileDropEvent` listener), on the drop (the host div's `on_drop::<ExternalPaths>`
listener, the only way GPUI hands out the paths), on the first move after GPUI no
longer holds a drag, and on a real press. The element's mouse-up handler returns
while GPUI holds a drag, so the drop's release completes no press and ends no
slider drag whichever of the two listeners GPUI runs first. When the session ends,
the next frame resolves hover at the pointer again, except on `Exited`, which
clears the retained pointer, hover and cursor until the pointer returns. Payload,
handles and the `drop_files` event are DND-F3.

Costs, from `tests/file_drag.rs`: moves that keep the target convert no style,
write no layout, rebuild no paragraph and shape nothing (GPUI still draws a frame
for every move of an active drag; Tansy paints it from its caches). After the
session ends, the window draws no further frames. `render_timing -- --drag-only` adds
`drag,file_5000_siblings,...`: a file drag over 5,000 absolutely placed sibling drop
targets, timing a quiet frame, moves that alternate targets or stay in one (dispatch
and the frame each draws) and a quiet frame during the session. It fails unless each
move draws one frame, resolves the expected target and restyles two nodes on a target
change and none otherwise, counted by the test-support `Headless::take_restyles`.

## Per-frame allocations of a shown selection (SEL-ALLOC)

A backtrace-capturing allocator probe traced every allocation a shown, unchanged text
selection adds over the unselected frame (67 per `Headless::render_pass`, which draws
the window twice). Tansy's selection paint, rectangle cache and text paint allocate
nothing. Per draw, the selection enables the Copy and Select All Edit items, and
`Surface::edit_items` (application.rs) registers an element action listener for each
of them every frame. GPUI boxes each listener (`div.rs:485`) and wraps it in an `Rc`
(`window.rs:7192`): 4 allocations. When the scene holds more than 20 quads (37
visible selection rows here), `Scene::finish` stable-sorts them (`scene.rs:153`), and
std's driftsort takes heap scratch for 48 quads of 160 bytes because they exceed its
4 KiB stack buffer: 1 allocation. Any frame with more than 20 quads pays that sort
allocation, selection or not. The memory test now asserts the exact counts: 75 for a
two-row selection and 77 for 37 rows, against 67 unselected. One added allocation per
draw fails it. The DESIGN §6 target of zero is therefore unreachable without changing
the Edit menu registration. A capture-free listener that finds the `Surface`
through the window would avoid the box but not the `Rc`; that is untested.

## Dropped-file payloads and image authority (DND-F3)

The host drop listener resolves the submit position before ending the native file
session and posts one ordered `drop_files` event after releasing its surface lease.
No target or a disabled `file_drops` policy posts nothing. Payload construction
performs no filesystem I/O: basenames come from the supplied paths. It admits a
pasteboard prefix within the protocol's count, UTF-8 name/path and combined byte
caps; `total` includes omitted entries. Paths remain null unless the packager grants
`reveal_dropped_paths`. Invalid entries stop the prefix, including overlong native
paths even when disclosure is disabled, bounding retained authority memory.

Each window session retains at most 4,096 handles and evicts entire drops oldest
first. Handles increase monotonically and are never reused; u32 exhaustion stops
further admission. An Image `{dropped: handle}` resolves its path only on the
existing background image worker. That worker creates a file grant for the canonical
parent and uses the existing bounded, descriptor-relative regular-file PNG/JPEG
loader. Unknown or evicted handles return sanitized `not_found`. Cache admission checks
handle membership without resolving a path, so a fresh request cannot reuse an
evicted handle or cache a failure for a not-yet-issued identity. Loaded images use
the existing image cache and request lifecycle; evicting a handle does not remove
already decoded pixels. There is no JavaScript file reader or new host function.

## Keyboard reorder announcements (DND-FIX-J)

A keyboard reorder request is accepted only at the next
changed data snapshot, with the same count and both adjacent keys swapped between
`from` and `to`; otherwise the request is dropped silently. A newer reorder event
replaces the pending request. Each accepted keyboard move changes the polite status
View's React key once, so even identical destination text adds a fresh live node
with a value, satisfying accesskit_macos 0.26.3's `node_added` announcement predicate
(`src/event.rs`). The extra commit cost is one zero-size View removed/destroyed and
one created/appended; row identities stay intact. Pointer moves and idle renders
preserve the status node, and no per-frame work is added. Actual VoiceOver speech
still requires the DND-G10 screen check.

## Reordering list rows by pointer (DND-R4, protocol v33)

A list declaring `reorder` lets the user drag a row to a new place. Everything runs
on the main thread; JS sees only the outcome, one ordered `reorder` event.
`retained/drag.rs` keeps one `Option<Box<ReorderSession>>` on the renderer beside
the file-drag session, with two states. With no session, every hook (pointer move,
release, key, frame) is one `Option` check; arming adds one `lists.is_empty()` check
to each primary press-down.

**Arm.** A primary press-down without Control arms the session after it did
everything a press does (pressed state, focus, press marks, caret), when no input,
slider or text selection took the drag and the press landed in a row: the nearest
list around the topmost hit region, or, for rows with no region of their own, the
innermost scroll container under the pointer when it is a list that the region (if
any) encloses, with the row found from list geometry. Occluders apply, so a modal
or popover above the list hides it. TextInput, Slider and selectable Text on the
path arm nothing; nor do placeholders, header and decoration rows (`row_metadata`),
hidden rows, or a list without `reorder`.

**Drag.** A held move at least 4 logical points (Euclidean) from the press-down
starts the drag through `cancel_press`, so the pressed overlay ends and the release
completes no press. A release inside the threshold is an ordinary press. While
dragging, moves skip the input, slider and text drags; hover keeps following the
pointer, as during any held press.

**Gap.** Each move and each frame resolve the insertion gap under the pointer from
the list index in O(log n): the content coordinate under the pointer, clamped to the
viewport on the main axis (so beyond either edge the first or last visible gap
applies), the positive visible row there (rank arithmetic and select in fixed mode,
the prefix-sum seek in estimated mode, `LogicalRows` in a windowed list, so
unmounted placeholders count), then before or after its midpoint. Hidden and
zero-extent rows never bound a gap. Outside the list's cross extent there is no
gap. The list's box is the latest frame's.

**Drop.** A primary release over a gap posts `reorder` to the list when the order
changes: `row` is the source's node, `from` its current logical index (recomputed
from identity, so commits that insert above it during the drag do not confuse it),
`to` follows the protocol convention. Of the logical boundaries a gap stands for
(hidden rows between its two rows), the one nearest the source is used, so moving
down lands right after the upper row and moving up right before the lower one, and a
gap next to the source changes nothing. Any other release ends the drag silently.
Native never moves the row; it returns undimmed to its place until JS commits.

**Cancel**, with no event: a plain Escape key-down (consumed before the modal
`request_close` rule; key-down and key-up still reach the focused node), window
deactivation, a key that moves focus, any mouse-down (a secondary press during a
drag), a file drag entering the window, a held move with the button no longer down,
and, checked at each move, frame and release, a destroyed, detached or hidden
source or list, a list that stopped declaring `reorder`, a source that became a
header or decoration, and a topmost blocking layer other than the one at press-down.

**Paint.** The source and its subtree paint at 0.4 times their opacity: its own
opacity factor is scaled around the recording, so the per-node paint loop is
unchanged. A 2-point line in the selection hue, opaque, crosses the list's content
box at the gap (centred between rows; inside the content at either end). The list
queues it from its own clipping visit, above its rows and sticky header and inside
its clip, so it costs one comparison per painted list, not per node. The preview
that follows the pointer is DND-R5; auto-scroll is DND-R6.

**Range requests.** While a drag runs, a windowed list's `list_range` names the
source as `drag` when its range leaves it out, so JS keeps it mounted; a singleton
run at the pin does not count as needing a trim, and a request whose `drag` differs
from the last posted one skips the travel rule, as a new `focus` pin does.

`render_timing -- --drag-only` times one held move's dispatch during a drag over a
fixed 20,000-row list and a windowed 100,000-row list with 64 rows mounted and no
responder (`drag,<shape>,reorder_move_dispatch,...`). Tests: `tests/reorder.rs`.

## Native file-drag recovery (DND-FIX-N)

Window deactivation and alert-sheet presentation end a file session without posting
an outcome, remove its drop overlay and release hover suppression even if no exit
arrives. Alert sheets also cancel armed or active reorder gestures; deactivation
uses the existing reorder cancellation path. Starting a file session cancels any
held press, including its native control drag, so a later release cannot complete
an interrupted press. `Exited` uses pointer-leave cleanup; `Ended` and an in-window
drop keep hover resolution at the retained pointer. Recovery checks the optional
session and keeps file-session cleanup out of line when there is no drag.

## Keyboard list reorder (DND-K7)

With focus in an item of a list declaring `reorder`, Option+Up/Down moves one
shown eligible position; horizontal lists use Option+Left/Right. Native posts the
same ordered `reorder` event as pointer input, with `input: keyboard`, and waits
for no JS response. Repeats post again against the latest committed order. The
logical `to` follows `reorder_to`: hidden and zero-extent rows, headers and
decorations are skipped, so one shown step can span several protocol indices.
Ends never wrap. TextInput and Slider retain these keys, menus take precedence,
and an armed or dragging pointer reorder blocks keyboard reorder. KeyDown/KeyUp
still reach JS through the ordinary native key queue.

`focus.rs` stores one pending reveal with the list, row and focused descendant
identities and the original index. After the next accepted commit touching that
list, focus validation consumes it and schedules the ordinary focus reveal only
if the same focused row actually moved. Unrelated commits preserve the request;
a rejected move, removed row or changed focus cannot leave a delayed reveal.
With no request the commit path adds one Option check. Tests cover native queue
routing without a responder and the production element's move/reveal lifecycle.

## Reorder drag preview (DND-R5, protocol v33)

While a reorder drag runs, the frame paints the source row's subtree once more,
last: after every root child and layer (modals, popovers) and after the tooltip, so
nothing covers it. Context menus are native menus and need nothing. The preview's
top-left corner is the pointer minus the grab offset, recorded at drag start as the
press-down position relative to the source's painted origin, so the row stays under
the pointer where it was grabbed. It paints at 0.75 times the source's accumulated
opacity: its own displayed (possibly animated) factor times every ancestor's and the
modal motion of its layer. It is clipped to the window only. The in-place source
keeps the 0.4 dim.

The preview records through the frame's own per-node loop (`paint::drain`, the only
caller of `record_node`, never inlined), into buffers the boxed session keeps for the
whole drag: a `Scratch` emitted on its own after the tooltip, and a throwaway
`HitIndex` that is never queried. So the preview takes no press, hover, scroll,
tooltip or occlusion region, a press or hover over it resolves to what lies under it,
and the accessibility tree, focus ring and caret (no focused node in its traversal)
never see it. Recording a node stamps its painted bounds, which slider tracks,
popover anchors, context menus and accessibility read, so the subtree's stamps are
saved first (breadth first, the save list being its own queue) and restored after.
A text input keeps one placement for painting and IME geometry, so during the
preview's recording its content is swapped for a plain view: the preview draws the
input's box without its line.

A fixed list (windowed or not) keeps a dragged source that lies outside its layout
window realized and laid out as one extra row in core order, so the preview has
layout to paint; paint culls it like any row outside the viewport. A sticky list
admits it through the same admission set as its pins; a full admission keeps it out.
The first layout after the drag ends releases it with the other rows outside the
window. A source with no layout to paint (not realized, as an estimated row scrolled
out of its measured window or one in a windowed estimated list, never painted, layout
dirty, or not yet measured) previews as a placeholder: the selection fill at the
preview's opacity, at the source's latest painted size. No JS wait.

With no session the frame's only addition is one `Option` check after the tooltip;
frames record the same ops as before, and a drag adds only the gap line's quad to
the frame's own ops. `render_timing -- --drag-only` adds
`drag,fixed_20000_row_50,{quiet_frame,frame_with_preview}`: quiet frames of a fixed
20,000-row list whose dragged row is a 50-node subtree, before the drag and with the
pointer still during it. Tests: `tests/reorder.rs`.

## Reorder auto-scroll (DND-R6)

Auto-scroll has one mechanism with two clients, in `retained/autoscroll.rs`: the
text-selection drag of SEL-S6 and the reorder drag of DND-R4. Both use the same
speed (10 points per second per point of overshoot, from 40 to 2,400), the same
100 ms cap on one step, the same walk (innermost scroll container first, each axis
to the first container that can still move towards the pointer, stopping after the
nearest layer) and the same wheel path through `ScrollState::consume` and
`windowed_scrolled`. They differ only in the trigger zone. A selection triggers
beyond a viewport's edges (`Trigger::Beyond`), and its behaviour and tests are
unchanged. A reorder drop must land over the list, so its zone starts inside the
viewport (`Trigger::Band`): `min(32 pt, viewport / 4)` from each edge, with
overshoot measured from the band's inner edge, so it keeps growing past the edge.
The reorder walk starts at the list itself, because the list scrolls its own rows.
A selection's walk starts at its owner's parent.

A held move during a drag, and each frame's `reorder_frame`, run a dry pass that
starts or stops the drag's auto-scroll. Element prepaint advances it before layout
by the executor time since its previous frame, after checking that the session is
still valid, so the frame draws the new offsets. The same frame's `reorder_frame`
then finds the gap under the still pointer against those offsets and decides
whether auto-scroll goes on. Element paint requests the next animation frame while
it does. It stops when the pointer leaves the band, at the extent (the frame that
reaches it), and when the session ends: release, Escape, deactivation, any press,
and every commit-driven cancel. A windowed list asks JS for rows only through its
existing range requests, which the travel rule keeps coarse (one per five rows in
the test) and which pin the source as `drag`. Unmounted rows stay placeholders and
keep their space, and the gap and the drop come from logical geometry, so nothing
waits on JS.

With no session, a frame costs one more `Option` check in prepaint and one in paint
than before. The step and the dry pass stay out of line. `render_timing -- --drag-only`
adds `drag_frame` (a drawn frame of a drag with the pointer mid-list) and
`autoscroll_frame` (the same 16 ms later with the pointer 31 points into the bottom
band) for the fixed 20,000-row and windowed 100,000-row shapes. Tests:
`tests/reorder_autoscroll.rs`.

## Reorder review fixes (DND-FIX-K)

Plain Escape also cancels an armed press, before modal close handling, with both key
events still delivered. The shared reveal cancellation path clears a pending keyboard
reorder reveal on newer navigation, and window deactivation drops it too. A frame
refreshes the gap against its own recorded placements, after any rehover relayout and
before emitting. Changed feedback replaces the recording, so the clipped line and the
release agree after a commit relocates the list. The no-session frame keeps its check
count and per-node traversal; a drag pays one more recording only when a still drag's
feedback changes or cancels.

## System selection colours (SEL-COLOR)

Text selections fill with `NSColor.selectedTextBackgroundColor` when emphasised and
`unemphasizedSelectedTextBackgroundColor` otherwise, both resolved inside
`performAsCurrentDrawingAppearance` of the window's `effectiveAppearance` (light or
dark, Increase Contrast, accent) and converted to sRGB with their alpha kept.
`selection_colors.rs` owns this and uses only safe binding calls; there is no
`unsafe` and no notification observer. It resolves at `Surface::new`, before the
first frame, on GPUI's `observe_window_appearance` (its own subscription, not
H2a's throttled environment delivery) and on every window activation, because
accent and contrast change in System Settings while another app is in front. Only
a changed palette calls `cx.notify()`. The window closing drops the subscription
and the reader. A non-finite component or a failed conversion falls back that
member alone to the old translucent blue, as do non-macOS builds and GPUI's test
window.

List rows resolve `selectedContentBackgroundColor` and
`unemphasizedSelectedContentBackgroundColor` through the same reader. Outline
chevrons resolve `secondaryLabelColor` and `alternateSelectedControlTextColor` there
too. Each failed member falls back independently (blue backgrounds, grey ordinary
chevrons, white selected chevrons). The renderer keeps six `Copy` colours; paint only
reads them. No render, layout or paint path calls `AppKit`. Emphasis: a TextInput is active iff
the window is active, the surface holds GPUI focus and the input is the focus
target. Selectable Text is active iff the window is active, the surface holds GPUI
focus and no retained node is the focus target. A single-line TextInput hides its
selection highlight when it is not the focus target, matching AppKit NSTextField;
its range and edit revision are retained and refocusing shows the range again. A
multiline TextInput keeps drawing its unfocused range in the inactive colour,
matching NSTextView. Both draw the inactive colour while they remain the focus
target of an inactive window. The caret, input-method coordinates and edit routing
still follow focus. All three paths (Text, single-line, multiline input) multiply
the system alpha by the accumulated element opacity once; inputs previously omitted it. The reorder gap
line uses the active colour at alpha 1; the reorder preview's placeholder uses the
active colour at the preview opacity.

Tests use a counting `TestReader` global. GPUI's test window exposes its
appearance callback only inside GPUI at this pin, so tests call the method the
subscription calls. Whether the dynamic colours match NSTextView on screen across
accents, appearances and Increase Contrast can only be checked on a real display.

## Popover component (POP-1)

`Popover` (`packages/tansy/src/popover.ts`) is a JS-only wrapper over the v24 popover
layer; there is no wire or native change. It takes Menu's props (`anchor` as an element
or a window point, `visible` defaulting to false, `placement` of type `MenuPlacement`
defaulting to `"bottom-start"`, `offset`, `matchAnchorWidth`, `onRequestClose`, `style`
over a white bordered box with 12-point padding, `accessibilityLabel`) and arbitrary
children. The layer declares `navigation: "tab"`, so native gives it the Dialog role,
modal initial focus and Tab wrapping inside it; the layer View is not focusable, so
initial focus lands on its first control. Only an open popover mounts its layer, and
JS owns closing: `request_close` (Escape, an outside press, deactivation, a lost anchor)
only calls `onRequestClose`. Menu and Popover share `withAnchor` (the anchor View or
point) and `usePopoverLayer` (validation, declaration, root portal) in `menu.ts`; errors
name the component (`Popover placement must be …`). A Popover inside an open Popover
anchors inside the outer layer and is appended after it when it opens in a later
commit. Gallery card 31 shows a rename form. The production package grows by 1,007
minified bytes (236 gzip); the gallery heap peak grew from 19,864,584 to 19,917,544
allocator bytes.

## DisclosureGroup component (DISC-1)

`DisclosureGroup` is JS-only over Pressable and retained `hidden` content, with no
wire change. `title` accepts text or a React node; use `accessibilityLabel` when a
custom title needs a name. Use `expanded` with `onExpandedChange` for controlled
expansion, or `defaultExpanded` (false by default) for uncontrolled expansion;
combining `expanded` and `defaultExpanded` throws. `onExpandedChange` reports the
requested boolean in either mode. `disabled` removes header press and focus and dims
it. `style`, `headerStyle` and `contentStyle` style the group and its two wrappers.
`markStyle` (JSP-1) styles the ▸/▾ mark Text, named like RadioGroup's `labelStyle`.
Unset, the mark sends no style, as before, so it follows the system label colour
(v51). An app that draws its own light surface in Dark sets a colour there, as it
does on its title. Used, DisclosureGroup adds 316 B gzip (298 B before).
The header is one focusable button with a decorative text chevron and declared
`accessibilityState.expanded`; pointer, Space, Enter and assistive activation use
the native press path. Children always mount, even initially collapsed, and only
the content wrapper's `hidden` changes, retaining React state and native input text.
There is no lazy prop: one consistent lifetime makes state preservation predictable.
Animated height is out of scope. Gallery card 32 shows a retained draft and a disabled
group. At the pinned AccessKit macOS adapter, `expanded` is not mapped to platform
accessibility: VoiceOver does not announce expanded/collapsed even though the state
is present in the protocol and native semantic tree.

## Tabs component (LS-8, protocol v34)

`Tabs` is a JS composition of SegmentedControl and labelled `tabpanel` Views.
Its nonempty `items` array contains unique string `key`, string `title` and
optional `children`; keys preserve panel identity across reordering. The array
API follows SegmentedControl's values API while pairing each title with content.
`selectedKey` controls selection with `onSelectionChange`; `defaultSelectedKey`
initializes uncontrolled selection (otherwise the first item). Combining both
throws, as do duplicate keys and keys absent from the items. Removing the current
uncontrolled item falls back to the first remaining item.

The bar declares `tablist` and automatic horizontal wrapping focus navigation.
Native Left/Right and Home/End move focus and post the destination's press event;
JS handles the same selection request as pointer and assistive activation, with
no JS key handler. Native retains focus navigation while JS is busy; panel
switching waits for the JS commit. Tab exits the group without selecting.

Every panel takes its accessibility label from its title. Inactive panels stay
mounted with `hidden` by default, preserving React and native input state even
before their first selection. `unmountInactive` mounts only the selected panel,
dropping state when leaving it. `style`, `tabListStyle` and `panelStyle` style the
three wrapper levels; `accessibilityLabel` names the bar. No `controls` relation
is published in v1. Gallery card 33 includes a retained TextInput draft. Tests
cover schema-checked commits, selection requests, retained/unmounted state and
the `tabs-switch` golden; live VoiceOver and on-screen QA remain separate work.

## Native pointer list selection (LS-3, protocol v34)

Selectable lists handle primary item-row presses on the GPUI thread, without a JS
round trip. Plain clicks replace; Command toggles in multiple mode and replaces in
single mode; Shift extends from the anchor in multiple mode and replaces in single
mode. Consecutive Shift presses retain a bounded baseline, so shrinking removes the
previous extension while keeping unrelated selected ranges. Empty padding clears
only when `allow_empty`; removing the last selected row obeys the same policy.

An ordinary press on an already selected row of a multiple selection defers collapse
until release. Starting a reorder drag discards that deferred collapse. Double-clicks
use pinned GPUI `MouseDownEvent::click_count` (`interactive.rs:159`) and queue an ordered
`row_action` after the native snapshot. Control-primary and secondary presses keep
the existing context-menu route. Editing controls and declared control roles keep
their presses. Headers, decorations, hidden rows and unmounted placeholders never
become cursor endpoints.

`hit.rs::list_press_target` is shared with reorder: the topmost hit and ancestor walk,
then the scroll-container geometry fallback, honor the same modal and popover
occluders. Selection adds control-role exclusion; reorder retains its existing
editing-control exclusions and arms after selection on the same press.

Core `Tree::select_rows` enforces revision, canonical-range and aggregate bounds.
The renderer queues its resulting `SelectionChange` through the same focus-event
buffer used for slider/input delivery; the surface callback sends owned events to
its host. Batch `ChangeSet::selection_events` are queued after input and slider
replies, before renderer-derived focus events. Selection changes invalidate the
accessibility cache without changing tree revision. No JS engine type enters GPUI.

Gesture state and the enabled-list set are boxed behind an Option. With no selectable
list, press handling adds only the Option gate, with no hit query or allocation;
quiet frame paths are unchanged. Selection replacement, toggling and Shift extension
work on bounded canonical ranges, never logical-row expansion. The pointer regression
module in `tests/reorder.rs` uses production element dispatch and the deterministic
GPUI executor with no sleeps or JS responder.

## Keyboard list selection (LS-4, protocol v34)

When the selectable list View itself holds focus, native handles Up/Down (Left/Right
on a horizontal list). Each key-down, including repeats, moves to the next shown item
and selects only it. Without a cursor, forward enters at the first item and backward
at the last. Ends do not wrap. Shift in multiple mode extends or shrinks from the
anchor, preserving the baseline shared with pointer Shift gestures; an unavailable
anchor starts a new selection. Cmd+A in multiple mode selects one logical covering
range. Header, decoration and hidden rows remain unselected. Home/End and
PageUp/PageDown scroll the list only, preserving selection and both endpoints.

Focus inside row content keeps these keys. Menu routing and Option-arrow keyboard
reorder retain precedence. Native still delivers KeyDown/KeyUp, and queues selection
snapshots after KeyDown through the existing callback and selection channel, with no
JS responder or per-frame JS work.

The key path adds one cached focus flag check on ordinary targets. Core owns live
selection; the dispatcher lends mutable tree access just as pointer selection does.
A sparse retained `LogicalRows` item index excludes metadata nonitems and mounted
hidden rows. Commits filter through an ordered enabled-list registry before recording
candidates. Discovery uses core’s `list` invalidation flag, including row-space
initialization on created selectable lists, so ordinary creations need no tree lookup.
Unrelated nodes allocate no candidate entries and perform no selection
hashing or index work. Ordinary non-windowed row splices rewrite intersected chunks
and their neighbours; direct-row visibility changes edit only their indexed rows.
Core records only selectable-list child edge edits (the row and immediate neighbours)
in O(E) time and storage per commit; ordinary parents and non-selectable lists do no
new tracking. Selection refresh groups those edges and list splices once per commit,
in expected O(E + S) work, instead of rescanning the commit for each edited list.
Pure visibility edits perform no identity checks. Changed edges are checked against
the splice map; surviving rows must retain both the mapped parent and adjacency.
For C chunks, S splices, D changed rows/edges and K removed chunks, work is
O((S + D + K) log² C) amortized with bounded dense-chunk work, plus
O((S + D) log(S + 1)) coordinate checks, rather than rebuilding
O((H + M) log(H + M)) exclusions for H metadata entries and M mounted rows.
Full rebuilds remain for creation/configuration changes, windowed mount/row-space
rebinding (unchanged identities may acquire different hidden-row coordinates without
splices), and splices with stationary metadata (metadata names final coordinates,
whereas the retained exclusions would shift). Identity rebindings that contradict
the splice coordinates also rebuild. These fallbacks sort/deduplicate only
metadata and mounted children, never the unmounted logical population.
Keys use bounded rank/select queries, O(log n) plus bounded dense-chunk work;
snapshot and Shift-baseline work is O(selection ranges), capped by core. Sparse item
storage remains separate from selection ranges. Unmounted rows have layout's default
placeholder visibility.

Cursor reveal uses the existing fixed/measured prefix geometry and sticky-header
reveal rule, including an unmounted cursor. It preserves focus on the list and moves
the native viewport, so the next ordinary list-range request covers the placeholder.
Tests use the GPUI executor with no sleeps or JS responder, including row 99,999,
menu/reorder precedence and 100k rows with 50k hidden rows plus 25k headers.

## List selection accessibility (LS-6, protocol v34)

A list that declares `selection` publishes `ListBox` unless it declares a role; any
other list stays `List`. macOS maps ListBox to AXList
(`accesskit_macos-0.26.3/src/node.rs:132`), and because ListBox is a container with
selectable children (`accesskit_consumer-0.38.0/src/node.rs:921`), the adapter answers
AXRows, AXSelectedRows and AXSelectedChildren from its item-like children
(`accesskit_macos-0.26.3/src/node.rs:434`, `:1079`, `:1095`;
`accesskit_consumer-0.38.0/src/node.rs:1036`). `multiple` mode sets `multiselectable`
on whatever role the list publishes. The pinned macOS adapter never reads it; AT-SPI
and UIA do.

Every published item row (realized, published without layout, or an unmounted
placeholder) carries `selected: Some(bool)` from `Tree::list_selection`, which
replaces any declared `accessibilityState.selected` on that row. Header and decoration
rows get neither `selected` nor the selecting Click, and rows of a list without
selection are unchanged. The adapter reports `isAccessibilitySelected` only for an
item-like node whose `selected` is set and that is not disabled
(`accesskit_macos-0.26.3/src/node.rs:1030`; `accesskit_consumer-0.38.0/src/node.rs:603`).
`size_of_set` and `position_in_set` do not change. Rows stay `ListItem`, which macOS
publishes as AXGroup (`node.rs:48`).

Item rows advertise Click. `setAccessibilitySelected:` and `accessibilityPerformPick`
both send Click, without data and only to a clickable, item-like, selectable node
(`accesskit_macos-0.26.3/src/node.rs:1041`, `:1112`, gated at `:1251`), so native
cannot tell "add" from "replace". A Click on a shown item row, or on a placeholder of
an unmounted shown item row, acts as a plain click (`retained/a11y/actions.rs`,
`plain_select`). If the row, or an ancestor up to the list, can take focus, focus
moves as a pointer press would move it. Otherwise focus stays where it is, so an
assistive Click never clears focus. Then `Tree::select_rows` selects that row alone,
with the anchor and cursor on it, and `selection_change` (`sync: false`) is posted
after any blur and focus events. A row that also has `press` gets its press after
that, as a pointer release follows press-down. Selecting the row that is already the
whole selection changes nothing and posts nothing. A placeholder Click names the row
space of the frame that published it. Like a placeholder ScrollIntoView, it cannot
detect a later commit that moved rows under that index. LS-3's pointer selection and
this Click share one rule; whichever lands second should call the other's entry point.

While the list View is the focus target and its cursor is a published, shown item row,
that row is the snapshot's focus. The host's `active_descendant` names it instead of
the list. The consumer resolves focus one level deep: the tree focus is GPUI's host,
and the focus is the host's active descendant
(`accesskit_consumer-0.38.0/src/tree.rs:544`; `node.rs:75`). So the active descendant
must sit on the host, and setting it on the list would change nothing. When the cursor
moves, the consumer raises focus-moved (consumer test
`focus_moved_when_active_descendant_changes`, `tree.rs:3079`). A mounted cursor row
outside the window is published anyway, as a row holding focus is, and the list's clip
is waived (workaround 13). An unmounted cursor row of a windowed list is published as
the focused placeholder only inside the window. Outside the window it is not published,
and the list itself stays the focus. Focus anywhere else ends this.

Cost: a list without `selection` pays one `Tree::list_selection` lookup per snapshot
build. `RowSemantics` gains a `Copy` field, and nothing is allocated per row. A
selectable list adds one logical-row lookup and one O(log ranges) membership test per
published item row, per build. Nothing runs per frame. A selection-only commit is a
live `NodeChange` with `selection()` set, and like every live change it sets
`a11y_dirty` in `Renderer::apply`. A native change through `Tree::select_rows` changes
neither the tree revision nor the layout, so it calls
`Renderer::a11y_selection_changed`. Either way the next frame does exactly what any
changed node costs: one fresh snapshot build (the published rows, never the row
count). The first quiet frame after it builds the cached copy, and later quiet frames
reuse it. Every caller of `Tree::select_rows` must call `a11y_selection_changed`.

Probe (macOS 26, packaged release runner at this pin, a single-mode `List` of 30 rows,
2026-11-14). It is the §13 key-window probe with an active descendant, run on a fresh
launch before any activation change. The list read AXRole AXList, and AXRows returned
the 10 published rows. AXFocused=true on the list returned success. AXSelected=true on
"Row 3" returned success. AXSelectedRows and AXSelectedChildren then returned
["Row 3"], that row read AXSelected true, and AXSelectedRowsChanged arrived. As §13
predicts, nothing read AXFocused true before the key cycle: not the list, not the row.
After Finder was made frontmost and the app frontmost again, "Row 3" read AXFocused
true and AXFocusedUIElementChanged arrived for it. AXSelected=true on "Row 5", then
AXPress on "Row 7", each moved the selection, AXFocused and AXFocusedUIElementChanged
to that row, each with an AXSelectedRowsChanged. The application's AXFocusedUIElement
stayed the AXWindow throughout, as §13 records. Active-descendant focus therefore
works through the adapter once it knows the view is focused. The first-key-window
caveat and the AXFocusedUIElement caveat are unchanged. VoiceOver speech was not
checked.

## Reorder preview follow-ups (DND-R5b)

**Text inputs in the preview.** A preview recording takes the frame's per-node loop
with a `preview` flag on its traversal, read only by `record_input`. There a text
input records nothing into its own state: the in-place frame's placement, shaping,
scroll offset and input-method geometry are left exactly as that frame recorded them.
Instead `InputState::preview_rows` draws what the input shows in place, at the
preview's content box and opacity. A single-line input draws its shaped text (or
placeholder) at its own horizontal offset. A multiline input draws the rows its latest
recording placed (text or placeholder), moved by the content box's travel, so rows the
list clipped in place are missing from the preview too. No caret, selection or
composition underline is drawn. GPUI keeps a shaped line's run colours and the
element opacity private at this pin, and a shaping bakes its opacity into the run
colour, so each row is shaped again with the preview's colour. GPUI's line layout
cache returns the layout from the frame before, so that is a hash lookup, not a
reshape. An input that no recording has reached yet has nothing to draw and shows
only its box. The rows live in the preview's own buffers; a frame's buffers never hold
any.

**Estimated lists keep the source.** A measured list, windowed or not, keeps a dragged
source that lies outside its layout window as one extra ready row, as fixed lists do:
`keep_measured_reorder_source` runs out of line after the candidate loop of
`place_window_rows` and `place_windowed_rows`, behind one `Option` check per
placement. It keeps a source only while it is realized, visible, measured (and
remembered, in a windowed list), laid out and admitted. Such a source is never
remeasured outside the window, because that would put it in the cached candidate
order. A restyle that takes its measurement or layout releases it with the other rows,
and it then previews as a placeholder. The first placement after the drag ends
releases it.

**Dim under an opacity transition.** The in-place 0.4 dim used to scale the source's
target opacity, which a running transition then mixed towards (and stored as its shown
value). Now a source with a transition in flight keeps its target, and
`Animations::dim_transitioning` scales only the displayed value for that one recording,
in the transitioning path (one `Option` check per transitioning node). A source without
a transition is dimmed by scaling its target, as before. So the source shows 0.4 times
the animated value, and the tween's own value stays undimmed.

**The per-node paint loop keeps one shape.** With R5b, rustc's codegen-unit
grouping changed which helpers LLVM inlined into `paint::drain`: at the default 16
units it inlined `slider::quads` and called `Animations::path`, and at 8 units it did
the reverse. A no-change frame of 5k–20k siblings ran 5–10% slower than before R5b
in the first grouping and level in the second. So the loop's callees in other modules now carry explicit attributes: the
`Nodes` and `Interest` accessors are `#[inline]`, and `slider::quads`,
`Animations::path`, `HitIndex::{push, occlude, push_scroller}` and
`InputState::record` are `#[inline(never)]`. `drain` then makes the same calls at 8, 16
and 32 units, and that frame runs 4–8% faster than before R5b at each. None of them is
`#[cold]`: marking the rare ones cold made that frame 13–17% slower.

**A held move always repaints.** Earlier, a held move during a drag asked for a frame
only when the gap or auto-scroll changed, so the preview did not follow a move within
one gap. Any travel now asks for a frame.

Tests (`tests/reorder.rs`): single-line and multiline preview text at the pointer's
travel and 0.75 opacity, with the input's painted origin, content box and IME rectangle
unchanged during and after the drag. An estimated and a windowed estimated source
scrolled out stays realized and previews in full, then is released after a drop or an
Escape. A restyled off-window source previews as a placeholder. A row fading its
opacity during a drag shows 0.4 × and 0.75 × the animated value, and the undimmed value
after the drop.

## SplitView component (SV-6, protocol v35)

`SplitView` renders a View carrying `split`; each `SplitView.Pane` renders a View
carrying `split_pane`. Both default `overflow: "hidden"`. Native owns every live size
(see the protocol's Version 35 section); JS declares ranges and initial state and
sends commands. Declarations are canonical: fields equal to the wire default are
omitted, so the default split is `{}` and an equal render sends no patch.
`defaultSize` and `defaultCollapsed` (or an initial `collapsed`) are read on mount
only, and later changes send nothing. A changed range, priority or flag patches the
whole `split_pane`, carrying the mount-time initial state that native retains. The
default divider colour follows `useColorScheme()`: 15% black, the wire default, or
15% white when dark, so a scheme change patches `split`.

The split subscribes to `split_change` when `onPanesChange` is set or any Pane under
it has `onCollapsedChange`. Panes register that interest through a context the split
provides, so a Pane rendered by a wrapper component, a fragment or a condition
subscribes too; a change in the interest set patches `split` in the next commit
(SV-7a). Routing ignores a snapshot for a node that is no longer a split View. The renderer routes each
snapshot to the split View, including while it is hidden. For every listed node that
is a pane of this split it records the pane's state under its `id` and updates the
pane's observed collapsed state, then calls `onCollapsedChange` for each pane whose
state differs from the last one observed, then `onPanesChange(panes, {active})`.
Unknown nodes, the split itself and grandchildren are skipped. `panes` has a null
prototype, so any string id is an own key.

`collapsed` is command-on-change, not control. When the prop changes to a value that
differs from the last observed state, the pane sends one
`set_split_pane {collapsed}` and records that value as observed. Observed state is
the later of the last native report and the last JS command. A purely reported
state would go stale on an unsubscribed split and drop a later command, and this
rule also keeps a command's own echo from calling `onCollapsedChange`. Ref methods
(`setPaneSize`, `setPaneCollapsed`, `togglePane`) use the List scroll mailbox
pattern: a call merges into a per-pane pending command and re-renders a null child,
whose insertion effect forwards it at commit. The emitter merges every command for
one pane in a batch, including a prop change in the same commit, into one
`set_split_pane` after the batch's creates and patches, because core rejects a
second request (`split_request`). Ref commands are always sent, even when equal to
the observed state, because that state can be stale. An unknown id warns and sends
nothing, and a command for a pane destroyed before its commit is dropped.

Props are validated during render, so invalid ones throw before a batch exists:
direction, thickness `0..=64`, hex colour, sizes `0..=2^24`, `maxSize >= minSize`,
integer priority `1..=999`, booleans, a nonempty `id`, and not both `collapsed` and
`defaultCollapsed`. Development builds warn about duplicate pane ids and about
main-axis sizing styles that native overrides (`width`/`height` along the split,
their min and max, and the flex keys). The component imports only React and the
reconciler host. There is no gallery card yet (SV-7), and native layout, drag and
events arrive in SV-3 to SV-5. The `split-view` reconciler golden is applied by the
core golden runner.

## Split pane layout (SV-3)

Split Views keep native pane sizes in `tansy-core`, keyed by pane identity. The
retained renderer registers split containers and overrides their direction and
divider gap in Taffy. Visible, in-flow children use the stored size as their flex
basis, the pane's declared minimum and maximum, and zero main-axis margins. Their
cross-axis styles remain effective. Hidden and collapsed children are detached
while retaining their layout nodes and stored return sizes; absolute children are
overlays and do not participate in split distribution.

Unresolved panes share remaining space equally. Otherwise the lowest holding
priority absorbs a resize in proportion to stored sizes. Commands and newly
revealed panes form the last tier, preserving their requested or return size while
siblings absorb the change. When a tier reaches its limits, resolution freezes it
at Taffy's result and promotes the next tier. All splits, including nested ones,
share at most three additional root computes per frame; paint-time layout retries
share that budget. Remaining tiers continue on the next animation frame.

Readback updates native state without changing the tree revision. It does not
rewrite Taffy bases in a steady frame: the same layout inputs keep the same cached
result, with no restyle, layout write or additional compute. Input changes rebase
from native state before layout, so nested splits can resize together. Ordinary
trees take one empty-registry branch at the layout entry. Split work is kept cold
and out of line; deterministic `split_computes` counters track promotion cost.

This stage supplies layout and concealment only. Divider visuals, pointer drags,
split events and synthetic accessibility splitters belong to subsequent stages.

## Split dividers and drags (SV-4)

Each frame paints a split's dividers after its panes: one per gap between two
consecutive in-flow panes, filled with `divider_color` at the split's accumulated
opacity under the clip its children inherit. A zero thickness or a transparent
colour paints nothing. Over each divider the frame records an occluding pointer band
at least 7 points wide, centred on the gap and spanning the content box. It lies above
the panes and below anything painted later, including popovers and modals. A collapsed
first or last pane leaves an unpainted band of the same width at the content edge.
That band is a grip that drags the pane back out. A collapsed middle pane has none.

A primary press on a band starts a native drag before the press would focus, press,
select a list row, start a text selection or arm a reorder, so it does none of these.
The press changes no size. Each move resizes only the two panes on either side, which
keep their combined span, and clamps to both panes' minimums and maximums. A
collapsible pane collapses once it would be under half its minimum, keeping its
stored size to return to, and the other pane takes the whole span up to its maximum.
Coming back past that point within the same drag restores it at its minimum. Moves
write native pane state and pin the two panes, so the next frame's layout keeps them
rigid and any container resize goes to the other panes. Nothing runs in JS.

Any button release ends the drag and records that the split owes a final
`active: false` snapshot; events are posted from SV-5. A move without the primary
button, a press while a drag is held and the cancel-held-press path (window
deactivation, alert sheets) end it the same way. A commit that destroys, detaches or
hides the split or either pane, removes the split declaration or resets a pane ends
it silently.

A row split's band shows `ResizeLeftRight`, or `ResizeRight` and `ResizeLeft` when the
divider is at its minimum or maximum position. A column split's shows `ResizeUpDown`,
`ResizeDown` and `ResizeUp`. A collapsible pane is never at that limit, because the
divider can still move to collapse it. While a drag is held the cursor is requested
window-wide, so it stays the drag's cursor over other content.

Paint adds no per-node test. A split container carries a node flag that shares one
mask test with the slider flag the loop already checked, and both are handled out
of line. With no split, pointer moves and presses pay one empty-registry check.
Cursor resolution pays one check per frame, and a release pays one check of the held
drag. With splits, each split container does one map lookup, and each frame resolves
the divider under the pointer once. The paint loop's speed depends on how the
compiler lays it out, not only on the work it does. A separate per-node split test,
or a call that takes the loop's per-node record by reference, cost every node 5–25%
in release builds, even in windows with no split.

## Primary presses without a focus destination

An ordinary primary press preserves both the current focus target and focus-visible
state when no eligible hit ancestor accepts focus. Empty background, hover-only Views
and nonfocusable press targets therefore emit no Blur/Focus and do not restyle the
retained focus. The last input modality still becomes Pointer, and pending Tab traversal
and focus reveal are cancelled. An eligible ancestor still accepts focus normally.

Two native selection gestures explicitly take the responder: a valid selectable-Text
start without an eligible hit ancestor clears retained focus, allowing Text Copy,
Select All and active emphasis; a selectable-list row or background found only by
geometry focuses its eligible list. Eligible hit ancestors win, and an ineligible list
preserves the prior focus. Invalid or occluded Text hits never take the responder.

Modal restoration, explicit accessibility Blur, focus invalidation, context presses,
popover dismissal, and divider drags retain their existing rules. Ordinary presses
still settle composition before dispatch. SearchField cancel now keeps the field's
focus and edit routing. Apps that used background-click Blur to commit edits must use
an explicit commit action or a move to an eligible responder instead. This is a native
policy change with no new wire prop, protocol version or JS focus round trip.

## Split events and accessibility (SV-5)

`split_change` is posted from the end of each layout's split resolution, not from the
pointer or action handlers. Each split keeps the snapshot it last observed: its panes
in child order as `{node, size, collapsed}`, where a collapsed pane reports the size it
returns to and hidden children and absolute overlays are not panes. A shown split
posts one snapshot when the pane list, a collapsed state or a size (by more than
0.01 pt) differs from that observation. Drag moves, container and window resizes,
`set_split_pane` requests that change something, collapse, hide and unhide all reach
it this way. Moves between two frames therefore post one snapshot with the last
move's sizes, and the transport's latest channel keeps only the newest value per
(split, `split`) until JS reads it.

`active` is true while a pointer drag on the split is held. The frame after a release
posts the final `active: false` snapshot even when nothing changed. A move and the
release before one frame post that final snapshot only.

Some cases post nothing:

- The first resolution of a split. JS knows what it declared.
- A split that does not subscribe. It still updates its observation, so subscribing
  later posts nothing until something changes.
- A request that changes nothing.
- A hidden or detached split. A release snapshot it owed is dropped, not deferred.
  Destroying a split retires its channel through `ChangeSet::retired_channels`, so
  values the transport still holds are dropped too.

Steady frames compare in place and allocate nothing. The cost is O(children) per
registered split per layout, beside the resolution that already reads every pane.

Accessibility publishes each divider between two in-flow panes as a synthetic
`Splitter` node, keyed by (split, divider ordinal) in its own hash domain. It sits
between its panes in the split's published children: pane 0, divider 0, pane 1 and
so on. Grips publish nothing, because their collapsed pane is concealed. Each
divider has:

- Bounds: its pointer band.
- Orientation: vertical in a row split, horizontal in a column split.
- Value: its position in points from the content-box start.
- Minimum and maximum: the positions a drag could reach without collapsing either pane.

Increment and Decrement move it 10 pt toward the end or the start. `SetValue` moves
it to a position. Each runs the drag arithmetic once with both panes pinned, clamps
to both panes' limits and never collapses either one. The next resolution posts one
`split_change` with `active: false`. A request is a no-op in these cases:

- the split is not shown, actionable or painted in the latest frame;
- the ordinal is beyond its current dividers;
- a pane beside the divider is no longer an in-flow child with native state;
- the target is not finite.

Click and Focus are consumed on a divider, so GPUI's fallback cannot synthesize a
press that would start a drag. A stored size change marks published values stale
rather than forcing a rebuild. A quiet frame then rewrites divider values in place,
as it does for sliders. A drag or resize also moves geometry, so its frame rebuilds
through the layout generation anyway.

## Outline structural keyboard intents (O-N1, protocol v36)

While the selectable outline List View itself holds focus, Right and Left post
ordered `disclosure` intents for its current cursor and rows revision. Option sets
`recursive`; Command, Shift, Control and Function suppress this structural default.
Up/Down, Shift navigation and Cmd+A retain list selection behavior. Enter and row
content double-click retain their ordinary actions. A focused embedded input, slider,
selectable Text or button keeps its keys. Inactive windows, blocking scopes, menus
and a held reorder take precedence. Repeated key-downs each post one intent; key-up
posts none. Key events still reach the normal observational application route.

No cursor posts nothing. A declared mounted leaf suppresses Right; a collapsed
level-one row suppresses ordinary Left. Option-Left on a collapsed expandable root
still requests recursive collapse, since hidden descendants can retain expansion.
A placeholder or mounted wrapper without an outline declaration has unknown
structure and posts either directional intent. Native never guesses its parent or
children and never changes rows or expansion itself. Disclosure and structural
navigation may wait for JS; receivers must discard obsolete row revisions.

`outline.rs` retains declarations by mounted wrapper identity. Creation, destruction
and the shared `NodeChange::outline_row()`/split bit update only affected entries;
the shared bit triggers a declaration re-read rather than implying an outline change.
Core sets that bit for created nodes with a final outline declaration using its
existing creation slot read. Ordinary creates have no bit and cause zero outline
view reads, including a 20,000-row plain List mount and middle insertion.
Existing list indices handle sibling edits and splices. Key handling translates the
cursor through core's at-most-sixteen mounted runs to that existing mounted index,
so mount rebinding needs no outline scan or coordinate rewrite. Storage is O(mounted
declarations), with no placeholder allocation, frame hook, paint or layout change.

Scroll anchoring after a collapse (O-Q1b). When a commit removes the anchor row of
an outline list, the fallback is the nearest positive surviving row before the
anchor: the branch, for a collapse, or the row before a deleted subtree. That row
keeps its old screen start if the start was in the viewport. Otherwise it is pinned
to the leading edge, so the user still sees the branch they collapsed. The generic
list fallback keeps the next survivor at its old screen start instead. After a
100k-row collapse, that start is 2,000,000 points down, and the viewport would land
100k rows away from the branch. The generic rule still applies when no row before
the anchor survives, to plain lists, to surviving anchors and to hidden anchors. It
also applies to an anchor that moved in a mounted list. A windowed list receives a
move as a removal plus an insertion, so a moved anchor counts as removed there.
`list_anchor::Shape` carries `list.outline` into the restore: `update_windowed`
passes it to `restore_edited`, and `layout_list` passes it to the identity restore,
read from the list's props as `list_geometry` reads them. There is no lookup per
created node. The cost does not change: the same walk tries the two sides in the
other order, which is O((S + M)(log S + log C + 64)) for windowed rows and the
existing O(n) pass for mounted rows. The captured anchor is the row at the leading
edge, so a row before it always starts above the viewport, and in the renderer the
rule always pins. Only a hand-built position reaches the in-view case, and a unit
test covers it.

Selection snapshots and disclosure use the existing focus-event buffer and surface
callback in insertion order. The existing host transport seals pending latest
selection before each ordered event, including disclosure; refusal drops the event
under the existing capacity or sealed-state budget without retrying in render.
No new channel, queue capacity or delivery mechanism is added. Pointer chrome and
accessibility disclosure are separate stages.

## Outline accessibility schema (O-A1, protocol v36)

An outline List (`list.outline: true`) publishes `Tree` instead of `ListBox`, unless
it declares a role, and its item rows publish `TreeItem` instead of `ListItem`. Core
rejects row metadata on an outline list, so every row is an item row. macOS maps Tree
to AXOutline and TreeItem to AXRow with the AXOutlineRow subrole
(`accesskit_macos-0.26.3/src/node.rs:174`, `:50`, `:281`). The consumer treats Tree as
a container with selectable children and TreeItem as item-like
(`accesskit_consumer-0.38.0/src/node.rs:935`, `:913`), so AXRows, AXSelectedRows,
`multiselectable`, per-row `selected`, the selecting Click and the cursor row as the
host's active descendant work exactly as LS-6 describes. No wire field or Tansy role
name was added.

A mounted item row, realized or published without layout, whose outline declaration
is in O-N1's identity-keyed cache publishes `level` (one-based, `Node::set_level`,
`accesskit-0.24.1/src/lib.rs:1999`). An expandable row also publishes
`expanded: Some(state)` (`Node::set_expanded`, `lib.rs:2122`). A leaf's `expanded` is
absent, not `false`, because `false` means a collapsed branch. These values replace
any declared `accessibilityState.expanded` on that row. A placeholder or a mounted
wrapper without a declaration publishes neither, because native does not know its
structure. A placeholder stays busy and keeps LS-6's Click and ScrollIntoView. Rows
are named as before, by the declared label or else the bounded row summary. Structure
is never put into the label.

An expandable mounted row advertises and listens for `Action::Expand` and
`Action::Collapse` (`lib.rs:296`–`297`). A request revalidates as every action does
(`a11y/actions.rs`): the row must be live, shown, in the focus scope and not
accessibility-hidden. It must also still be a direct row of an outline list, still
declare itself expandable, and sit inside the current row space. It then posts one
ordered `disclosure` intent on the list: `expand` or `collapse`, `recursive: false`,
`input: accessibility`, the current `rows_revision`, and the row's current logical
index. Posting goes through O-N1's path (`Renderer::post_disclosure`, the focus event
buffer), so the intent is ordered with key intents. The intent is posted whatever the
declared state is: it names a desired state, and the declaration can lag a disclosure
JS has already applied. Leaves, undeclared wrappers, placeholders, the list itself and
stale, destroyed or hidden targets do nothing. A row whose declaration changes from
branch to leaf stops taking disclosure at once. Neither action moves focus or
selection.

Cost: a non-outline list does no extra work. An outline list does one hash lookup per
published mounted row per snapshot build. Publication stays the bounded set LS-6
publishes (viewport, neighbours, cursor row, pin). A declaration patch is an ordinary
live change. It sets `a11y_dirty`, so the next frame does one snapshot build of those
published rows, and the consumer sees only that row's node change.

Platform gap: the pinned macOS adapter maps none of this. It has no expanded state,
no level or AXDisclosureLevel, no AXDisclosing, no disclosed-row relations and no
Expand/Collapse selectors (design §1.3), so macOS VoiceOver will not see expanded
state or level until accesskit_macos is patched. The schema is ready for that patch.
AT-SPI and UIA consumers read the same schema. The consumer's
`supports_expand_collapse` is true for every TreeItem, leaves included
(`accesskit_consumer-0.38.0/src/node.rs:644`); that is the consumer's policy, and the
actions above refuse a leaf. VoiceOver, Accessibility Inspector and AT-SPI/UIA were
not exercised. Only consumer-side tree assertions were run.

## Redraw requests at native state changes

Every native state change that affects pixels requests a frame from the main thread
at the point of change. Notify the Surface entity (or refresh its window) outside
render, layout and paint; never wait for JS or for another input event.

The redraw audit at `61076ae` found existing requests for accepted JS batches,
accessibility actions and focus, pointer/drag release, animation frames, modal and
tooltip deadlines, selection colour/appearance updates, activation and alert completion.
Deterministic tests observe the resulting frames without follow-up input. GPUI's
pinned macOS frame source wakes on invalidation and draws/presents dirty windows.
Headless draws do not establish compositor presentation or screenshot freshness;
the gallery's reported stale captures still require an on-screen re-check.

## Native list selection paint (LS-5, protocol v34)

A selectable list with `highlight: "native"` records a radius-6 rounded fill at each
selected item row's border box, underneath the row subtrees and inside the list's
content mask. Hidden rows, headers and decorations are excluded. The viewport rows
and their immediate neighbours use the same retained geometry as accessibility;
unmounted rows use native placeholder geometry, so Cmd+A needs no JS mount. A
single binary search starts the selection-range cursor, which then advances with
logical row order: O(viewport rows + intersecting selection ranges) selection work,
without expanding ranges into indices. Geometry retains the existing list index
lookup costs. `highlight: "none"` suppresses these fills, independently of overlays.
The system palette cached by SEL-COLOR supplies the content-selection pair
(`selectedContentBackgroundColor` / `unemphasizedSelectedContentBackgroundColor`),
independently of the text-selection pair. The list is emphasized
while its View or a descendant holds retained focus, the window is active and the
surface holds GPUI focus; otherwise it uses the inactive colour.

`selected_style` participates in effective styles and text fields after focus,
hover and pressed overlays, before `drop_style`. Only an emphasized selected row
activates it. A side table holds overlay nodes, their nearest list row and ancestor
paths. Commits rebuild ownership for affected rows; stored paths also find the old
row of a moved or destroyed subtree. Nested lists stop the outer ownership walk.
Native selection changes and focus/activation changes compare per-list stamps
before visiting overlay rows, and restyle only rows whose active state changed.
Quiet frames compare stamps, with no row walk or allocation. Colour-only changes
refresh decoration or paragraph runs without layout writes. Layout fields queue
style conversion and invalidate that row's measurement, like other overlays.
Inline Text uses its paragraph's rebuild path. Cursor declarations gain hover
interest and refresh on selection and declaration removal.

**Focus-group cells (protocol v49, DP-FIX-2a).** The side table's rows have an owner,
`RowOwner::List` or `RowOwner::Group` (`retained/nodes.rs`). `selected_row` and
`owned_row` (`retained/list_selection.rs`) take the nearer of a list row and a focus
group's direct child. The ownership walk stops at nested lists and nested groups.
A group row is selected when the cell declares accessibility `selected: true` and
`owner_emphasized` holds: `focus.target` is the group or inside it, the window is
active and the surface holds GPUI focus. That is the list rule without the ComboBox
popup term. Emphasis uses the focus target, not `shows_ring_on`, so a day focused by
a click still goes accent. A group's stamp is its emphasis alone. Its selection
changes only through commits: an `accessibility` change on a group's child, or a
`focus_group` change, which touches the group's children and counts as structural for
stored ancestor paths. A rebuilt row invalidates only its own owner's stamp (before
v49 any touched row cleared every stamp), so a touched group cell never makes a list
re-check its rows.

Two gates keep trees that never declare the overlay at zero cost.
`SelectionStyles::declared` stays false until a commit creates or patches a
`selected_style`. Until then `commit_selection_styles` returns after one flag test
per change. `layout` calls `sync_selection_styles` only while the table has rows;
before v49 it called it only while a selectable list existed. Window activation
already notifies the surface, so deactivation repaints without a list present.
Windowed tests: `tests/group_selected_style.rs`.

Paint preparation runs once per list. The existing out-of-line `queue_sticky` list
hook records the prepared fills; the per-node `drain` loop gains no new call or
branch. New paint helpers use `#[inline(never)]`, without `#[cold]`.

`render_timing --selection-only` includes quiet frames before and after Cmd+A on a
100k windowed list and a 5k fixed list, plus native Cmd+A dispatch time. Dispatch
excludes its resulting frame, as `Headless::timed_key_down` does. The fixtures have
empty row Views and a 400-point viewport; a click collapses selection between
samples without scrolling. See the LS-5 report for measured costs and the design's
3% frame-overhead target, which these fixtures currently exceed.

Headless tests in `tests/list_selection_paint.rs` cover the range cursor, native
placeholder fills and radius, system palette/emphasis, no-highlight mode, header
and hidden-row exclusion, View/Text/inline overlays, colour-only versus layout
work, active-overlay replacement/removal, untouched ownership tables, overlay
precedence and selected cursors. All use GPUI's test executor; no sleeps or JS
responder are involved. Screen comparison and VoiceOver remain LS-9 work.

LS-5b keeps highlight, viewport-row and windowed-rank buffers across recordings;
clearing a selection preserves their capacities. A surface without selectable
lists skips preparation and selected-style synchronization at their frame-entry
registry checks; both helpers are explicitly out of line. Highlight storage is
outside `Traversal`, and preparation is explicitly out of line, preserving the
per-node loop's call structure. Quiet selected frames reuse prepared boxes;
core revision, layout generation, row-island layout writes, selection/row-space
revisions, logical scroll offset and palette colour invalidate them. Quad colour
conversion runs once per list recording, with each row's radius clamped separately.
The benchmark also includes `_realistic` list shapes, with a label Text, secondary
Text and 12-point icon View per row. Buffer-capacity and preparation counters test
steady recordings, forced re-recordings, clear/reselect and cache invalidation.

## Node-keyed hashing on the list commit path (GPUI-NODEHASH)

The list commit path keys its tables with core's `NodeMap` / `NodeSet` (`NodeIdState`),
not std's `RandomState`: `RowIndex` positions, the renderer's `list_indices`,
`windowed_lists`, `list_restores` and `estimated_lists`, a windowed list's mounted
`identities`, and the node arena's identity map (`Nodes::ids`). Keys stay random per
table because bundles choose node ids. std's `SipHash` is fast only when LLVM inlines its
generic byte-slice code into each lookup, and unrelated code that shares the
instantiation can flip that choice; `NodeIdState` hashes the one word a `NodeId` writes
with straight-line code, so an O(n) rebuild costs the same whether or not it inlines.
`rebuild_list_index` also looks up the list's windowed state once per rebuild instead of
once per row. Other node-keyed tables in tansy-gpui still use std hashing; convert one
when a profile shows it per row.

## Sheet lifecycle and blocking (SH-2)

Sheet declarations share the modal visual lifetime executor and the topmost blocking
scope. Entry starts on first draw and completes after 250 ms ease-out; exit starts
at apply with a 200 ms ease-in deadline. The existing surface timer posts dismissal
without drawing and notifies the surface to remove the exit image. Reduce motion
snaps, reopen cancels dismissal, detach/destroy cancel the lifetime, and mounting
closed emits neither lifecycle event. Focus closes at apply and follows the existing
initial-focus, Tab wrapping and return-chain rules. Closed sheets also invalidate
popover anchors and are excluded from visibility and focus traversal.

The cold layer sample supplies panel opacity `shown`, centre scale
`0.95 + 0.05 * shown`, backdrop multiplier `shown`, zero translation and full-window
occlusion. Ordinary-node dispatch is unchanged. SH-3 owns centred placement and
applying scale/backdrop painting; SH-2 adds no layout or paint implementation.
`record_node` already consumes sample opacity and records the full-viewport
occluder from `occludes`; `inherited_opacity` also reads the motion sample for list
rows. SH-3 must preserve both consumers and the stationary full-window input barrier.

Escape and platform-period cancel the topmost blocking modal, sheet or popover,
after its focused node's key-down. Shift is allowed; repeat, Control, Alt and
function modifiers suppress the request. Platform-period requires the platform
modifier and Escape forbids it. Reorder sessions suppress layer cancellation.
A consumed cancel key takes precedence over app menu shortcuts while a blocking
layer exists. Outside presses and deactivation do not request a sheet's dismissal.

## Sheet layout, placement and paint (SH-3)

The sheet layer View is the panel. `layout::sheet_style` takes it out of root flex flow
like a popover (absolute, auto insets, zero margin, no grow or shrink, auto basis, no
`align_self`) and caps its maximum size to the window minus `SHEET_MARGIN` (20 points) on
every side. A declared width, height and minimum are honoured; a declared maximum
(a percentage resolves against the window) is lowered to the cap. Declared margins,
insets and position are ignored. The cap uses the window size the frame lays out at,
which `prepare_sheet_layout` records before styles are converted; a size change restyles
every sheet, so a resize costs the one compute the new size needs anyway.

Placement is native and follows the SH-0 measurement of macOS 26 sheets, not the
design's titlebar attachment: `sheet::place` centres the laid-out border box in the
window content area on both axes, never closer than the margin to the top or left
edge, rounded to whole device pixels. It runs every frame from the current layout, so a
resize re-places the panel in that frame, with no JS and no continuation frame. A panel
whose declared minimum exceeds the cap starts at the margin. The panel's subtree paints
and takes hits inside the window minus the margins (a clip pushed at the layer), so an
oversize panel, or content overflowing a capped one, is clipped there.

Sheets reuse the popover's cold layer path. With a popover or a sheet among the root's
children, `queue_layers` queues each as a `Visit::Layer`, and `place_layer` (out of line,
`#[cold]`) dispatches to the popover or sheet placement. For a drawn sheet it records,
in this order: a full-window backdrop quad of `#aaaaaa` at alpha `0.6 × backdrop`
(none at zero), the full-window input barrier, then the panel as a pinned visit at the
placed origin. The pinned path moves painted bounds, hits and descendant geometry
together, so Lists, sticky headers, anchors and focus reveal see the placed panel.
There is no exterior shadow (SH-0 measured none). A surface without popovers or sheets
does not enter `queue_layers`. `record_node` gains no call or branch; `drain`'s layer
arm, which only layer visits reach, passes one more pointer (the loop's scratch) to the
out-of-line placement it already called for popovers, and no `Bounds` or `&Visited`.

The barrier is a region with its own role (`Role::Backdrop`). It occludes every region
and wheel container below it. Hover, presses and context-menu presses resolve on it to
nothing, so outside the panel nothing is hovered, the cursor is the arrow, a press posts
no event, moves no focus and requests no close, and a secondary press opens no menu. A
sheet's motion sample therefore does not ask the per-node loop for the modal occluder.

Motion is opacity and backdrop only. The pinned GPUI cannot scale a painted subtree:
`Quad` has no transform (`gpui/src/scene.rs:535-544`), `PolychromeSprite` has none
(`scene.rs:749-758`), `Window::paint_glyph` inserts every glyph sprite with
`TransformationMatrix::unit()` (`gpui/src/window.rs:5132`, `:5142`), and only
`paint_svg` takes a transformation (`window.rs:5235-5241`). Scaling text would need a
reshape per frame. SH-3 dropped `ModalSample::scale`; the panel fades with
`opacity = shown` and the backdrop with `backdrop = shown`. Fade frames do no layout
compute and no restyle.

`render_timing --sheet-only` reports a mid-entry fade frame and a quiet frame of a
300 by 200 sheet over 5,000 siblings, and fails unless they draw a partial and a full
backdrop.

Tests: `tests/sheet_layout.rs` (centring and device-pixel rounding at 1x and 2x, the
cap with declared width, minimum, maximum and percentage maximum, content capped and
clipped, an oversize minimum clamped and clipped, ignored margin, inset and position,
resize with one compute, fade frames with no compute or restyle and the backdrop alpha
following the sample, the scene order page < backdrop < panel background < panel text,
outside hover, cursor, press and context press, and a closed sheet leaving the page
scene unchanged), `sticky_paint::list_and_sticky_header_inside_a_sheet_...`, and unit
tests in `retained/sheet.rs`. Accessibility bounds of the placed panel are SH-4's.

## Sheet accessibility and the Close Window gate (SH-4)

The sheet layer publishes `Role::Dialog` with the modal flag, through the same code as
modals; a declared `dialog` or `alertdialog` role wins and keeps the flag. Its bounds are
the placed panel's border box: `Snapshot::queue_layer` (the root-layer path popovers have
used since MENU-S7) queues a sheet at the root's child origin moved by `sheet::place`,
with its subtree clipped to `sheet::clip`, exactly as paint's `place_sheet` does. Both
read the current layout and the window size that layout used, never the motion sample,
so a sheet mid-fade publishes its final rectangle, descendants publish at their placed
positions, and an oversize panel publishes the part inside the margins. Every input is
in the snapshot cache key (layout generation, surface bounds, scale), so sheets need no
per-frame record like popovers' anchor check. While the sheet is the topmost blocking
layer the root publishes only it and the shown layers after it (the modal rule); a
closed sheet is concealed at apply, so the page returns at `open: false` and dismissal
alone changes nothing published.

`Renderer::sheet_presented(tree)` is true while some rooted sheet layer that is not
declared hidden is open, or closed and still in its exit fade (`dismiss` not yet
posted). It is O(root layers) and reads only committed layer state and the motion
deadlines, on the GPUI thread. `Surface::window_items` withdraws Close Window (⌘W)
while it holds, read at render. Restoring at `dismiss` rather than at `open: false`
follows AppKit, where the window cannot be closed until the sheet has ended and been
ordered out; during the exit fade the backdrop still covers the window. The rule is
"a sheet is presented", not "the topmost blocking layer is a sheet": a Picker menu or an
Alert opened inside a sheet keeps ⌘W withdrawn, as an attached sheet does in AppKit. A
modal or popover alone does not withdraw it. About, Minimize and Zoom are unaffected,
as is the Edit menu (a sheet's text fields keep Cut, Copy and Paste). The opening commit,
the closing commit and the dismissal timer each notify the surface, so the item is
refreshed by the render that follows; nothing calls into AppKit here.

Development builds warn "Sheet: set accessibilityLabel so assistive technology can name
the sheet" for an unlabelled sheet layer; production strips it as before.

Tests: `tests/sheet_a11y.rs` (Dialog and modal for default, `dialog` and `alertdialog`;
published equal to painted bounds for the panel and its child at shown 0, mid-fade,
settled and after a resize; the cached snapshot after a resize; an oversize panel
clipped to the margins; page omitted while open and back at close; open, close and
removal each invalidating the cache once while fade frames and dismissal do not; Close
Window withdrawn from open through the exit and restored at dismissal, with About,
Minimize and Zoom available and ⌘W inert; a modal, a popover and a hidden sheet leaving
it available; a popover or modal above a sheet keeping it withdrawn), and the wording
tests in `packages/tansy/src/sheet.test.ts`.

## Sheet close button (SH-5)

The main-thread `Surface::window_items` update also reconciles the hosting window's
red close button with `Renderer::sheet_presented`. It starts enabled, disables once
at presentation, and restores once at dismissal (including the exit fade). Quiet and
fade frames make no platform call. A hidden sheet, modal or popover alone leaves the
button enabled; a Picker or modal above a sheet does not release it, and overlapping
sheet lifetimes do not flicker. This update runs even without an application menu.
The safe `appkit::close_button_enabled` identity lookup does nothing for GPUI test
windows. It changes only `standardWindowButton(CloseButton).setEnabled`, never the
yellow or green control, and never runs from layout, prepaint or paint.

While `alert_open` holds, AppKit owns the button through its real NSAlert sheet:
Tansy makes no chrome call and invalidates its remembered value. The first render
after the alert ends reconciles again, because AppKit may have restored enabled.
It reasserts disabled if a Tansy sheet remains, or enabled if none remains; a sheet
that opens or finishes dismissal under the alert cannot override AppKit's control.
Close Window's action also rechecks the committed renderer state and alert flag at
execution, covering a sheet-opening commit before its next render.

Window removal and Quit keep AL-5's behavior. No enabled write is needed on removal:
this Surface and its native window are disposed together, never reused. A new
Surface starts with its own enabled baseline. SH-7 must check red greying and
AXCloseButton AXEnabled=false during presentation, restoration after dismissal,
yellow/green remaining enabled, and native-alert handoffs on screen.

Headless tests in `tests/sheet_a11y.rs` count the injected chrome effect across fade
and quiet frames, dismissal, stacked layers, overlapping sheets, hidden sheets,
menu-free windows and alert ownership handoffs, and dispatch Close Window against
the listener rendered before an opening commit.

## Outline gutter, disclosure triangles and their pointer slot (O-N2, protocol v37)

Every mounted item row of an outline List gets a native leading gutter of
`(level − 1) × 16 + 20` points before its declared leading padding. `list.rs`'s
`layout_row` adds it to the row island's style (`layout::outline_gutter_style`) from the
row props it already reads, so JS cannot draw one indent while hits use another, and
there is no lookup per created node. Leaves reserve the 20-point marker column too, so
leaf content aligns with sibling branch content. The gutter is device-rounded and
saturates at the row width. A level patch is an ordinary `outline_row` change
(`refresh_props` with restyle), which restyles only that row. Placeholders get no
gutter. These dimensions are Tansy recommendations, not measured AppKit constants.

An expandable mounted row (`Interest::outline`, a sixth flag inside the existing
`native` mask) queues a `Visit::Disclosure` from the out-of-line `record_native`, so
it pops after the row's subtree. `record_disclosure` (out of line) reads the row's
stamped bounds, its committed declaration and its list's rows revision, and records:

- an 8-point chevron centred on the device pixel nearest the centre of the 20-point
  by row-height marker slot, pointing right when collapsed and down when expanded. It
  is built from four triangles with `Path::new` and `Path::push_triangle`
  (`gpui/src/scene.rs:803`, `:876`), so it tessellates nothing. It is drawn under the
  row's clip, in the cached `secondaryLabelColor`, or
  `alternateSelectedControlTextColor` on an emphasized selected row (the same
  emphasis as LS-5), multiplied by the row's opacity. Unemphasized selected rows
  keep the secondary label colour. There is no rotation
  animation, and the triangle never flips before JS commits.
- a hit region with `Role::Disclosure` over the slot, clipped like row content, plus a
  `PaintedDisclosure {row, rows_revision, expanded}` record. The region neither
  occludes nor takes presses. Hover and context-menu resolution pass through it as
  through the row, so a secondary or Control press routes to the row's (or an
  ancestor's) context menu. Modal and sheet barriers recorded later still block it.

The per-node loop gains no branch or call: the flag rides the existing `native`
mask test, and `drain` gets one match arm that only disclosure visits reach. No
`Bounds` or `&Visited` crosses a call from the loop. A surface without outline
declarations has `outline_rows == None`, so `press_disclosure` and
`hover_disclosure` return at once and the frame records no path or slot.

Pointer. `element.rs` offers a primary press to `press_disclosure` right after
`press_divider` and before `press`. When the topmost region under the pointer is a
disclosure slot, the slot takes the press: no press marks, input or text press,
slider, list selection, reorder or drag arm, and no `row_action` on a double-click.
It revalidates first. The row must be live, a direct row of a shown outline list in
the focus scope, still expandable with the expansion the triangle showed, and the
list must still have the painted rows revision. If so, it focuses the list
(`pointer_focus` from the list) and posts one ordered `disclosure` {`collapse` when
expanded else `expand`, `recursive` = Option, input `pointer`, the current revision,
the row's logical index}, keeping selection, anchor and cursor. Each press of a
double-click posts its own intent. A stale slot still takes the press but posts
nothing and moves no focus. The release completes nothing. While the pointer rests on
a slot, `Renderer::cursor` returns the arrow; `pointer_moved` (grid) and the frame's
`rehover` (one region scan, only with outline declarations) keep
`Interaction::over_disclosure` current. The triangle adds no accessibility node. The
row owns disclosure state and actions (O-A1).

`render_timing --outline-only` mounts the first 256 rows of a 10,000-row windowed
outline (levels 1 to 4, every third row expandable). It reports a quiet frame and a
40-point scroll step plus its frame, and fails unless a level-2 label starts after the
gutter.

Tests: `tests/outline_chrome.rs` runs through the production element in GPUI's test
window. It covers the gutter per level, leaf alignment and a one-row restyle on a
level patch, chevron orientation from the committed declaration at scale 1 and 2, the
list clip, one pointer intent with selection kept, Option and collapse, no press or
reorder, no `row_action` on a double-click, the context menu on secondary and Control
presses, four stale-frame cases, placeholders, row content still selecting, a modal
blocking the slot, the arrow cursor, and a plain list with no chrome and pinned
region and op counts. `nodes.rs` unit-tests the flag. Not checked: on-screen
size and colour against NSOutlineView, RTL (v1 is left to right), and VoiceOver.

## Root layer order at commit (LAYER-ORDER)

The protocol's paint order (a root's ordinary children in child order, then its layers in
child order, later layers on top) is a commit-time product. `attach_children` already
moved the root's layer slots, in child order, to the end of the root's painted child slot
list while Taffy keeps core order; `Renderer::order_root_layers` now does that move and
also records the tail as `root_layers`, one `paint::RootLayer` (slot, and whether it is a
popover or sheet that `place_layer` places) per painted layer. It runs whenever the root's
child slot list is rebuilt, which is every commit that changes the root's children or
any root child's layer declaration, `hidden` or parent: `prepare_layers` runs
`refresh_layers` for those commits and resyncs the root, and `attach_children` re-reads
it after `refresh_layers`, so the popover and sheet sets it reads are current. It reads
each root child once (`Counters::layer_order_reads`); a root without layers clears the
list and reads nothing.

A frame tests `root_layers.is_empty()`, one length check, where it used to test the
popover map and the sheet set. A surface with no layer then records exactly what it did
before. With layers, the cold `queue_layers` truncates the root's slot list to its
ordinary prefix (slots are `Copy`, so this is a length store), queues every layer in
order (`Visit::Layer` for a popover or sheet, `Visit::Enter` for a modal) behind the root
visit, and `restore_layers` appends the tail back after the walk into the capacity the
truncate left, so it never allocates. That is O(layers) per frame. The old path copied
the root's child list, did one `layers` lookup per root child and collected the
filtered list again on every frame: 40,002 reads per drawn frame over 20,000 siblings,
because a GPUI draw records twice. `place_layer` keeps its sheets-first test; `drain`
and `record_node` are unchanged. A `debug_assert!` checks that the stored tail matches
the slot list.

Every root layer kind now takes this path. A modal-only surface used to skip it and
enter its layers from the root's own child push; because the commit-time move already
put the layers last, that path painted and hit modals in protocol order too. The gap
the task described (an ordinary child after a modal painting over it) did not
reproduce at 51447c7: the new order tests all pass there. Hit order follows paint
order because the same walk records both. Accessibility walks the same slot list
(`a11y::Snapshot::queue_children`), so it publishes layers in paint order. Neither had
the gap and neither changed. The SH-3 sentence "A surface without popovers or sheets
does not enter `queue_layers`" now reads: a surface without root layers does not
enter it.

Tests: `tests/layer_order.rs`. They cover a layer declared before an ordinary child
painting and hitting above it, for each kind with and without an earlier popover; every
lower and upper kind pair, with both layers painting over ordinary children on either
side of them; insert, append, move and remove of root children and of the layer;
hide, show, removing the declaration, switching kind, closing and reopening; a quiet
frame over 20,000 siblings reading no root child for each kind, with the commit reading
each child once; and a pinned scene for a page with no layers, recorded on 51447c7.

## Sheet on-screen follow-ups (SH-8)

The SH-7b raw Dark samples fit a black wash: least squares through the origin
(`dimmed = original × (1 − alpha)`) gives alpha 0.5481 across all nine channels;
0.55 predicts RGB (115,114,112), (30,41,95), (99,103,114) after rounding.
The saturated blue sample differs by up to eight levels, so this is an approximate
fit, not exact native compositing. Light keeps #aaaaaa × 0.6 exactly. The wash is
cached in `SelectionColors`, resolved using GPUI's `Window::appearance` alongside
native selection colours, and its existing appearance subscription notifies on a
wash change alone. The cold sheet placement reads it; no per-node or per-frame
platform call is added.

The layer executor already observes `App::reduce_motion` when arming motion. The
missing path was preference refresh without window activation: the platform reader
previously ran only at startup and activation (see “macOS Reduce motion”). Since
RM-1, `Surface::refresh_layer_motion` reads the preference at most once per batch,
before preparing the modal clock and applying renderer changes, when the batch
creates, re-declares, attaches or detaches a layer whose final declaration has
entry or exit motion: a sheet, or a modal with `fade` or `slide`. This includes
closing, so an exit never arms from a stale flag, and re-attaching an open layer,
which starts a new entry with an unchanged declaration. A modal with `none`, a
popover (menus and Picker lists included) and the native tooltip have no motion
and cause no read, nor does any batch that touches no animated layer. No layer
opens without a batch: tooltips are native but unanimated, and a context menu is
a JS popover opened by a later batch. No render path reads AppKit. Activation
remains the refresh point for style transitions and ActivityIndicator. A safe
layer-boundary read avoids the unsafe notification registration noted above.

TextInput is an editing destination: the existing AX pointer rule says “A TextInput
keeps its keyboard-visible focus with reveal” (“Assistive press focuses its target”, AX-PRESS-FOCUS, above).
Style overlays otherwise remain focus-visible (protocol Styles). The initial sheet
path wrongly inherited the opener's hidden focus visibility. It now marks the
initial TextInput visible, without changing the global TextInput rule or initial
focus for buttons, modal layers or popovers. A scratch AppKit NSTextField sheet
probe records the first responder and captures its initial ring without a keyboard
event; see `/tmp/tansy-sh8/appkit-initial-focus.png` and `focus-probe.log`.

Gallery card 38 puts its non-shrinking 1,200 pt filler in a ScrollView with
`flexShrink: 1`, between the header/controls and actions. The panel cap and clip
remain unchanged. Headless sheet tests cover the appearance-only redraw, exact
Light and fitted Dark wash, preference changes without activation (entry and exit,
full/zero first drawn opacity and lifecycle events), initial painted focus border,
and capped tall layout with fixed actions and native wheel scrolling.

## Native Stepper input and repeat ownership

The renderer owns one arrow hold and exposes its generation/deadline to a single
cancellable Surface timer. Down adjusts immediately; the 500 ms initial delay and
100 ms cadence use the executor clock and never catch up late wakes. Exit pauses
value edits, retaining the originally pressed half. Input and timer handlers notify
changed frames and post latest value snapshots without waiting on JS. No Stepper
progression runs in render, prepaint or paint. Configuration patches cancel after
successful application, including equal patches; controlled requests retain cadence.
Paint can read `stepper_pressed_half` and `stepper_geometry`; accessibility can call
`adjust_stepper` with a core direction and notify on a changed result.

## Stepper accessibility (ST-5)

The arrows-only Stepper publishes one `SpinButton` (AccessKit's macOS adapter maps
it to `AXIncrementor`). Its two painted arrows have no accessible children. Native
`NSStepper` exposes two arrow children; Tansy deliberately uses one node in v1.
ST-7 must check the resulting platform hierarchy and whether VoiceOver needs those
child relations before revisiting this choice. The name comes from
`accessibilityLabel`. Existing explicit role/none overrides remain supported;
overriding the role can remove expected incrementor semantics.

The node publishes the native numeric value, minimum, maximum and step, disabled
state and ordinary focus metadata. It has no string value shadowing the number,
and native state takes precedence over `accessibilityValue`. AccessKit 0.24.1 has
`numeric_value_step`, but accesskit_macos 0.26.3 does not map it to an AX step
attribute; no particular spoken increment is promised.

Enabled Steppers advertise Increment and Decrement, plus Focus and ScrollIntoView
where ordinary policy permits. They never advertise Click or SetValue. Each AT
increment/decrement uses the same core adjustment, event and cache path as pointer
and keyboard input: one adjustment, only `value_change` (sync false when subscribed
or controlled), no focus move and no repeat session. The Surface requests a frame
when the action changes state. Delayed requests revalidate live identity,
visibility, accessibility visibility and modal scope; disabled, detached, removed
or blocked targets do nothing. Unsupported SetValue does nothing. On macOS
`AXValueSettable` still reads true and an AT value write returns success without
changing the value: the adapter/AppKit settable-query discrepancy described for
TextInputs in [section 4](#4-focus-host-div-and-synthetic-accesskit-hierarchy). A
disabled Stepper advertises no Increment or Decrement but still advertises
`AXScrollToVisible`: disabled nodes keep the ordinary ScrollIntoView of any node with a
scrolling ancestor, which the macOS adapter offers as that action
(accesskit_macos-0.26.3/src/node.rs:1184).

Native edits refresh cached numeric entries without a tree revision or layout
change, including mounted controls published from estimated list rows. A row's
content summary excludes its nested Stepper label. Realized bounds use the same
clipped, presented geometry as arrow hit testing, including scrolling, sticky
placement and sheets. No Stepper is invented for an unmounted placeholder row.
ST-7 should inspect one AXIncrementor, numeric value/min/max, enabled actions,
disabled focus policy, clipping and sheet/sticky placement, and fresh AX values
after pointer/key/AT changes while JS is stalled. VoiceOver recognition, speech,
bound announcements and arrow-child compatibility remain on-screen acceptance
checks; headless publication/action tests cannot establish them.

## Native Stepper geometry and paint (ST-4)

A Stepper leaf whose style leaves width or height auto takes the native `NSStepper`
frame on that axis, 20 × 26 pt after `sizeToFit` (ST-0 probe), rounded to device pixels
as declared points are. `layout::stepper_intrinsic` writes it into the converted Taffy
style at restyle; a declared side wins and min/max still clamp. It is a definite size,
not a measure: no text measure runs and a column parent does not stretch it. On an auto
axis the native frame is also the minimum size (unless the style declares one), so flex
pressure never shrinks the control below 20 × 26, as `NSStepper` never shrinks. A value
change touches no style or layout.

Paint follows the native-content rules above. `Interest::STEPPER` is one more bit in the
existing `NATIVE` mask, set at refresh beside the other interests, so the per-node loop
still makes one mask test; `record_node` and `record_native_leaf` are unchanged.
`record_native` calls the out-of-line `record_stepper` (`#[inline(never)]`, not `#[cold]`)
with the corner, size, opacity and clip it already passes Slider-style, never `&Visited`.
The Traversal gains one small `Option<(NodeId, StepperDirection)>`: the held Stepper and
the half `stepper_pressed_half` reports (endpoint stops included, paused-outside excluded).

Recorded per visible Stepper, between its declared background and border, under its clip:
the face (rounded 5 pt), then a dimmed half if exactly one half is dimmed, then either the
pressed half or the idle divider line, then the chevrons as `PaintOp::Path`s, then the
focus ring. At most one pressed-half fill; the divider is hidden while a half is pressed,
as AppKit hides it. Halves split at the device-rounded midpoint of the visible part, the
same split pointer hits use (`stepper_geometry`), so a clipped Stepper shows the half that
will act. The divider line is 1 pt (at least one device pixel) inset 3 pt, straddling the
split at 2x and below it at 1x. No border: the captures show none. No hover look: AppKit
draws none on the arrows, so `stepper_hovered_half` stays unused.

Each chevron is a constant-width stroke fitted to the 2x ST-7 focus captures: centre-line
arms 5 pt across and 5 pt down (45 degrees) from an apex 2.25 pt from its half's centre,
1.6 pt wide, meeting in a mitre and ending in round caps. Each arm is two triangles plus a
four-triangle cap fan, twelve non-overlapping triangles per chevron, so the path's size
is fixed and a translucent ink stays even. The path is 11.6 pt across, centred on device
pixels in its half.

Disabled draws the measured disabled colours (ST-7 captures), not an alpha: a lighter
face, divider and ink, with no pressed half and no ring. AppKit dims a single arrow the
same way while it cannot act: at the bound of a non-wrapping Stepper (core's
`StepperProps::repeatable` is false) the Down half at the minimum, or the Up half at the
maximum, takes the disabled face and ink, and the divider takes the disabled colour on
that half's side of the split. Paint reads the live value each frame, so a pointer,
key, AT or held-repeat step and a JS value request all dim or restore the arrow in the
frame they request. The face is then drawn as two non-overlapping halves, so inherited
opacity never stacks one face colour on the other. While the window is inactive an
enabled, available chevron takes `StepperColors::inactive_ink` (Light 118, Dark 161;
DP-FIX-3 / CUA-3 C3-3, DP-FIX-5 / CUA-4 C4-1; a disabled or unavailable chevron keeps the
disabled ink, a combination no capture measured). The surface's activation observer already notifies,
so the next frame repaints them with no JS batch. A windowless `AppKit` probe drew
`NSStepper` and `NSDatePicker` arrows alike, 118 Light, in the one state it could
render (its app is never active, so forcing `isKeyWindow` changed nothing); against
ST-0's on-screen active 36 that is why the numeric Stepper greys too. CUA-4 then
captured it on screen: `NSStepper` at both sizes goes 36 → 118 in Light and 223 → 161 in
Dark when its window resigns key, as the first-responder `NSDatePicker` does (the probe's
Dark 162; CUA-3's 223 was the active ink). Both chevrons share one path when
they share an ink, the common case; only a dimmed arrow splits them into two. A wrapping
Stepper never dims an arrow. Pressing an unavailable half still shows the pressed fill:
no native capture shows that state. Focus-visible draws a ring from 3 pt outside the frame
to 0.5 pt inside it (3.5 pt wide, outer corner radius 8 pt) in
`keyboardFocusIndicatorColor`, as the captures tint the face's outermost device pixel; a
nonempty `focus_style` replaces it, as Slider does, and pointer focus alone draws none. A
zero-area or fully clipped Stepper records nothing. Common hover, pressed and focus
overlays still restyle the whole leaf.

Colours ride the selection-colour appearance lane: `SelectionColors::stepper` holds the
face, pressed/divider and ink samples for the window's appearance (Light #ECECEC,
#D5D5D5, #242424; Dark #2F2F2F, #434343, #DFDFDF, raw sRGB from the 2x captures), the
disabled face, divider and ink (Light #F5F5F5, #DDDDDD, #B6B6B6; Dark #262626, #3B3B3B,
#5C5C5C) and the ring resolved inside the window's drawing appearance. Paint only reads them; an
appearance change re-resolves and redraws with no other input. High-contrast variants
were not measured.

`render_timing -- --stepper-only` measures 1,000 idle Steppers against the same grid of
plain rounded Views, proves an idle clock draws and queues no frame, and times one held
Stepper's repeat tick over 5,000 siblings. A first debug smoke run drew the Stepper grid
about 13 times slower than the plain grid (9.9 versus 0.76 ms median); release numbers
are not established here. Leaves that shrink until they overlap make GPUI's scene bounds
tree far slower still, so the shape keeps every leaf at its full frame.

## Table column mirror (TB-2)

A table (protocol v39) is a View declaring `table` whose only split child is its row
header and whose only list child is its vertical, fixed-extent body. Column widths are
the header's pane sizes, so drags, clamping, holding priorities, `split_change` and
`set_split_pane` are SplitView's. `retained/table.rs` makes the body follow the header
natively, in the same frame, with no JS involvement.

**Active cells.** A `table_cell` View is active when its parent is a row (a direct
core child) of a list whose parent is a registered table: three parent steps, and the
shape rule makes that list the body. Every other cell is inert and keeps the app's
style: under a plain View, in a row of a list that is not a body, nested below a cell,
inside a header pane, or detached. Activity is re-evaluated at every style conversion
of a cell, so registration never decides geometry.

**Registry.** A table is registered while its derived state declares `table`, in
`refresh_props` next to splits, and forgotten when the declaration goes or its state
retires; its registered cells are then restyled without the override. A cell is
registered under its table and column while it has derived state and its last
conversion found it active, and forgotten when it retires. Storage is O(realized
cells), never O(mounted or logical rows). A commit (only while a table is registered)
marks a table dirty when its children, or a child's `split` or `list`, changed, and
restyles the cells whose activity it may have changed: a moved cell, the cells of a
moved non-list node, and every cell of a table whose body changed.

**Frame.** After `layout_splits` and before `layout_lists`, `mirror_tables` reads each
shown header's in-flow panes in child order (not hidden, not absolute; a collapsed pane
counts as a zero-width column at the content end) relative to the header's content-box
start, with both edges rounded to device pixels as paint snaps them. A column whose box
changed restyles exactly its registered cells; unchanged columns restyle nothing. A
cell's override (`layout::table_cell_style`) makes it an absolutely placed box
`left = x`, `width = w` from its row's padding-box start, filling the row vertically;
native owns position, inset, width and its limits, height, margins and flex sizing,
and padding, border, alignment, overflow and paint stay the app's, including across
the app's own style patches. Out-of-range columns are zero wide at the content end; a
missing cell leaves a gap; child order does not matter. List layout then converts the
restyled cells, and only rows whose cell boxes changed recompute their island. Rows
realized later (scrolling) convert with the current columns on their first frame.

**Costs.** Per drag tick: one O(header panes) read and exactly two restyles per
realized row (the two columns beside the divider). A window resize restyles one cell per
realized row under the `lastColumn` priorities (249 against 250) and all of them under
uniform priorities. A surface without tables pays one `is_empty` test per commit, per
retired node and per frame that has splits, and one per converted node only on
surfaces with splits; `TableCounters` stay zero. Contract for an aligned body: the
header and the list share the same horizontal inset and rows have no horizontal padding
or margin; a bundle that breaks it gets misaligned pixels, never a panic.

`render_timing -- --table-only` at `6ed453d` (release, mock text, stripes off,
100 samples after 20 warmups) measured 600pt-window quiet medians of 0.0698–0.0702 ms
against the plain List's 0.0675 ms (+3.5–4.0%, just above the +3% target), and scroll
steps of 0.1002–0.1015 ms against 0.0966 ms (+3.7–5.1%). With 75 realized rows,
quiet overhead was +0.6–0.8% and scroll +1.4–1.7%; first/last divider drag medians
were 0.517–0.528 ms (p95 0.649–0.690 ms), below the 2 ms target, with exactly 150
restyles and unchanged untouched columns. At 24 rows drags cost 48 restyles.
LastColumn/uniform 10pt resize medians were 0.175/0.350 ms at 24 rows and
0.559/1.125 ms at 75 rows (plain fixed-width control: 0.145/0.473 ms). This single
run does not establish exact scroll parity; the manager's release A/B remains authoritative.

**Limits.** A table inside a list row is realized during list layout, after the mirror,
so its cells take their columns one frame later (a frame is requested), and a header laid
out in a row island is read as of the previous frame. Stripes (TB-4) and accessibility
(TB-5) read the table's header and body from this state; see their sections.

### Stripes (TB-4)

A body of a table declaring `alternating: true` paints the macOS inset style (the
platform default; there is no wire option): one background per logical row at the row's
border box, the same horizontal span as the LS-5 selection fill, with the selection
fill's 6-point rounded ends. TB-0 measured the on-screen inset stripe and selection
corners identical, row by row, within 0.15 device pixels at 2x. Parity follows the row's
visible rank, so the first body row (the header is not in the list) is even. Every
viewport row is striped, unmounted placeholders included, and below the last row stripes
continue at the row pitch (`item_extent` plus `gap`) down to the viewport end, with a
placeholder's box, as AppKit fills its clip view. A hidden row takes no space and no
stripe, so the alternation stays unbroken; with no hidden rows the visible rank is the
logical index. `alternating: false` paints none.

The 10-point gutters and the 5-point space above the first row that TB-0 measured are not
paint: they come from padding the JS Table sets (TB-7, moved in TB-10). The header split
and the body list each carry 10 points of left and right padding, and the table View
none, so the rule under the header spans the table and the body's viewport, and with it
its scroller, reaches the table's edges as in AppKit (TB-8 measured Tansy's scroller
9 points inward while the gutters were container padding). Stripes and the selection
fill use the row boxes, which list padding insets, and the stripes past the last row
use the body's padding box, so both stay 10 points in from each edge. The body's top
padding is the 5-point space; it scrolls with the rows and is unstriped, as in AppKit.

**JS-owned look (TB-10).** `headerHeight` (default 28) is AppKit's total: the header
split is `headerHeight - 1` points above the 1-point rule, so the body starts 28 points
below the header top; 0 drops both. Like NSTableView, the table View paints
`controlBackgroundColor` (Light white, Dark RGB 30, sampled under the native Dark
header and unstriped rows) unless the app's own `backgroundColor` replaces it, and
`TableText` defaults to `labelColor` ink by appearance (black or white at 85%, measured
RGB 39 over white and RGB 221 over RGB 30), under the app's own `color`. Header colours
stay the measured `TABLE_COLORS`; the global default Text colour is unchanged.
`set_split_pane` pins a pane at the top holding tier for the next resolution, so pinning
every column makes them one tier that Taffy scales together; card 40's Reset therefore
requests only the non-last columns, and the last column takes the remainder.

**Colours.** The SEL-COLOR palette gains the stripe pair, resolved with the other
members on install, appearance change and activation: `alternatingContentBackgroundColors`
inside the window's drawing appearance when it has exactly two members that convert, the
odd member composited over the even one so both paint opaque (Dark's odd member is white
at 4.7%, which AppKit draws over the table's own background). Otherwise each appearance
keeps TB-0's measured pair: Light #FFFFFF / RGB(244,245,245), Dark RGB(30,30,30) /
RGB(41,41,41). On this Mac the system pair resolves to exactly the measured values.
A palette change redraws through the existing refresh, with no other input.

**Paint.** Preparation runs once per recording and only while a table is registered:
`prepare_table_stripes` walks the registered tables, skips those without `alternating`
and bodies that are not shown, and compares each body's stamp (LS-5b's selection stamp
without the selection revision, plus the palette). A changed stamp recomputes O(viewport
rows) boxes from the accessibility row geometry LS-5 uses, then the rows past the end by
placeholder arithmetic, at most one per device pixel of list height so a hostile
sub-pixel `item_extent` cannot loop for long. The out-of-line per-list paint hook
(`queue_sticky`) records them before the selection fills and the row subtrees, inside the
list's content clip; each colour converts once per list recording. The per-node loop
gains no call or branch. A quiet frame records the cached boxes without recomputing them.
A surface without tables pays one `is_empty` test per recording and one `Option` test
per list in the hook; `StripeCounters` stay zero.

Headless tests in `tests/table_paint.rs` cover parity over mounted rows, placeholders
and rows past the end, a body scrolled to an odd first row, hidden rows, selection over
stripes and under rows (emphasized and not), `alternating: false` and plain lists, the
palette refresh, quiet-frame reuse, the palette's fallbacks and composite, and a pinned
scene for a page without tables.

## Table accessibility (TB-5)

Table bodies retain List/ListBox and ListItem semantics, selection, Click and the
host's active descendant. An unlabeled body row joins its active cells in column
order as `Name: report.pdf, Size: 3 KB`. Each title is the in-flow header pane's
declared label or bounded subtree summary; hints stay on header buttons. Empty
cells contribute nothing, and an empty title contributes only the cell text. A
row's declared label wins. One row shares the 512-node summary budget and the
4,096-byte output budget, including titles and punctuation, cut at a UTF-8 character
boundary. Header titles are cached once per table per snapshot, independently of
how many rows publish; a title edit rebuilds one snapshot and names only its
published rows, including neighbours without layout. Cell groups keep their text
children and use their column title unless they declare a label, giving column
context when inspecting inside a row. Placeholders remain unnamed and busy, and
header Splitters are unchanged. Surfaces without tables do no table naming work.

## Text line limits (TX-1, protocol v41)

Capped paragraph shapes are cached by exact available width, separately from the
full max-content shape. The cap, the effective ellipsize mode, the wrapped memo's
display and the ellipsis advance cache live in one `Truncation` box that exists
exactly while `number_of_lines` is set (TX-3). Each memo entry stores its wrap width
as a bare width plus a flag in existing padding (48 bytes, not 56), so ParagraphState
is 184 bytes in production and 272 in the test layout (192 and 280 before TX-1, 200
and 288 with TX-1's inline cap). `TextHit` keeps its pre-TX-1 88 bytes: a truncated
display replaces the content in the same slot instead of adding a pointer. TX-1's
measured ~4.5% on `focus_siblings` frames is not from these layouts: that scene has
no Text node. Reverting only TX-1's text.rs restores it, because the larger module
changes rustc's codegen-unit merge and with it inlining and code placement in
`paint::drain`; TX-3's smaller layouts leave that number unchanged. Display-string tests derive text from retained GPUI lines on demand and add no
fields to ParagraphState. Width changes recompute truncation on the GPUI thread;
quiet frames reuse the retained shape. Uncapped paragraphs retain the existing
shape/paint path. Paragraph source content remains full for AX and selection.

The pinned `WindowTextSystem::shape_text` accepts wrap width and line clamp
(crates/gpui/src/text_system.rs:716), and `LineWrapper::truncate_line` preserves
runs while estimating width with one font (text_system/line_wrapper.rs:348).
TX-2 uses the retained max-content shape for all single-row modes: candidate
prefix and suffix advances come from `x_for_index` at source grapheme boundaries.
Ellipsis advances are shaped once per adjacent font and cached in the optional
display box. A changed truncating width normally shapes only the final display
(plus an ellipsis on first use of a font); an unchanged frame shapes nothing.
The max-content source is shaped once per content/font/metric change, never per
width. Retained ranges preserve
all run attributes, and the ellipsis inherits the adjacent retained run.

A cut that fits after reshaping is kept even when kerning across the cut changes the
joined advance, so it may keep one grapheme fewer than the exact search would. Only
an overshoot uses the backstop: at most three shorter grapheme cuts, then TX-1's
actual-shaping binary search. Multi-row caps keep TX-1's search.
Test-only counters count actual truncation `shape_text` calls and fallback
searches, separately from the existing paragraph memo-rebuild counter.

Tail and clip support multiple rows; head/middle become tail for multiple rows
and selectable paragraphs. Pointer hits on generated ellipses map to the source
cut. Word/paragraph and keyboard selection and copying still use the full source;
only visible geometry paints. See the v41 protocol section for the public rule.

## Split drag rule and divider inset (TB-9, protocol v42)

`SplitLayout::trade` is the one function that maps a band to the two panes a move
resizes. Under `drag: "adjacent"` it returns the band's own panes, as before. Under
`drag: "last"` a divider returns the pane before it and `SplitLayout::last`, the last
in-flow pane recorded when the bands were built (hidden, absolutely placed and
collapsed panes are not in flow, so the previous in-flow pane takes over). Pointer
drags, the hover and held cursors, Splitter values and ranges, and accessibility
Increment, Decrement and `SetValue` all read the pair from it. The pair keeps its sum,
so every other pane keeps its exact size. Each pane clamps to its own limits and the
move stops there; nothing cascades. A `"last"` move never collapses a pane, even a
collapsible one; edge grips under `"last"` keep their adjacent pair and only restore
the collapsed pane, at its minimum on the first move. When the divider sits before the
last pane, the pair and the results equal `"adjacent"` except that no collapse happens.

While a `"last"` drag is held, its two panes are pinned at tier 1000 as any dragged
pair is, so the panes between them become the lowest flexible tier for that drag;
with a zero residual they keep their bases. In a Table, the columns between the
dragged one and the last shift in x, so each drag tick restyles the cells of every
column from the dragged one to the last: (C − k)·R_m for divider k of C columns,
2·R_m for the divider before the last column. Adjacent drags still restyle 2·R_m.

`dividers` insets the painted fill by `divider_inset` points (scaled to device
pixels) at both cross-axis ends, and paints nothing when twice the inset reaches the
cross extent. The pointer band keeps the full cross extent. A split without an inset
does one comparison per split per frame and paints as before; surfaces without splits
do nothing new. JS Table's header declares `drag: "last"` and `divider_inset: 6`
through the package-internal `RuledSplitView`; `SplitView` has no public prop for
either.

## Native titlebar launch option

The runner accepts `--titlebar standard` (the default), `--titlebar transparent`
(a 52 point bar), or `--titlebar transparent:<points>` with a finite height in
28..=96. Repeated flags and invalid values are usage errors. Native embedders select
`tansy_gpui::Options::titlebar` using `Titlebar::Standard` or
`Titlebar::Transparent { height }`; invalid heights return `RunError::Titlebar`.

Transparent mode extends content beneath the native controls and gives the app
ownership of titlebar dragging. It centres the controls before the first frame,
using the live close button NSView height and a 19 point left inset. The window
still retains its native title for accessibility, Mission Control and menus.
`useTitlebar()` receives the launch height and live zoom-button right edge plus
8.5 points, rounded up. Full screen and missing controls publish zero leading
space; the reserved height remains. Bounds and appearance observations use the
existing coalesced environment revisions and invalid-sample diagnostics.

Visual positioning and first-frame/full-screen transitions require the separate
on-screen acceptance pass; headless tests cover options, geometry and publication.

## Window-drag press claim (TL-3)

`retained/window_drag.rs` turns a primary press-down without Control into a native
window move when the press lands on a `window_drag` View, or in the implicit titlebar
strip of a transparent titlebar, and nothing on its hit path takes the press. JS sees
no event, so a window moves while the JS thread is blocked and before the first
commit.

The element runs the claim after popover light dismiss and context-menu routing, and
before the composition commit and every other press step (divider, disclosure,
stepper, press, input, text, slider, list, reorder). It starts at the node hover
resolves to (`HitIndex::drag_hit`) and walks the whole path to the root, O(depth),
never visiting siblings. It claims nothing when it meets a layer, or a node that some
press step takes. `window_drag::press_interactive` covers `press`, `context_menu`,
`focus::can_focus`, TextInput, Slider, Stepper and selectable Text.
`list_press_target`, the list steps' own resolver, covers a selecting list or a
reordering one with a row under the pointer. A divider or disclosure band as the
topmost region also claims nothing. The walk covers the whole path because focus goes
to any eligible ancestor and a press marks every pressable region under the pointer.
A region nested in a Pressable therefore never claims. With no interactive node and
no layer on the path, the first `window_drag` View on it claims; failing that, the
strip claims when the titlebar is transparent and `y < titlebar.height`. Full screen
never claims.

Layers. A region inside a modal, sheet or popover never claims. A press that hits a
modal's own box (its backdrop) or a sheet's wash claims only inside the strip and,
for a sheet, outside its painted panel. A blocking layer occludes every region below
it, so no lower `window_drag` View claims while it is up. A press outside an open
popover posts its `request_close` as before, and the same press may then claim from
the region under the popover's full-window region, as a transient NSPopover's close
continues into a move (TL-0). Padding inside the popover, and an unpainted blocking
layer, still absorb the press whole.

A claim records `DragArm { origin, click_count, claim, active }`. It focuses,
presses, selects and arms nothing, so no focus or blur event is posted. It drops
stale press marks, cancels a pending Tab traversal and leaves a composition alone. The
first move with the primary button held at least `WINDOW_DRAG_THRESHOLD = 1.0` pt
from the origin (AppKit's first 1 pt step, TL-0) disarms and calls
`WindowControl::start_move`. A primary release with `click_count == 2` and no move
calls `double_click`, which applies the system's titlebar setting through GPUI. The
claim disarms on every press-down, on a move with the button up (AppKit's drag loop
swallows the release), when a window that was active at press-down deactivates, and
on a commit that destroys, detaches or hides the claiming View or resets its
`window_drag` (`commit_window_drag`, one `Option` test when not armed).

Effects go through the `WindowControl` trait. `Native` calls GPUI's
`Window::start_window_move` and `Window::titlebar_double_click`; tests install a
recorder as the `window_drag::Controls` global. The element makes the call after the
surface lease ends and while the triggering event is still current, because AppKit's
move loop and a zoom can call back into the window. A `window_drag` View takes a
hover-only hit region (border box, clipped). It joins hover and occlusion like any
region and takes no press, pressed state or `press` event. Nodes without the prop do
no new work.

The strip height is the environment's published `titlebar`, which the launch option
sets; with the standard titlebar there is no strip, so only `window_drag` Views
claim. `render_timing -- --window-drag-only` times press and release at depth 64 with
a region and without one.

### Passive popovers

A popover with `navigation: "none"` leaves the page or earlier blocking layer in
charge of focus, Escape and accessibility scope. Its content receives pointer hits
without a full-window occluder or wheel floor. Primary presses inside preserve
focus and focus-visible and still commit composition. Tab and focus-group entry
skip the subtree; menu navigation never enters it. Any button press outside the
placed box and anchor subtree requests close once and continues to the target
below. Window deactivation also dismisses it. Native dismissal suppresses paint,
hits and accessibility until the layer leaves the root, even across commits. JS
owns removal; reopen by mounting a new node.

### Combobox keys

A focused single-line input resolves its `combobox.list` to a shown single-selection
List inside a valid, non-dismissed passive popover in the same window. Resolution
is cached across keys and frames and refreshed on focus changes and relevant
commits; invalid, dangling, hidden and multiple-selection links behave as no popup.
No popup key waits for JS or moves focus from the input.

In an active window without marked text, unmodified Up/Down (Shift ignored,
repeats accepted) move the native selection without wrapping; an empty cursor
enters at the last/first item respectively. Native reveal includes unmounted
placeholder rows. PageUp/PageDown, Home/End and ordinary editing retain their input
meaning. Native highlight never writes the field text. Native text changes clear
the popup selection through core; caret-only edits and accepted `set_input_state`
requests preserve it.

Non-repeated Enter on a mounted cursor item posts `row_action`, dismisses natively
and posts `request_close`, consuming Enter without submit. With no cursor it
requests close before falling through to normal input submission. Enter on an
unmounted cursor row is consumed and keeps the popup open without events other
than the key event, because `row_action` requires a real mounted wrapper identity;
the user presses Enter again once the row mounts. Escape dismisses only the linked
popup, even inside a modal. Key events precede selection/action events and close.

Focus leaving the input dismisses after blur, including Tab and native focus
validation after hiding or removal. Tab traversal itself is unchanged. This
Tab dismissal is a **DEVIATION** from AppKit, which leaves its popup open. The
linked list uses active selection emphasis while its input owns focus; inactive
windows and dismissed popups do not receive that emphasis.

### Toolbar in the gallery

The gallery's window toolbar is the first child of the root column, above a 1 pt
hairline (borders cover every side, so the bar's bottom edge is its own View) and the
card scroller:

```
 ● ● ●  Gallery  Toolbar presses: 0  ·········flexible·········  [Count] [Pin] [Share]
```

`Gallery` and the counter are plain Text (no press, focus or selection), and the
flexible `ToolbarSpacer` keeps the items at the trailing edge, so a counter that grows
moves no item. Pressing anywhere on them drags the window through the bar's
`window_drag`. `Count` increments the counter in one text op. `Pin` toggles its
checked state and selected background. `Share` is disabled and dimmed. Each item has
its own accessibility label, and the bar is labelled "Gallery toolbar". With
`--titlebar transparent` the bar fills the 52 pt strip and starts after the traffic
lights (`useTitlebar().leading`); with the standard titlebar it is a 40 pt bar under
the system title. The bar's background and title colour follow the colour scheme,
like `ToolbarItem`'s own palette. `examples/gallery/src/toolbar.test.tsx` covers the
declarations, the presses, the disabled item, both titlebar environments and the
full-screen inset, each in at most one batch.

The gallery shows a second toolbar-role node: card 28's "Zoom" focus group. It has no
`window_drag`, so it never moves the window.

Launch. Build the bundle with `pnpm build` (writes `examples/gallery/dist/gallery.js`)
and package the runner as an app bundle as earlier on-screen checks did (the executable
renamed to `TansyGallery`, the bundle in `Contents/Resources`, ad-hoc signed). Then
start the executable with the bundle and, for the transparent titlebar, the launch
option, and run `open` on the app so it becomes the active application:

```sh
APP=/tmp/tansy-tl7/apps/TansyGallery.app
"$APP/Contents/MacOS/TansyGallery" "$APP/Contents/Resources/gallery.js" \
  --title "Tansy gallery" --width 1280 --height 860 --titlebar transparent &
open "$APP"
```

For the standard titlebar, pass `--titlebar standard` in place of `--titlebar
transparent` (omitting the option means the same). `transparent:<points>` (28..=96)
sets another strip height. Parsing is covered by `titlebar_accepted_forms_and_default`
and `titlebar_bad_values_and_repeated_flag` in `crates/tansy-runner/src/args.rs`. Every
argument is parsed before the bundle is read, so a bad value exits 2 without opening a
window.

What the on-screen check (TL-7) checks against the TL-0 reference:

- Positions within 1 pt: strip height, the traffic lights and the gap to the title,
  item height and spacing, in both titlebar modes.
- Dragging from `Gallery`, from the counter text and from the flexible space moves the
  window; pressing `Count` or `Pin` does not, and the counter shows that the press
  landed. Compare the disabled `Share` with a disabled NSToolbarItem: it takes no
  press, so a press on it drags the window.
- The card page still scrolls to its last card below the bar and hairline.
- A double-click on the bar applies the current system titlebar setting and records
  which one was set.
- Full screen: the bar keeps its 52 pt height and its leading inset falls to 8 pt;
  dragging is off.
- With the Sheet card's sheet up, the strip still moves the window, and the items are
  occluded.
- With JS blocked (the gallery's "Stall JS 3 s" button, or `examples/stall`), the
  window still drags from the bar, and the counter updates only after the stall.
- The inactive window look: items dim natively (TL-5, "Toolbar inactive dimming"); the
  gallery's own title Text does not yet declare `inactiveStyle` (see the gap below).

Known gaps. In an inactive window `ToolbarItem` dims its label and icon natively
(`inactive_style`, protocol v53; see "Toolbar inactive dimming"), but title text is the
app's own Text, so it dims only when the app declares `inactiveStyle` on it; the
gallery's `Gallery` title and counter do not yet. Item faces (the selected background)
keep their colour, which was not measured. There is no overflow menu: items shrink with flex, and an app hides items by width itself.
VoiceOver output was not heard; the published tree is checked headlessly (the toolbar
role, its items in order, labels, the disabled item and the horizontal focus group on
the wire, with native role and orientation mapping covered by the a11y unit tests).

### Combobox pointer

While a focused input's resolved popup is shown, primary press-down on a mounted
item selects it with cursor and anchor, preserving input focus. Release on the
same item posts `row_action`, dismisses natively, then posts `request_close`.
Release elsewhere and unmounted placeholders never commit. A primary release outside
the popup's placed box (on the field too) also dismisses natively and posts
`request_close`, as AppKit ends its tracking there (CB-FIX-1, N12); a release on
another item inside the popup keeps it open with the pressed item highlighted. A double-click needs
no separate action: its first release already commits. Unlinked passive lists
retain ordinary LS-3 selection and double-click activation.

Only real pointer moves track the mounted item under the pointer, without reveal.
Layout re-hover after scrolling or commits leaves the highlight alone; leaving
also preserves it. This is the design default because synthetic NSComboBox pointer
input could not be measured on the reference machine. Outside presses retain
passive-popover pass-through dismissal.

A primary press in a declared `combobox.button` subtree focuses its input without
focus-visible; the button still receives its normal press. A reverse registry is
maintained only at commit for declared buttons. Without buttons, press lookup
returns after one empty-map check; without a resolved popup, real moves return
after one cached option check. No JS response or per-frame selection work is used.

### Combobox accessibility

A single-line TextInput with a `combobox` link publishes `EditableComboBox` (macOS
AXComboBox, still a text input) unless it declares a role. It keeps a plain input's
value, placeholder, read-only state and actions. Tansy publishes no text runs for any
input, so neither kind serves AccessKit text ranges. The link, not the role, adds
`has_popup = Listbox` and a native `expanded`, which overrides a declared one.
`expanded` is true exactly while `combobox_shown()` names the input. That is only
ever the focused input, so an unfocused input reads collapsed even when JS has its
popup mounted. While the popup is shown, `controls = [list]` (macOS
AXLinkedUIElements). The relation is resolved through the host's id map at publish
time on fresh and cached frames, and only when the walk published the list:
`accesskit_consumer` unwraps every `controls` id, so a hidden or unplaced list
publishes none.

As in AppKit's NSComboBox, the AX focus stays on the input while Up/Down move the
popup cursor. There is no active-descendant redirect. The list publishes `ListBox`
and its rows publish `selected` (LS-6). A passive popover has no layer role: it is
an ordinary View, so it is transparent, or a Group when labelled. Nothing blocks,
so the page stays published, and the chevron button publishes as an ordinary button
beside the input. A dismissed popup publishes nothing. Native cursor moves,
clear-on-type, Escape, outside presses, deactivation and removal already invalidate
the snapshot cache through `replace_selection`, reveal, restyle, `dismiss_passive`,
the edit revision and the commit path. CB-5 adds no marks. A snapshot without a
shown popup pays one `Option` per published node, and a non-combobox input pays one
more field check. VoiceOver speech is not verified.

### ComboBox (JS)

`ComboBox` (`packages/tansy/src/combo-box.ts`) composes a controlled single-line
TextInput, an optional chevron Pressable and, while open, a passive popover
(`navigation: "none"`) holding a selectable, non-focusable single-mode List. The
input's `combobox.list` and `combobox.button` are anchor tokens that the emitter
resolves at flush, so opening is one batch: the layer's creates, its root append,
`list_rows` and the input's `combobox` patch naming the new list. A token with no
element yet (the list while closed) is omitted from the link. Unused, the module
contributes no byte to a bundle. Used, it adds at most 2,100 B gzip over the
components it is built from. CB-6 measured 1,643 B against a 1,800 B budget.
CB-FIX-1 measured 1,942 B: the style split and outer box cost about 125 B, the
exact-match open about 60 B, and the chevron button, popup border and flip overlap
the rest. CB-FIX-2 measured 2,092 B and raised the budget from 2,000 B: AppKit's
Return selection (the Enter marker, the selection map and its surrogate guard)
costs about 150 B. CB-FIX-3 measured 2,100 B: the chevron's glyph style cost 8 B
more than the Enter marker's dropped clear points saved. CB-FIX-4 measured 2,099 B:
the bezel's new numbers fit because the anchor and the overflow now use
`marginVertical`, and the text's half-point offset is a `top` inset rather than a
margin (a margin measured 2,101 B).

JS opens the popup on plain Down (no modifier, not Up or Alt+Down), on a chevron
press (a second press closes it), and on a text edit only with `openOnType`
(default false). It shows only while the input has focus; a blur closes it. While
it is shown, JS ignores key events, because native moves the highlight, commits and
closes. It closes on `request_close`, on a commit, and when an uncontrolled popup's
items become empty. Every close counts a serial that keys the layer, so a close and
an open in one commit mount a new popover: native never shows a dismissed one again.

Showing the popup while the text is exactly an item's `itemText` (case-sensitive, as
completion; the first such item) highlights that item and reveals it at the top in
the batch that shows it, as NSComboBox does with "Apricot" (CB-FIX-1, N11). Apple's
reference describes no matching rule for this; NSComboBox completion is
case-sensitive by default, so Tansy matches case-sensitively. It applies to
every show: Down, the chevron, `openOnType` and a controlled `open`. The field's text
and selection are not touched. The reveal is kept by identity, so a later items
change or caret move does not reveal again; a text edit or a native highlight move
drops it.

A commit (native `row_action`, from Enter on the highlight or a click) calls
`onSelect(item, index)` and closes. Return follows NSComboBox as NP-1 measured it
(rule R3, which replaces CB-0's "Return selects all"), with `completes` on or off.
A click commits exactly as Return on that row does (CB-FIX-3): CUA-3 measured
AppKit's "Ba" (2, 0), click Cherry, as (6, 0), rule 2's caret at the old end.

- **Popup closed.** Native submits: `onSubmit(text)`, and the text is selected
  whole, (0, length), whatever the caret or selection was. Already selected whole,
  nothing is sent.
- **Popup open, a highlighted row whose text differs.** An uncontrolled field shows
  `itemText(item)`, and the prior selection (location s, length l, on old length L)
  maps onto the new length N: the whole old text, empty included, becomes the whole
  new text, (0, N); otherwise a caret at the old end becomes a caret at the new end,
  (N, 0); otherwise both endpoints keep their offsets, clamped to N, and an endpoint
  that would split a surrogate pair moves back to the pair's start. The text, the
  selection (`set_input_state`) and the layer's removal are one batch.
- **Popup open with no highlight, or a highlight equal to the text.** Return only
  closes: no `set_input_state`, so the text and selection stay exactly as they were
  (a backward selection included). `onSelect` still fires for the highlighted item
  (its text is the field's); with no highlight `onSubmit(text)` follows native's
  close. This covers the exact-match highlight on open (N11): "Apricot" with the
  caret at 2 keeps (2, 0).

A `row_action` takes rules 2 and 3 whether Enter or a click sent it, so only
`submit` needs to know the popup was open. Native posts the Enter `key_down` before
every `submit` (`route_key` pushes it before the input acts), and each `key_down`
sets a marker to whether it was Enter while the popup was shown; `submit` reads it.
A marker left by an Enter native consumed without a commit (an unmounted cursor
row) is overwritten by the next key, so no clear points are needed. A click on the
row equal to the field's text only closes, as Return does; AppKit's click on such
a row was not measured. A repeated Enter, which native leaves to the input, submits
with the popup still open and changes no selection; Shift+Enter acts as Enter, and
Control, Option, Command or Fn+Enter neither commits nor submits. The prior
selection is the field's as JS last saw it in a `change_text` snapshot or
requested it. The field text never follows the highlight. `completes` (default
false) completes typing at the end of the field to the first item whose `itemText`
starts with it (case-sensitive, as NP-1 measured on NSComboBox: "Apr" completes to
"Apricot", "apr" does not), with the suffix selected; it never completes a
deletion or marked text, and it reruns on the next native snapshot when a request
was stale. While shown, the completed item is highlighted through the List's
controlled selection, which outlives native's clear-on-type, and revealed with a
`scroll_list` to the top in the same batch. The selection travels as the internal
`inputSelection` host prop: a controlled input owes a request while native's
selection differs from it, and ComboBox drops it at the next user edit.

Geometry follows CB-0, CUA-2 and CB-FIX-4 (CUA-4 C4-8). Three Views nest: an outer
box, the anchor and the field. The outer box is the layout frame and the field the
bezel drawn 1 pt outside it on every side, as NSComboBox draws a 202 × 26 pt bezel
for its 200 × 24 pt frame (the C3-2 frame-versus-drawn rule, which DP-FIX-3 applied
natively to the date field; here it is JS layout). `style` is split by key. The placement keys (`width`, `minWidth`, `maxWidth`,
`flex`, `flexGrow`, `flexShrink`, `flexBasis`, margins, `position` and the offsets)
go on the outer box, and every other key (height, border, fill, padding and the
rest) goes on the field. `hidden` goes on the outer box too. Tansy has no
`alignSelf`. The anchor is a column child of the outer box and has no size of its
own, so the outer box, not the parent's alignment, sets the field's width: a
stretching parent can no longer widen the popup (CUA-2 B4: 398 pt for a 200 pt
field in a 390 pt card). The anchor's box is the popup frame: margin-left −10 with
padding-left 9, margin-right 2, and margin-top and margin-bottom 1. The field
overflows it by margin-right −3 and margin-top and margin-bottom −2, so it starts
1 pt left of the frame (−10 + 9), ends 1 pt right of it (2 − 3) and reaches 1 pt
above and below it; its default height, 26, is the drawn bezel's, so the frame is
24. A `height` in `style` is the bezel's too, and the frame is that minus 2. With
`side: bottom`, `align: start`, `offset: 0` and `match_width`, the popup sits at
frame x − 10 (drawn x − 9), is frame width + 8 (drawn + 6) wide and overlaps the
drawn bezel's bottom by 2 pt. The existing flip places it above, overlapping the
drawn top by 2 pt. These are AppKit's numbers as CUA-3 recorded them (`cb/open-geom.txt`,
`cb/flip.txt`): NSComboBox's AX frame, which is its drawn bezel, at x 1249, 202 × 26,
its popup window at x 1240, 208 wide, its top 2 pt above the drawn bottom, and,
flipped, its bottom 2 pt below the drawn top. Before CB-FIX-4 the 22 pt field was
both frame and bezel, with the popup at its x − 10, overlapping it 1 pt below and
2 pt flipped. The x, the width and the 1 pt below keep their relation to the frame,
and the flipped 2 pt keeps its relation to the drawn top, so the overlap below the
drawn bezel grows from 1 pt to 2 pt, as AppKit's.
`the_popup_is_the_frame_width_plus_8_and_overlaps_the_drawn_bezel_by_2` lays out
these boxes natively in a stretching 390 pt column, and
`the_combobox_bezel_overflows_its_24_pt_frame_by_1_and_the_ring_lands_on_it` checks
that the next sibling follows the 24 pt frame and that the TI-1 ring surrounds the
drawn bezel.
Height is `min(item count, visibleItems (5)) × itemHeight (18) + 10`. The popup
has a 1 pt border and 4 pt padding, so rows stay 5 pt inside its edge. The border
is RGB 168 in Light (CUA-2) and 107 in Dark. The Dark value is the ≈1 pt rim
(101–113) in `dark-cb-native.png`; AppKit also draws a ≈0.5 pt near-black line
outside that rim, which Tansy does not. Radius 13, fill RGB 230,231,230 (Light) or
85 (Dark), and text 34 or 230.
The field's bezel line is RGB 243 on a fill of 255 in Light, and 40 on a fill of 30
in Dark, the date field's bezel pair (CUA-3 C3-12, replacing CB-0's 198 and 48).
Its corner radius is 6.375, AppKit's text-field bezel corner (CUA-4 C4-7; see
"Ring radius" under the text-field focus ring). The text input is 20 pt tall,
centred in the bezel and moved 0.5 pt down by a `top` inset: CUA-4's captures put
AppKit's cap-height centre 0.25 pt below the bezel's centre and Tansy's 0.25 pt
above it. The headless layout test checks the input lands 3.5 pt below the drawn top.
The chevron sits in a rounded button 23.5 × 17.5 pt, radius 5, whose right edge is
5 pt inside the drawn bezel's outer edge (1 pt line + 4 pt margin), 4 pt below its
top and 4.5 pt above its bottom (centred with a 0.5 pt bottom margin), as CUA-4
measured NSComboBox (`cb/light-n-plain-closed.png`: button columns 365–411 against
the line at 420–421, rows 26–60 against the lines at 18–19 and 68–69, at 2×). CUA-2's
"3 pt inside the field's edge" held for the old 22 pt field and is replaced.
Its fill is RGB 236 in Light, measured in `cb-native-typed-Ap.png`, and 47 in Dark,
AppKit's value: a lift of 17 over the field's 30.
AppKit draws a 7.5 × 4.5 pt chevron centred in the button (CUA-3 C3-11); the
button declares the native `chevron` mark (see "Native chevron mark" below).
Focus ring: the field View (input and chevron), not the borderless input, carries
the native text-field ring after a click, a chevron press or Tab, as NSComboBox
does. CB-FIX-1 found no ring at all; TI-1 (Text-field focus ring, below) closed it.
The highlight is native list selection paint (system accent) with white
`selectedStyle` text; its radius is the native 6, not CB-0's ≈ 9, and it spans the
row inset by the popup's 5 pt padding. At 50 items or more the list is windowed.
Visual parity is CB-7's on-screen check.

### SearchField (JS): frame and bezel (SF-1)

`SearchField` (`packages/tansy/src/search-field.ts`) splits `style` the way ComboBox
does. The placement keys (`width`, `minWidth`, `maxWidth`, `flex*`, margins,
`position` and offsets) and `hidden` go on an outer box, the layout frame. Every
other key styles the rounded bezel inside it, which has −1 margins on all sides, so
it draws 1 pt outside the frame. Its default `height` is 26, so the frame
is 24. A `style.height` is the drawn bezel's, as on ComboBox. The bezel stays the
TextInput's parent, so the native ring still surrounds it (TI-1 below).

**Probe** (`/tmp/tansy-jsp1/probe/sf.swift`, macOS 26.5.1). A borderless window
that is never shown is drawn at 4× with `displayIgnoringOpacity`, in Light and
Dark. Both appearances give the same geometry. At regular size an NSSearchField's
`fittingSize` and `sizeToFit` height is 24, the same as NSComboBox's and
NSTextField's. (At small size with the small system font its `fittingSize` is 22;
Tansy exposes no control size.) Its bezel line draws from 1 pt outside the frame to the frame, so it is
26 pt tall. The 22 pt frame that CUA-4's native app showed came from that app setting
`height: 22` on the field; forced to 22, AppKit draws a 24 pt bezel. Measured from
the drawn left edge at regular size:

| Part                             | AppKit                                                | Tansy                                                                             |
| -------------------------------- | ----------------------------------------------------- | --------------------------------------------------------------------------------- |
| Magnifier ink                    | 12.5 × 12.5 pt from x 8.5                             | emoji `🔍︎` at 10 pt: 12.5 pt ink from 1 + 6.75 + 0.75                              |
| Text pen (value and placeholder) | x 25 (`searchTextRect` 22 + 2 in the frame)           | 1 + 6.75 + 14 advance + 3.25 gap                                                  |
| Cap-height centre                | 0.25 to 0.375 pt below the bezel centre               | input centred, `top: 0.5` (as ComboBox)                                           |
| Cancel ink                       | 13 × 13 pt, ending 6.5 pt inside the drawn right edge | `⊗` at 16 pt: 12.75 pt ink, ending 1.5 pt inside a 16 pt button, `paddingRight` 4 |

The glyph numbers on the Tansy side are CoreText's (`probe/ink.swift`). They match
CUA-5's capture of the old 15 pt magnifier, which GPUI draws as the colour emoji with
18.5 pt of ink starting 9.5 pt in (CoreText predicts 9.25). Bezel colours, the emoji's
colour and the rendered layout are not checked on screen. Used, SearchField adds
605 B gzip (ceiling 610), up from 433 B. The frame box and SearchField's own copy of
ComboBox's placement split cost about 125 B of that. DARK-POLISH (below) later set the
bezel colours from a probe and left the field's text colour to the native inks.

### Text-field focus ring (TI-1)

AppKit rings an editable NSTextField, NSSearchField or NSComboBox while it is the
first responder of the key window. A click shows the ring as well as Tab does, and
an inactive window hides it. Before TI-1, Tansy drew nothing for any of the three,
not even after Tab: TextInput declares no default `focusStyle`, and Tansy had no
native ring for inputs. A click also left focus-visible off, so a declared
`focusStyle`, such as the gallery fields' `fieldFocus`, showed only after Tab or a
key.

**Rule.** `focus::is_text_field` is an editable single-line TextInput whose
accessibility state does not declare it disabled. `Focus::text_field` caches that
answer for the focus target: `change_focus` sets it, and `refresh_text_field` re-reads
it after every commit (one tree read), so an `editable` or accessibility patch takes
effect in that commit. `Focus::shows_ring_on` is true for the focus
target of an active window while it is keyboard-visible or a text field. It is the
single predicate behind `focus_style`, overlay cursors, paragraph activity and the
slider and stepper rings, so all of them agree. `window_active` restyles a text field
too, so its overlay leaves and returns with activation. `Focus::visible`, the
keyboard modality, is unchanged: a click never sets it, so a modal or menu opened
after a click in a field still focuses its first control without focus-visible.
Buttons, sliders, steppers and lists keep the keyboard-only rule. So do read-only and
multiline inputs: AppKit's read-only fields refuse first responder, and a text view
has no ring. So does a TextInput that declares `accessibilityState.disabled`:
`TextInput()` keeps it focusable, unlike the controls TL-9 strips, and AppKit's
disabled fields refuse first responder. The date field is a Stepper and keeps its rule (no whole-field ring,
A7).

**Protocol.** A declared `focus_style` on an editable single-line TextInput now applies
after pointer focus, as Chromium's `:focus-visible` matches text inputs after a mouse
focus. The Focus-visible bullet in `docs/protocol.md` ("Pointer focus alone does
not") does not say this yet. No wire field changed, and no protocol version change
was made.

**Ring.** While the focused text field shows its focus style and declares no
`focus_style` of its own, paint rings one box. A declared overlay is the field's
indicator, as for Slider and Stepper.

- **Box.** The input's own box is used when it paints a border or a fill. Otherwise
  the parent's box is used when the parent paints a border, which is the bezel View a
  SearchField and a ComboBox draw around their borderless input. Otherwise the
  input's own box is used. The rule reads retained `Decoration`, so no wire field
  names the box.
- **Geometry.** The ring is one border-only quad from 2 pt outside the box's border box
  to 1.5 pt inside it, 3.5 pt wide. Its outer corner radius is the box's plus 2.75
  (`FIELD_RING_RADIUS_OUTSET`, CB-FIX-4), clamped to half the ring's shorter side as
  the box's own radius is: a pill-shaped box would otherwise ask for more than half
  the ring's height, and `Window::paint_quad` passes radii on unclamped. Concentric corners
  (plus 2, TI-1's rule) were 0.75 pt tighter than AppKit's; see "Ring radius" below.
- **Colour.** `keyboardFocusIndicatorColor` at its own alpha, which is
  `SelectionColors::stepper.ring`, multiplied by the box's inherited opacity.
- **Order.** `record_node` defers it before the box's border, so it pops after the
  box's children and border, under the ancestors' clip. AppKit's ring tints the bezel
  line rather than sitting under it, and the ring stays below later siblings and
  layers.
- **Cost.** `field_ring` runs once per frame: nothing without a focused text field,
  otherwise one focus-style check and at most two slot reads. The paint loop adds one
  slot comparison per painted node and calls the out-of-line `record_field_ring` for
  the one ringed box. The per-node comparison was not benchmarked, because this task
  ran no release builds. A live focus target can lack derived state (observed for the
  outline headless fixture's row input; the cause was not traced). Nothing paints
  such a node, so nothing is ringed.

**Probe** (`/tmp/tansy-ti1/probe/`, macOS 26). These are windowless 2× and 8× bitmaps:
`displayIgnoringOpacity` draws the bezel and `NSFocusRingPlacement.only` with the
cell's `drawFocusRingMask` draws the ring. That forced path measures geometry and
colour only. `cacheDisplay` draws no ring, and no probe saw AppKit decide when to
draw one.

- **Bezel line.** For NSTextField, NSSearchField and NSComboBox alike, the line runs
  from 1 pt outside the control frame to the frame. Its outer radius is about 6.5.
- **Ring extent.** It runs from 3 pt outside the frame to 0.5 pt inside it, which is
  2 pt outside the bezel line's outer edge and 1.5 pt inside it. It is the same for
  all three controls and for both appearances.
- **Ring radius.** The outer radius is 9 (fit from rows and the 45° diagonal); the
  inner radius is about 4.7. TI-1 used the box radius + 2. CB-FIX-4 replaced that
  with the measured offset below.
- **Colour.** `keyboardFocusIndicatorColor` is sRGB (0, 103, 244) at alpha 0.498 in
  Light and (26, 169, 255) at 0.498 in Dark. The ring composites exactly at that
  alpha: 119, 170, 241 over a 237 window and 108, 159, 230 over the 215 bezel line.
- **Read-only and disabled.** NSTextField reports `acceptsFirstResponder` false when
  read-only or disabled, and NSSearchField and NSComboBox when read-only (disabled was
  probed on NSTextField only). That is the basis for leaving them unringed.

**Ring radius (CB-FIX-4, from CUA-4's on-screen captures).** CUA-4's row fits
(`radius.py` for a bezel line, `ringr.py` for a ring, 0.25 pt steps) read AppKit's
bezel as 6.25 and its ring as 9.0 on NSTextField, NSSearchField and NSComboBox
alike, and Tansy's ComboBox as 5.75 and 7.75 (radius 6, ring 6 + 2). Those fits
read GPUI's quads low: an emulation of the pinned `quad_fragment` (SDF anti-aliasing
at 0.5 device px, `gpui_apple/src/shaders.metal`) reproduces CUA-4's Tansy captures
row for row (bezel 6 at RGB 243, SearchField bezel 7 at 198, rings 8 and 9) and
reads a declared 9.0 ring as 8.75. Matched against the same emulation over the rows
a circle can fit (bezel rows 1–8, ring rows 1–11, squared error 0.005 and 0.003),
AppKit's bezel is a 6.375 pt corner and its ring a 9.125 pt one, which the fits read
as 6.25 and 9.0, AppKit's own readings. AppKit's first row (and the bezel's tenth)
sits further in than any circle allows, which looks like a continuous corner a quad
cannot draw. So SearchField and ComboBox declare 6.375 and the ring adds 2.75. That
offset is empirical: AppKit has the one text-field bezel radius, so nothing measured
separates "bezel + 2.75" from a fixed 9.125 or another rule, and a box of another
radius gets the offset untested. With the extent fixed at 3.5 pt, GPUI's inner
corner is 9.125 − 3.5 = 5.625, against the ≈4.7 TI-1's probe fitted; a uniform
border quad cannot draw both. Scripts and emulation: `/tmp/tansy-cbfix4/probe/`.

On-screen only: the ring's look beside a real NSTextField at 1× and 2×, Dark's
resolved colour, the ring after a click and after Tab in each of the three components,
and the ring hiding when the window deactivates.

### Disabled controls and window drag (TL-9)

A press on a disabled control takes the press and moves nothing, as AppKit's
disabled controls do. A View or Image whose `accessibility.state.disabled` is true
carries the `Interest::DISABLED` flag. Paint records its clipped border box with
`HitIndex::push_disabled`, right after the node's own region if it has one. The box
goes into a list beside the hit regions, not into them, and stores how many regions
were recorded before it: it lies above those and below every later region. Only
`HitIndex::drag_hit` reads the list. When a disabled box contains the press above the
topmost region (below the popover's full-window region when the press has just
light-dismissed one), the claim returns `Taken`. A box under a modal or sheet barrier
lies below it, so the barrier's strip rule stays as before. A region painted inside a
disabled node lies above its box; that region's claim walk meets the disabled node,
and `press_interactive` also counts a live disabled state as taking the press.

Hover, pressed state, focus, cursors, context-menu presses and press delivery never
see the list, so they stay byte-identical. A disabled child of a hoverable or
pressable ancestor still hovers, shows the cursor of, and delivers its press to that
ancestor. JS sends a disabled control no press, focus, overlay or cursor (the
disabled `ToolbarItem` among them), so the box is its only record.

The flag comes from `Interest::new` on every props refresh. An accessibility-only
commit skips that refresh, so every live change with `accessibility` set re-reads
the flag alone (`Renderer::refresh_disabled`, one slot lookup). Every commit draws a
frame, so the next frame applies the rule. Cost for a tree without disabled nodes:
paint tests one mask, `POINTER | DISABLED` in place of `POINTER`, so each node still
pays one branch; `Region` stays 56 bytes and `NodeState` 200; the list stays empty
and is cleared with the frame. A press-down adds one empty-list test. With disabled
boxes, a press-down costs O(painted disabled boxes), as `scroll_chain` costs
O(painted scroll containers). The claim walk stays O(depth).

Not covered: disabled Text and TextInput nodes record no box; only View and Image
content does. A disabled TextInput is still a TextInput, which the walk treats as
taking the press whenever a region of it is hit. `Interest`'s byte is now full.

### Date field paint

DP-3. A Stepper with `date` set is drawn by `retained/date_field.rs` and one
`date.is_some()` branch in `record_stepper`. Nothing else changes for a numeric Stepper
or any other node: style conversion reaches the date code only from the existing
Stepper kind match, and paint only from `Interest::STEPPER`. Date leaves have no
`NodeState` field. Their state is a `HashMap<NodeId, _>` in the renderer, filled at
restyle and emptied in `retire_resources`, and only while it is nonempty.

The text comes from the environment locale. `Surface::flush_environment` hands each
published snapshot to `Renderer::set_locale`, which compares the `Locale` value and
does nothing when it is equal. Bounds, appearance and time-zone republishes carry an
equal locale. A different locale moves a renderer-local revision, parses
`date_pattern` once, drops the widest-text cache and restyles only the date leaves.
A surface without an environment controller uses `Locale::en_us()`. The segments are
`M` unpadded, `MM` and `dd` zero-padded and `y` the full year (at least one digit).
Each digit maps through `digits`, and literals, bidi marks included, are kept as
written.

Layout. The widest text puts the widest of the ten locale digits, shaped one by one, in
every digit position: four for the year, two each for month and day. Without arrows the
intrinsic width is that text plus 2.5 pt left and 3 pt right (DP-FIX-3, CUA-3 C3-2: the
Trip capture's 77.5 pt frame becomes `AppKit`'s 79). With arrows it is the text plus a
2 pt left inset and an arrow column of a gap, a face and a margin. There is no
control-size prop, so the font size picks one of two measured columns and scales it by
font size over the column's own size: below 12 pt the small one (11 pt: the regular
gap × 11/13, 13 × 16 face, 2 pt margin, 22 pt tall, no bezel inset; DP-FIX-3, C3-1,
DP-FIX-5, C4-3), from 12 pt the regular one (13 pt: 6.75 pt gap, 13 × 20 face, 3.5 pt
margin, 26 pt tall, 1 pt bezel inset; DP-FIX-1). The step at
12 pt mirrors `AppKit`'s control sizes. A patch of `date.arrows` restyles the leaf. The
height is `ceil(1.2 × size) + 5` for the field alone, or the larger of that and the
column's height with arrows. The default
font is the 13 pt system font, not the protocol's 14. `layout::native_intrinsic`
applies the result as the Stepper frame is applied: rounded once to device pixels, a
declared side wins, and on an auto axis the frame is also the minimum. The width is
measured once per (locale revision, font), needs 11 shapes, and never depends on the
value. A value change, a typed digit or a moved cursor therefore does no style or
layout work. GPUI's text system is bound at the first `layout`, because
`convert_styles` has no window.

A8 against the system font's `CoreText` advances (widest digit 4: 8.290 pt at 13 pt
and 7.144 pt at 11 pt; `/` is 3.885 pt and 3.416 pt; DP-FIX-1 re-measured every digit
with `CTFontGetAdvancesForGlyphs` on macOS 26.5.1):

| Size                       | Computed  | A8      | `sizeToFit` on macOS 26.5.1 |
| -------------------------- | --------- | ------- | --------------------------- |
| Regular, with arrows       | 99.3 × 26 | 99 × 26 | 98 × 26                     |
| Small (11 pt), with arrows | 86.7 × 22 | 86 × 22 | 86 × 22                     |
| Field only                 | 79.6 × 21 | 79 × 21 | 78 × 21                     |

GPUI's test shaper has fixed advances, so unit tests check these numbers, and the slot
geometry below, from the measured advances; the windowed tests check the formulas under
the test shaper.

**Segment slots (N1, N2).** Each segment sits in a fixed slot of its digit count times
the widest digit's advance (two for month and day, four for the year, whatever the
padding), its digits right-aligned in it; each literal takes its shaped advance between
the slots. The slots tile the widest text exactly, so nothing moves with the value, and
a narrow value leaves the slack on its left ("17/ 11/2026" in d/M/y). With the
measured advances a right-aligned "17" inks 6.1 pt from the field's left edge (CUA-2:
6.0) and the year's last digit inks 7.5 pt short of the arrow face (CUA-2: 7.5). The
line is still shaped once per shape key: `Slots::new` lays the pieces out from the
shaped line's own positions at that reshape (sorted by their shaped x, so bidi marks
keep their visual order) and keeps one shift per piece, shared with each recording by
`Arc`. A quiet frame or a recolour computes nothing. `DateRow::paint` paints the glyphs
itself, as GPUI's line painter does (same baseline, `paint_glyph` and layer), adding its
piece's shift and its run's colour to each glyph and skipping transparent ones.

Shaping. Each leaf holds one `Arc<LineLayout>` from `layout_line`. Its key is the
value, the pending digits shown, the locale revision and the font (size and weight
bits). Colour is not in the key: `LineLayout::paint` takes the decoration runs at paint
time. Selection, focus, window activation, appearance and opacity never reshape, and a
quiet frame shapes nothing. GPUI's frame cache does not own the layout.

Paint. The order is the bezel, the arrow face, the selected-segment fill, then the text.

- **Bezel (N3).** A rounded rectangle with a 1 pt border behind the text area. With
  arrows: the leaf less the arrow column, and the column's inset (scaled) off the top
  and bottom: 1 pt at the regular size, 24 pt of the 26 pt frame, and none at the small
  size, the whole 22 pt frame, 3 pt above and below the 13 × 16 face (DP-FIX-5, CUA-4
  C4-3: `AppKit`'s small border rows span its 22 pt frame, where Tansy's inset bezel was
  20). The frame, the face and the centred text do not move. The outer radius is 6.5 at
  both sizes (C4-2: one fit of the 2x corner reads `AppKit`'s 6.25 regular and 6.5 small,
  and Tansy's known 4.5 and 6 pt corners 0.25 low). Without arrows it is drawn 1 pt outside the leaf on
  every side, as `AppKit` draws an 81 × 23 bezel for its 79 × 21 frame (DP-FIX-3, C3-2;
  TI-1 found the same for text fields), with a 6 pt outer radius fitted to an
  offscreen `NSDatePicker` probe. Layout, hit-testing and the intrinsic size keep the
  frame, so a parent that clips tightly cuts the outer point off. Its edges snap to
  device pixels. Light: fill 255, border 243; Dark: fill 30, border 40 (the CUA-2 captures), so
  the Dark label ink (223) never sits on a white card. The pair is
  `StepperColors::bezel` and `bezel_border`, which `SelectionColors::with_appearance`
  picks with the rest of the Stepper chrome (DP-FIX-1b). A disabled field keeps its bezel and dims its
  ink and arrows, as a disabled Stepper dims its face; TextInput has no native disabled
  look to match. The bezel paints over the leaf's own declared background and border.
- **Arrows (N4).** The face is the Stepper chrome (`record_chrome`) on the column's
  face (13 × 20 at 13 pt, 13 × 16 at 11 pt), centred vertically and the column's margin
  in from the right edge, with chevrons drawn 7.5 pt wide (about 4.5 tall) at both
  sizes, as the 11 pt capture and probe show, in their own round-cap, round-join shape
  with NSDatePicker's stroke (`Chevrons::Date`, DP-FIX-7, below; a numeric Stepper
  keeps `Chevrons::Numeric`). While the window is inactive the chevrons grey as a numeric Stepper's do
  (C3-3, below). There is never a ring, because a date field has no whole-field focus
  ring (A7). `stepper_geometry` returns the arrows' hit area, `NSStepper`'s frame: from
  the reach left of the face (3.5 pt at 13 pt; 2 pt at 11 pt, derived from the small
  `NSStepper`'s 17 pt frame, not clicked) to the leaf's right edge, the full height,
  split at the face's middle. It returns `None` without arrows.
- **No dimming (N5).** A date field never dims an arrow at min or max, as
  `NSDatePicker` does not; a step at the bound changes nothing and posts nothing.
- **Text.** One `PaintOp::Date` names a `Scratch::date_rows` entry: the shaped line,
  its origin and at most three colour runs. The origin is the left inset in from the
  left (2 pt with arrows, 2.5 pt without) and centred vertically, without arrows 1 pt
  (scaled) above centre, so the digits' ink centres in the frame as `AppKit`'s does in
  the Trip capture (a centred line box inked 1 pt low). It is snapped to device pixels. The ink is the declared `color`,
  otherwise the appearance's label ink (`SelectionColors::stepper.ink`, or
  `disabled_ink` when disabled).
- **Clip.** The text and fill are clipped to the leaf inside the clip in effect. A
  leaf with nothing visible records nothing.

The selected segment is the renderer's cursor, by default the pattern's first segment.

- **Fill and white ink.** These show only while the leaf is the emphasized focus
  target: focused in the active window, with the surface holding GPUI focus (A7). The
  fill is `content_active`, the system accent (the list selection lane), and the ink is
  `alternate_selected_text`. The fill covers the segment's whole slot plus 1 pt a side
  (18.6 × 16 pt for a two-digit slot at 13 pt; CUA-2: 18.5 × 16), 16 pt scaled with the
  font and centred on the line box, with a 4 pt radius, its edges snapped to device
  pixels. In an inactive window there is no fill and no grey.
- **Pending digits.** A buffer paints its digits unpadded (typed leading zeroes
  collapse into the value, so a zero buffer paints one `0`; NP-1 R2), right-aligned in
  the full slot under the full fill.
- **Empty buffer.** It keeps the committed text's glyphs and space but paints them
  transparent, still selected, under the full slot's fill (NP-1 R1).

DP-4 drives `set_date_cursor` and reads `date_segments`, the latest recorded segment
rectangles in pattern order, for hit-testing. Tests drive both now.

Measured by CUA-2 from captures; not yet checked on screen after DP-FIX-1: the slot
widths and ink positions under the real font, the bezel's look in both appearances, and
the smaller chevrons. Not yet checked on screen after DP-FIX-5: the 6.5 pt with-arrows
corner, the small bezel's full 22 pt height, and the Dark inactive 161 chevrons.

### Grid focus groups

A `focus_group` with `columns` (protocol v47) is a grid. `group_key` already walks from
the focused target up to the group, and it remembers the node it came from, which is the
current cell. `grid_destination` handles the four arrows; Home/End fall through to
`group_destination` unchanged. It makes up to `columns` sibling steps toward the target
and probes that cell with `cell_stop`. A target past the grid's ends consumes the key
without a move (DESIGN §3.3; the cells between would be a sideways move in the row). If
the target exists but has no stop, it walks back toward the current cell with sibling
links and takes the first cell that has a stop (AppKit's clamp, DP-0 A10). `cell_stop` returns the cell itself, a nested group's entry,
or the first stop in the cell's subtree.

Left/Right at the first or last cell with `wrap` restart from the opposite end
(`grid_wrap`). Every sibling step and every probe is counted in `focus.visits`. The
DP-7 tests bound a key at 4·(`columns` + depth) visits over 1,000 cells and 100 keys,
including sparse grids where both walks run their full length. Calendar dates outside
min/max are simply not focusable, so Up/Down onto one lands on the nearest in-range
date between, and stays put when there is none.

### Date field keys

DP-4. The keyboard, pointer and pending-digit timer of a date Stepper. All of it is
native and runs with JS blocked: typing, stepping, the timer commit and held arrows
store the value in core, post `value_change` and repaint without a JS round trip.

**Segment cursor.** `DateFields` keeps it for the one focused date leaf: the leaf
(`focused`), its selected segment and its edit buffer (in the leaf entry DP-3 paints
from), and a generation that moves on every buffer edit and clear. The buffer is one
private `Buffer`: the `PendingDigits`, the value revision it started against and
whether the timer runs for it (`armed`), so clearing it clears all three. `Renderer::settle_date` keeps it in line
with Tansy focus. A blurred leaf commits its buffer and loses its cursor, so its next
focus starts fresh. A newly focused leaf enters at the pattern's first segment, or its
last when the key was Shift-Tab. On window deactivation the focused leaf commits. A
buffer whose value revision moved (JS replaced a controlled value) or whose leaf became
disabled is dropped, never committed. Destroying the leaf drops the buffer with no
event. `Surface::arm_date_timer` runs the settle; `arm_stepper_timer` calls it first,
so every site that already re-arms the Stepper hold (key dispatch, presses, commits,
`cancel_press`) settles the cursor too, and the activation observer calls it after
`window_active`. With no date leaf the settle is one emptiness test.

**Keys.** `route_date_key` is the first of `navigation_key`'s alternatives, so it runs
after layer cancel, the menus and type-ahead, and before reorder, list and group
navigation, Tab traversal and Enter/Space activation. It is reached only when the
renderer has a date leaf, and acts only when the focus target is one (one hash
lookup). `date_key` is `#[cold]`. Up/Down with Alt, Cmd or both (no Shift, Control or Fn) step
exactly as Up/Down do, as `NSDatePicker` does (A9; Alt+Cmd from CUA-3 C3-4); they never
open a `calendarOverlay`, whose JS opens only on an unmodified Return. Every other chord
with Control, Alt, Cmd or Fn has no field meaning. Key events still reach JS for every key,
consumed or not.

| Key                                                                    | Behaviour                                                                                                                                                                                | Consumed           |
| ---------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------ |
| Right / Left                                                           | Commit or discard, then the next or previous segment, wrapping.                                                                                                                          | yes                |
| Tab / Shift-Tab                                                        | Commit or discard. Inner: the next or previous segment. At the last (first) segment, ordinary traversal leaves the field (R3).                                                           | inner yes, edge no |
| Up / Down, OS repeats included; also with Alt, Cmd or both (A9)        | `adjust_stepper`: commit or discard, then `Tree::step_stepper_date` on the same segment (NP-1 R1.6). An unchanged value posts nothing.                                                   | yes                |
| Digit (`key_char` `0`–`9` or one of the locale's digits)               | `PendingDigits::push` (NP-1 R2). `Pending` and `Rejected` (the digit dropped, the buffer kept open) arm the timer again from this key; `Complete` commits at once and keeps the segment. | yes                |
| A pattern literal's character (no whitespace, no bidi or format marks) | Commit or discard, then the next segment. At the last segment it only commits.                                                                                                           | yes                |
| Backspace / Delete                                                     | NP-1 R1: drop the buffer's last digit, or start a buffer of the displayed digits minus the last. Cancels the timer and never arms it.                                                    | yes                |
| Escape, Home, End, PageUp, PageDown, Enter, Space, letters             | No field meaning; routing is unchanged and a buffer stays pending.                                                                                                                       | no                 |

**Digits (NP-1 R2, replacing A3).** For digit d on buffer b (no buffer counts as
b = 0), c = b·10 + d is checked against the segment's real range for the current other
segments: day 1 to the month's length, month 1–12, year 1–9999.

- **c in range:** the buffer becomes c, complete when c·10 exceeds the maximum, so by
  value, not digit count. Day `4` and day `0`,`5` commit at once; day `3` in November,
  day `0`,`2`, month `1` and month `0`,`1` wait. The same rule completes a year at four
  value digits, so typed leading zeroes do not count (`0`,`0`,`2`,`0` waits as year
  20; NP-1 did not measure this).
- **c = 0:** the buffer is a zero buffer, shown as one `0`, with the timer armed. It
  never stores: a commit discards it.
- **c out of range:** the digit is dropped and nothing of it paints. The buffer stays
  open and unchanged, and the timer restarts from this key, so November `3`,`1`,`0` is
  the 30th, and `3`,`1`,`2` commits the 3rd 500 ms after the `2`.

**Backspace (NP-1 R1, replacing A5).** With no buffer, Backspace starts one from the
stored field's displayed digits minus the last (`PendingDigits::backspaced`, given
whether the pattern pads the segment): `17` leaves 1, a padded `05` leaves a zero
buffer, an unpadded `5` leaves an empty buffer and year `2026` leaves 202. With a
buffer, it drops the last digit, and one digit becomes empty. Backspace never arms
the timer and cancels a pending one, so its remainder waits for the next key or a
blur: typed `1`, Backspace never commits, and `1`,`2`, Backspace leaves 1 until blur.
A digit after it appends under R2 (`17`, Backspace, `2` is the 12th at once; padded
`05`, Backspace, `2` waits as `2`).

**Commit or discard.** A commit is `PendingDigits::commit` against the live value,
min and max, stored through `Tree::set_stepper_date` when the value changes. A buffer
of at least 1 stores literally: Backspace on year 2026 and a blur store year 202. The
whole date then clamps to `[min, max]` (A4). An empty or zero buffer is discarded and
the stored value shows again. Commit points: `Complete`, the timer, a segment move,
Tab, a separator, Up/Down, blur, window deactivation and any primary press
(`press_date`, at the press's start, beside the composition commit). A day step moves
one epoch day (`civil::date_step`), so it carries across months as `NSDatePicker`'s
does: `17`, Backspace, Down commits the 1st, then steps to October 31.

**Paint.** A nonempty buffer paints its digits unpadded, right-aligned in the
segment's full-slot fill (a zero buffer paints `0`); an empty buffer paints the fill
only. A rejected digit changes nothing on screen.

Decisions:

- **Controlled replacement.** A value request from JS while digits are pending drops
  the buffer: the digits were typed against a value the user no longer sees. Core's
  reply is the only event.
- **Backspace and the timer.** Only a buffer a digit last edited is armed. A buffer
  Backspace left, empty or not, has no deadline and requests no frame until the next
  key or blur (NP-1: a Backspace remainder survived 1.7 s and committed only at blur).
- **Delete.** Forward Delete does what Backspace does. NP-1 did not measure it.
- **A separator at the last segment** commits and stays, as Tab does not wrap.
- **Shift-Tab entry.** The key sets an entry flag. The surface's settle after the key
  consumes it when it focuses a date leaf, and otherwise clears it, unless a list
  traversal is still pending (`focus.traversal`). That traversal lands later
  (`finish_traversal`), and should then still enter at the last segment. No test covers
  the list case. Every primary press clears the flag, so a field a press focuses
  always enters at its first segment.
- **Event order on blur.** A blur by Tab or by a press commits before focus moves. Any
  other blur (focus validation after a commit, a modal restore) commits at the next
  settle, so its `value_change` follows the `blur` event.

**Timer (A1).** `Surface::date_timer` owns at most one task. `arm_date_timer` compares
the renderer's `date_deadline()` (the buffer generation while an armed buffer exists,
else `None`) with the generation it armed. A different one drops the task, which cancels it,
and spawns one `background_executor().timer(500 ms)`. The wake checks its generation
again, commits through `expire_date` (a zero buffer is discarded), re-arms (to nothing)
and notifies for a frame. An
idle field arms nothing and requests no frame. A fatal apply, window close and app quit
cancel it with the Stepper timer. Tests drive it with `advance_clock`.

**Pointer.** Any primary press first commits pending digits. A press on a date leaf
outside its arrows' hit area takes pointer focus (not keyboard-visible) and selects the
segment under the pointer, else the horizontally nearest one, from the slot rectangles
the latest recording kept (so `date_segments` is now a test probe only). That press is
not consumed (B1, `StepperPress::DateText`): it then marks and presses the pressable
ancestors under it, as `renderer.press` does, and its release delivers their `press`,
so a `calendarOverlay` anchor View opens on a click on the text, as `NSDatePicker`
does. It starts no input caret, text selection, slider, list-selection or reorder
gesture, and claims no window drag. A press on a disabled, hidden or out-of-scope field,
or in an inactive window, stays consumed whole. A press in the gap between the bezel's
right edge and the arrows' hit area (3.25 pt at 13 pt) takes pointer focus and is
consumed, with no segment change, no step and no ancestor press, so no overlay opens
(DP-FIX-3, C3-5: `AppKit` did nothing there on a focused picker; that the gap focuses an
unfocused field follows `NSWindow` giving a clicked control first responder and was
not observed). A press on the arrows steps the
selected segment and is consumed: it never opens the overlay (`AppKit`: arrows step,
never open). A field the press just focused has no cursor yet, so that is the
first segment. The hold stores the segment at press-down, and its repeats step it even
if a key moves the cursor. Core's `repeatable` is exact in date mode for every segment
(any step moves towards its bound), so a held arrow stops at max or min. Arrows never
dim in date mode (`stepper::Unavailable::of`, CUA-2 N5, reversing DP-4's dimming).

**IME.** The leaf registers no platform text handler (`focused_input` is `None`), so
digits arrive as plain key events. A digit outside ASCII and the locale's own ten is
not accepted.

**Core.** Two O(1) native setters, beside `adjust_stepper`: `Tree::step_stepper_date`
(`civil::date_step`, returning `StepperAdjust`) and `Tree::set_stepper_date` (clamped
to `[min, max]`). Neither changes the tree revision. Both refuse a missing node, another
kind, a numeric Stepper (`StepperAdjustError::NotDate`), a disabled one and an
exhausted value revision, leaving the tree unchanged.

Not verified: every pointer rule (DP-0's pointer calibration was blocked, so they are
the design defaults), and the look of a pending or blank segment on screen. DP-9
checks both.

### Date calendar

DP-8 adds no native code beyond the `grid` role mapping. `DateCalendar`
(`packages/tansy/src/date-calendar.ts`) is a JS composition: a header row (the
abbreviated standalone month name, `months_standalone_abbreviated` from v49, and the
year in locale digits, "Nov 2026" as AppKit shows it; its spoken label, and the grid's
default label, keep the full `months_standalone` name; then Previous month, Today and Next
month, which are pressable, unfocusable Text), a weekday row from
`weekdays_standalone_short` (v49: "Su Mo Tu We Th Fr Sa", AppKit's two-letter row)
rotated by `first_weekday`, a 1 pt hairline, and a grid View that declares role `grid` and
`focus_group: {orientation: "both", columns: 7, wrap: false, activation: "automatic"}`.
The grid always holds 42 cells (six rows) starting on the first weekday on or before the
1st, grey days of the adjacent months included. Each cell is a pressable, focusable View,
absolutely placed on an 18.5 × 18 pitch, that holds one pressable Text with its digits
(accessibility-hidden, so the cell's label is all a reader hears), so a cell costs three
nodes (View, Text and Raw). The View is the selected fill and carries the ring, the
press that native's keys send and the accessibility; the Text is the cell's pointer tile
(DP-FIX-4, C3-9, below). A cell's
label is the long date formatted in JS from `long_date_pattern`, `months`, `weekdays`
and `digits` with the v45 grammar (native's DP-5 formatter is not reachable from JS). The
cell for the value declares `selected`; cells outside [min, max], and every cell of a
disabled calendar, declare `disabled` and have neither focus nor press. The calendar's frame
is 138.5 × 148 (A8). AppKit draws its box inside that frame (CUA-3: the probe's frame
from its own log and AX against the capture): 0.5 pt in on the left, top and right and
flush with the bottom, 137.5 × 147.5. The box is that, with a square 0.5 pt border and
0.5 pt margins on the left, top and right (DP-FIX-4, C3-10), so the rows sit where
the frame puts them: a 21 pt header row, a 14.5 pt weekday row, the hairline (0.5 pt
margins above and below, at y 37), and a 108 pt grid inside 2 pt side padding, so the
grid runs from 38.5 to 146.5 pt and ends inside the border (before DP-FIX-2b it ran
2 pt past it). The box takes the picker's `style`; a `margin` there replaces the 0.5 pt
insets (and Dark's 1 pt ones, below).
AppKit draws its bottom edge heavier, about 1 pt (CUA-2: 193 then 224 Light, 58 then 88
Dark, against one 0.5 pt pixel of about 232 / 56 on the other sides). Tansy has one border
width for all sides, so the box's last child is a 0.5 pt line absolutely placed inside
the bottom border (which paints over children) in the dim ink, 189 / 94. Before DP-FIX-4 the box filled
the frame, a point wider and half a point lower than AppKit's drawing measured from
its top left (CUA-3). In Dark AppKit draws the box further in: CUA-4's 2× captures
(`meas/B-calendar-dark.txt`, both appearances captured from the same screen region) put
its border pixels one device pixel further in on the left, top and right and two at the
bottom, 273 × 292 px against Light's 275 × 295, while the hairline, weekday and digit ink
stay on the same pixels. So Dark's box is 136.5 × 146 with 1 pt margins on every side
(DP-FIX-6, C4-5), 1.5 pt side padding, and a −0.5 pt top margin on the header; the frame
stays 138.5 × 148 and every row and column stays where Light has it. The colours are
unchanged. CUA-4 also reads Dark's bottom two pixels as 58 then 88 (the brighter one
outermost) against Tansy's 94 then 56, its side border 52 against 56, and a 1 pt
darker line (38, 39) under its top border; none of that follows from the inset, and
none is reproduced.

Geometry and glyphs are measured from NSDatePicker (CUA-2 captures, DP-FIX-2b), in points
from the frame's edge. The title "Nov 2026" is 13 pt bold, one row, its ink at x 4.
The header controls are 14.5 pt wide Text centred at x 100.5, 115 and 129.5, about y 10:
SF's ◀ and ▶ at 10 pt (6.25 pt triangles; AppKit's measure 6 × 7) and ● at 9 pt (a 7.1 pt
dot; AppKit's is 7 pt), all in the secondary grey. The weekday row's ink is centred at y
28.75 and the hairline sits at y 37 (N6; 36.5 from the drawn border). Weekday names and day digits are right
aligned (N7) on shared edges 18.5 pt apart (DP-FIX-2c; AppKit's ink edges step 37 device
pixels): both end 2.25 pt left of the selected fill's right edge, because AppKit's digit
ink ends 3 pt inside the fill and SF's digits have about 0.75 pt of right side bearing.
A cell is AppKit's selected fill, 19 × 16 pt with radius 3, at x 3.5 + 18.5 × column and
y 38.5 + 18 × row, so neighbouring cells overlap by 0.5 pt and only a selected one paints.
Its digits are an 18.5 × 18 Text placed inside the cell's 1 pt ring border from the
fill's left edge and 2 pt above it to the fill's bottom, so the tiles meet edge to edge
across the grid. AppKit picks a day for a click in the 2 pt between two rows (CUA-3),
where a 16 pt fill alone left a gap, and gives the whole band to the row below; a click
0.5 pt under the last row picks nothing (CUA-4, `cal/*-band-*.png`). So each row's tile
owns the 2 pt band above its fill and none below (DP-FIX-6, C4-4; DP-FIX-4 split the
band by halves), and the last row's tile ends with its fill, 2 pt short of the grid's
end. The first row follows the same rule: its tile covers y 36.5 to 38.5, the hairline
and its margins up to the weekday row. CUA-4 did not click there, so that is by the
rule, not measured. Columns meet at the next cell's fill, which is painted after the
tile to its left and so takes the 0.5 pt overlap. A press on the tile picks like one on
the cell, and native gives focus to the cell, its nearest focusable ancestor ("Primary
presses without a focus destination"). The tile's 4 pt top padding holds a 14 pt line 1
pt below the fill's top: GPUI splits a line's leading evenly (`line.rs:557`), so its
digits sit where a 16 pt line from the fill's top put them, and the line fills the
tile's content box instead of overhanging it. Its 1.75 pt right padding keeps the
digits' end; the ink top stays at y 43.5, as DP-FIX-2b drew it. A weekday label is an
18.5 pt box moved 1.25 pt left, so its end is the digits' and a name gets the full pitch.
Names
take one row and clip. A row with any short name longer than three UTF-16 units, or with
more than one unit and a first character at or above U+1100 (CJK "周日"), uses
`weekdays_very_short` ("日") instead, so the seven columns stay distinct.

Colours per appearance (`useColorScheme`): the selected day's base look is AppKit's
unemphasized selection (CUA-2 N9), a grey fill (220 Light, 70 Dark) keeping the ink it
would otherwise have, so today stays accent-coloured. It declares `selectedStyle`
with A7's rendered accent (41,98,217 Light, 36,88,202 Dark) and white ink, split as
the fill on the cell and the ink on its digits; the cell owns both overlays, because
an overlay's row is the nearest node at or above it whose parent declares
`focus_group`. Protocol
v49 applies that natively only while the grid holds focus in the active window, so
the overlay calendar, which focus never enters, always shows the grey form. Only the
selected cell declares the overlay. The box is NSDatePicker's (N8): white with a
#e8e8e8 border in Light, #292929 (41) with #383838 in Dark. The hairline is #e6e6e6 /
#3d3d3d. The weekday names, arrows and dot use AppKit's secondary grey (#7f7f7f, #9f9f9f,
measured 127 and 159). The ink is AppKit's label colour, measured 38 / 223 (#262626,
#dfdfdf), also the title's. Grey days and out-of-range days use the tertiary label
colour, measured 189 / 94 on adjacent-month days (#bdbdbd, #5e5e5e); AppKit draws
out-of-range days fainter still (about 62 in Dark), a level Tansy does not reproduce.
Today's number is accent-coloured at the regular weight, as AppKit draws it; in Dark it
uses NSDatePicker's lighter today ink, 79 158 248 (CUA-7), not the selection accent.
The ring is a reserved transparent 1 pt cell border that becomes Button's pale focus blue (#99caff)
through `focusStyle`, so the inline calendar shows a native ring on the focused day (A7)
with no JS. That ring is drawn around the day, not around the whole calendar as AppKit
draws it, because Tansy focus sits on the cell.

Keys and paging. Arrows are native (protocol v47) and press the new cell, which sets
the value; the grid shows the value's month, so landing on a grey day pages in the same
commit. Cells are keyed by ISO date, so the focused grey cell keeps its node
across that page. A target past the grid's edge is consumed natively with no move; the
focused cell still receives its key-down, and JS pages there (Up on the first row a week
back, Down on the last row a week ahead, Left on cell 0 and Right on cell 41 a day),
clamped to [min, max], in one commit. JS cannot move native focus, so a JS-initiated
day (edge paging) gives the new day to the focused node: one swapped pair of React keys (the focused key and the new date's key)
moves that node to the new day's slot. Keys stay unique and the visible grid never
depends on the swap; the node move is a remove and an insert in the same batch, which
core applies (golden `date-calendar-edge-page`) and after which the node is still an
eligible stop, as List keyboard reorder relies on. PageUp/PageDown and their Shift
forms are inert (A11). Space presses the focused cell, which is the value, so nothing
changes. Native presses the focused cell on Return too; the cell records a non-repeated
Return key-down and ignores the press it causes, so Return does nothing.

Header paging (R6, AppKit parity). Previous month, Next month and Today change only the
shown month (a month back, a month ahead, today's month); the value and `onChange` stay.
A month with no day in [min, max] is never shown: a press that would page there does
nothing. The paged month is JS state tied to the value it was set under, so any new
value, typed, picked or set by the app, and any pick, even of the selected day where
the paged grid shows it, shows the value's month again. Focus stays in the grid: the
buttons are unfocusable, and a press on an unfocusable target moves no focus ("Primary
presses without a focus destination"), so native emphasis keeps the selection accent.
JS cannot move native focus, and the focused cell's node may not exist in the shown
month, so a header press gives the focused node (through the same swapped pair) the
shown month's day with the value's day number, clamped to the month's length and to
[min, max]; that cell is always enabled. Paging back to the value's month puts the node
on the value again. AppKit rings the whole calendar after a header press and shows no
focused day (`cal-native-after-next.png`); its first arrow then moves from the value,
Nov 10 + Right → Nov 11 (CUA-3). Tansy's does too (DP-FIX-4, C3-8), and shows the
value's month. Native has already moved focus from the stand-in day and, with
automatic activation, presses the cell it moved to whenever one exists: the next day in
that direction is in [min, max], which is when `grid_destination`'s clamp finds a stop.
The key-down only records the arrow; that press then picks the value ± 1 or 7 days, and
the pressed node, which holds native focus, takes the new day through the swapped
pair. So nothing is sent until the press, and that commit is the only one. Until it
lands (one frame or more while JS is busy), the ring sits on the stand-in's neighbour in
the paged month; no selection changes. When native moves nowhere (a disabled
neighbour, or a target past the grid's edge), the key-down moves from the value at once
on the focused node. That pick also shows the value's month at once, with the node
native focused on the value through the swapped pair; an accepting app's new value
overrides that in the same commit through the pending swap, so the accepted case is
one batch as before, and an app that rejects the day leaves the value's month with the
ring on the value (CAL-GREY, below; until then the paged month and the ring stayed,
often on a grey day). A move the range
refuses (the value at the bound that way, e.g. Dec 31 as the maximum, Previous, Right)
shows the value's month in one batch, asks the app nothing, and puts the node native
focused on the value through the swapped pair (DP-FIX-6, C4-6): before, the ring stayed
on the paged grid's neighbour, which for that sequence is November's grey Dec 1. AppKit
keeps the value there too and shows the paged month with nothing marked (CUA-4); Tansy
follows its own C3-8 deviation instead. The next arrow is an ordinary native move. Space
still picks the stand-in day; what AppKit's Space does there is unmeasured.
**Deviation:** AppKit keeps showing the paged month after that first arrow, with the
new value off the grid (`cal/native-03-right-key.png`); Tansy shows the value's month,
as decided in AMENDMENTS-CUA2 C3-8.

Calendar focus never rests on a grey day (CAL-GREY, AMENDMENTS-CUA2 C5-4). Tab and
Shift+Tab enter the grid through native's group entry (`focus.rs` `group_entry`). The
value's cell always declares `selected`. While its month is shown, entry lands on it.
In a month paged away from it (header paging with focus elsewhere: the buttons never
take focus, so no node moves), the grid declares `focus_entry` (v52, CAL-ENTRY) on the
shown month's first day in range, and Tab and Shift+Tab both land on that day. Before
CAL-GREY, Tab landed on the first stop, usually a leading grey day (Nov 29 in
December), or on the value's grey cell, and Shift+Tab on the last stop, a trailing grey
day. That day has no fill and no overlay. The value's grey cell, if the paged grid shows
it, keeps its grey fill and its accent while the grid holds focus, because the overlay
follows `selected`. The first arrow from that day still moves from the value (C3-8).
The overlay calendar, which focus never enters, declares no entry.
**Deviation:** AppKit's Tab into a mouse-paged calendar rings the whole calendar and
marks no cell (CUA-5); Tansy rings that first day (R9: Tansy rings a day, not the
calendar). Any pick of another month's day, by click, native arrow, Home or End, or
any pick while paged, sets the same pending swap and shows the value's month with the
pressed node on the value, so an app that refuses the day leaves the ring on the value,
never on the grey day native pressed; a refused day of the value's month leaves the
ring where native put it and sends nothing, and edge paging the app refuses returns to
the value the same way. A new value the app sets while the grid holds focus takes the
focused node (one swapped pair, in the commit that shows the value, no extra batch), so
the ring follows the value; a pick's pending swap overrides it, and a native arrow's
pick, already on the focused node, moves no node.

"Today" is read from `new Date()` with the local getters. One `setTimeout` per mounted
calendar fires at the next local midnight; a new day rerenders and re-arms. The calendar
also subscribes to the environment revision through its own `createEnvironmentStore`:
DP-1 republishes on activation after a time-zone change with an equal locale, which
`useLocale` deliberately ignores, so the revision is the only signal. Each delivery
rereads the day (a same-day read renders nothing) and re-arms the timer, whose midnight
may have moved. Bounds samples cost one `Date` read each. Unmount clears the timer and the
subscription, and a closed overlay mounts no calendar, so it arms nothing.

`DatePicker` with `calendarOverlay` (fixed at mount, default false) wraps the field in
an anchor View with `onPress` and role `none` (a Stepper posts no press) and, while open,
portals a passive popover (`navigation: "none"`, side bottom, align start, offset 2) that
holds a non-focusable calendar. The native field is then always controlled with
`value_change` on, so typed edits move the calendar and a day click can request the
value; an uncontrolled picker keeps its date in JS state. It opens on a non-repeated,
unmodified Return and on a press on the field outside its arrows; the stepper arrows
step and never open it (AppKit: 25→26→27→26), and Alt+Down and Cmd+Down only step.
Return toggles it, open or closed, with or without a prior day click, as AppKit's does
(CUA-3, DP-FIX-4 C3-6); a press while open keeps it open. A day click sets the date and
keeps the overlay open (R5, AppKit parity): one batch with `set_stepper_value`, and a
click on the selected day sends nothing. Header buttons page the overlay's shown month only. It
closes on Escape (no rollback), on blur, and on native `request_close` from an outside
press or window deactivation. Closing on deactivation is AppKit parity: AppKit's
overlay closes when the app deactivates and stays closed after reactivation (CUA-2).
Each close counts a serial that keys the layer, because native never shows a dismissed
popover again. **DEVIATIONS** from AppKit: Tansy closes the overlay on blur (Tab), where
AppKit keeps it open, as ComboBox does. After a day click AppKit's overlay day turns
accent and the field's segment fill disappears (its panel appears to become key); in
Tansy keys stay in the field (A9), so the overlay's selected day stays the grey
unemphasized form and the field keeps its segment (CUA-3 C3-7, deferred). Escape inside a modal also reaches the modal's
`request_close`, because no native link ties the field to its overlay.
Layout props in the picker's `style` apply to the field inside the anchor View.
Visual parity with NSDatePicker's calendar is DP-9's on-screen check.

### Date field accessibility

DP-5. A date Stepper publishes one AccessKit `DateInput` (macOS `AXDateField`) where a
numeric Stepper publishes `SpinButton`. A12 holds: it has no per-segment children.

**Value.** The value is the long date in the current environment locale. It is
formatted natively from `long_date_pattern`, `months`, `weekdays` and `digits`, for
example "Sunday, November 15, 2026" for en-US. `Format` parses the long pattern once
per adopted locale, next to the numeric one. Both `E` and `EEEE` give the full name,
because the snapshot carries no short names. The weekday is `(day + 4) mod 7` on the
epoch day (1970-01-01 was a Thursday), so no `Date` is involved. A date field publishes
no numeric value, min, max or step: epoch days mean nothing to a listener. Without
TextRun children, AccessKit publishes the string as a plain value. A declared
`accessibilityValue` is ignored, as on every native control. The label comes from
`accessibilityLabel`, and `disabled` maps as it does on a numeric Stepper.

**Cache.** `DateFields::spoken` keeps one formatted string per leaf, keyed by
(value, locale revision). A rebuild with an unchanged value therefore formats nothing.
A quiet frame reuses the cached snapshot and does no work at all. A leaf the renderer
has not yet styled (a focused field in a list row outside the realized window) is
formatted without the cache. `shared_semantics` is shared with that estimated path and
has no renderer, so it only queues the date entry with the numeric controls.
`Snapshot::publish_dates`, at the end of each walk, writes the string and moves the
entry to `dates` with its epoch day. Its cost is O(published Sliders and Steppers).

**Refresh.** Every native date edit already calls `stepper_value_changed`, and with it
`a11y_values_changed`: keys, a digit commit, the timer commit, the arrows and AT
actions. The next quiet frame calls `refresh_native_values`, which rewrites a date
entry's value only when its day moved, and with no rebuild. This works while JS is
blocked. A locale change rebuilds the snapshot rather than refreshing values in place.
It restyles every realized date leaf (DP-3), so `a11y_dirty` is already set, and the
field's width can change with the locale: a refresh that rewrote only values would
publish stale bounds. The snapshot key also includes the date fields' locale
revision, so a focused field in an unrealized list row, which has no leaf to restyle,
follows the change too. A JS value request rebuilds the snapshot as every committed
batch does.

**Actions.** The field advertises Increment and Decrement (unless it is disabled) and
Focus, as a Stepper does. It advertises neither SetValue nor Click. Both actions take
the existing `accessibility_adjust` → `adjust_stepper` path, the same one Up and Down
take. That path commits pending digits, steps the selected segment (DP-4's cursor, or
the pattern's first segment when the field has no cursor) with `Tree::step_stepper_date`,
and posts one `value_change` with `sync: false`. It never moves focus. A step that
leaves the value unchanged (at a bound) posts nothing. No new entry point was needed.

**Bounds.** The published box is the whole field. A numeric Stepper still publishes its
clipped arrow box. Before DP-5, a rebuild on a settled frame took the date field's
`stepper_geometry`, which is only its arrows' hit area.

**What VoiceOver says (inferred).** On focus: "<label>, Sunday, November 15, 2026, date
field". VO-Up and VO-Down step the selected segment, and VoiceOver reads the new long
date. It does not name the selected segment (R10, A12): the tree publishes the same
value whether or not the field is focused and whichever segment is selected. DP-9
probes the AX tree on screen. Nothing here has been heard through VoiceOver.

### DatePicker costs

DP-9a measures DESIGN §7 with `render_timing --date-keys-only` and
`--calendar-keys-only` (release, headless, no JS responder, test shaper) and the
`calendar_page` case of `scripts/benchmark.mjs`, on an Apple M4 Pro. Each cell is the
lowest to highest of three runs, each `render_timing` run alternated with
`--stepper-only`; 100 samples after 20 warm-ups. A key sample is GPUI key dispatch plus the one frame it draws.

| Shape                                | Median         | p95            | p99            | §7 target           |
| ------------------------------------ | -------------- | -------------- | -------------- | ------------------- |
| `steppers_up` (numeric Up)           | 4.8–5.0 µs     | 5.0–5.8 µs     | 5.3–6.3 µs     | baseline            |
| `date_up` (month segment)            | 5.3–5.8 µs     | 5.6–6.4 µs     | 5.8–7.5 µs     | p99 ≤ 1.2× baseline |
| `steppers_up` dispatch only          | 1.00–1.04 µs   | 1.13–1.21 µs   | 1.25–1.29 µs   | baseline            |
| `date_up` dispatch only              | 1.13–1.21 µs   | 1.25–1.38 µs   | 1.29–1.54 µs   | p99 ≤ 1.2× baseline |
| `date_digit` (buffers)               | 6.5 µs         | 6.8–7.1 µs     | 7.1–8.5 µs     | O(1), one line      |
| `date_digit_commit`                  | 6.2–6.5 µs     | 6.8–6.9 µs     | 6.8–8.6 µs     | O(1), one line      |
| `steppers_1000` quiet (475 visible)  | 0.411–0.412 ms | 0.424–0.430 ms | 0.435–0.484 ms | none                |
| `date_quiet_1000` (133 visible)      | 0.164–0.165 ms | 0.167–0.171 ms | 0.171–0.181 ms | reshapes nothing    |
| `date_quiet_1000_wide` (475 visible) | 0.621–0.626 ms | 0.634–0.640 ms | 0.639–0.670 ms | reshapes nothing    |
| `grid_42` Down/Right/Up/Left         | 5.2–5.8 µs     | 6.0–6.3 µs     | 6.0–7.1 µs     | O(columns)          |
| `grid_1000_c7`, `grid_1000_c100`     | 22.0–22.8 µs   | 22.8–25.4 µs   | 23.1–37.1 µs   | O(columns)          |
| `calendar_page` (Node, JS emit)      | 0.635–0.640 ms | 0.690–0.716 ms | —              | p50 ≤ 2 ms          |

DP-FIX-4's digits tile (a third node per cell) raised `calendar_page` from 56 to 84
creates and appends per page and from 16 to 30 patches; four interleaved runs against
its base on a busy machine gave p50 1.04–1.06 ms against 0.75–0.80 ms, about 1.33×,
inside the target.
DP-FIX-6's C4-4 to C4-6 keep the node and op counts; two interleaved runs gave p50
0.99–1.06 ms against its base's 0.98–0.99 ms.

- **Field keys.** §7's p99 is key-to-frame-request, the `dispatch` row (about 1.1 µs);
  `key_frame` adds the drawn frame. `date_up` / `steppers_up` in the three interleaved
  runs: dispatch 1.08–1.16 at the median and 1.03, 1.07 and 1.19 at p99; key frame
  1.12–1.15 at the median and 1.02, 0.97 and 1.42 at p99. A later pair of runs gave
  dispatch p99 2.66 and then 1.07 (key frame 3.41 and 1.04): one run right after a
  build had 19 µs outliers. A p99 of 100 samples is the second-slowest key, so at these
  sizes one scheduler hiccup decides it. The target holds for dispatch at p99 in four
  runs of five, and the median ratio stays at 1.04–1.24. Every date key converted no
  style, wrote no layout, measured no text and shaped at most one line (the maximum seen
  was one; a numeric Up shapes none). These are run gates. Five seconds of clock over
  the focused, committed field drew no frame and ran no queued callback (A1).
- **Quiet date frames** shape nothing and write no layout (gate). Per visible leaf a quiet
  date frame costs about 1.3 µs against 0.87 µs for a numeric Stepper (`_wide` against
  `steppers_1000`, 475 visible leaves each): the shaped line and its runs paint on top of
  the unchanged arrow chrome. §7 sets no quiet-frame target.
- **Grid keys** made at most 10 focus visits per key at 7 columns and 103 at 100 columns
  (bounds 40 and 412; totals 700 and 5,350 over 100 keys), so a key is linear in
  `columns`. The 1,000-cell key frame is the frame of 1,000 ringed cells, not the walk.
- **Calendar paging** emits one batch per page. Paging Nov ↔ Dec 2026 emits 56 creates, 56
  appends, 28 inserts, 28 removes, 28 destroys, 15 patches and 1 text. That is 28 cells
  replaced, under §7's 42, but each cell is two nodes (Text and Raw), so 56 created nodes
  exceed a reading of the target as nodes. Node's JIT, not QuickJS, ran it, so the
  timing is a lower bound on the device. Since DP-FIX-4 a cell is three nodes (View,
  Text and Raw): 84 creates and appends and 30 patches per page (see the note under the
  table).

### Paint-loop regression PF-1

TL-9 made focus frames about 5% slower. DP-4 added about 3% more to focus frames and
11% to the `views_1000` quiet frame, which runs no date code. PF-1 recovers both and
changes no behaviour.

**Cause 1: the run union moved between codegen units (`views_1000`, DP-4).** DP-4 does
not touch `paint.rs`, `hit.rs` or `nodes.rs` (its `scroll.rs` change is one constant).
Its new code regrouped the crate's codegen units. Before DP-4, `paint_quad_run`'s union
fold was one out-of-line function with `ClippedQuad::visible` and GPUI's
`Bounds::union` inlined into it. After DP-4 the fold was inlined into `emit`, which
then called `visible` and `Bounds::union` once per painted quad. `Bounds::union` is
generic and has no `#[inline]`, so its one instance lives in whichever unit rustc
picks, and LLVM can inline it only inside that unit. Sampling (`/usr/bin/sample`, 8 s of
`views_1000` quiet frames) put the fold at 8% of the frame before DP-4 and 14% after.
The same source built with tansy-gpui at 8 codegen units gives 1.007 × v0, against
1.104 at 16 and 1.100 at 32. So the cost comes from codegen layout alone. The fix below
alone takes the row from 1.104 to 1.003–1.005 × v0: it recovers the whole regression.

Fix: `paint::union` computes the same box locally. `Pixels` compares by `total_cmp`,
where equal means identical, so `Ord::min` and `Ord::max` pick exactly GPUI's
corners. A unit test checks this bit for bit, including signed zeros, NaN and negative
sizes. `ClippedQuad::visible` is `#[inline]`. The fold is now the same 344-byte
function at 8, 16 and 32 units, with `visible`, `union` and `intersect` inlined.

**Cause 2: extra tests and copies per recorded node (focus frames, TL-9).** A focus
frame over 20,000 siblings is 92% `drain` and its `push`, and every focusable node
takes the region branch. TL-9 compiled that branch to the `recorded()` test, then
`any()`, two 16-byte copies of the bounds and clip into fresh stack slots, the `push`
call, then `disabled()` (and `push_disabled` for a disabled node). DP-4's further 3%
has no source change in `drain`: register allocation moved one argument to the stack.
PF-1 measures 0.985–0.989 × v0 net on all four focus rows. I did not attribute that
recovery between the two causes.

Fix: `HitIndex::push_view` (`#[inline(never)]`) is the loop's one call for a View or
Image with `Interest::recorded`. It pushes the region if `any()`, then the disabled box
if `disabled()`, in TL-9's order, so the box still lies above the node's own region.
The loop is back to v0's one mask test and one call. The shared bodies `push_region`
and `push_disabled` are `#[inline(always)]`. Under plain `#[inline]`, LLVM kept
`push_region` out of line, so `push_view` paid a second call and prologue per region.
That variant measured 1.12–1.13 × v0 on focus frames. The date hooks
(`arm_date_timer`, `press_date`, `navigation_key`'s date test) are not the cause.
Neither benchmark path reaches `Surface`'s input hooks, and the profiles show no
samples in them.

Release A/B (M4 Pro, interleaved, medians, ratio to v0 = 035daf08; main = 2a9895dc):

| Row                                | v0 ms  | main  | PF-1  |
| ---------------------------------- | ------ | ----- | ----- |
| focus 20000 `tab_frame`            | 0.341  | 1.062 | 0.985 |
| focus 20000 `focus_visible_frame`  | 0.341  | 1.062 | 0.985 |
| focus 5000 `tab_frame`             | 0.089  | 1.067 | 0.989 |
| focus 5000 `focus_visible_frame`   | 0.088  | 1.080 | 0.989 |
| `views_1000` quiet                 | 0.0483 | 1.104 | 1.005 |
| siblings 20000 `no_change_frame`   | 0.229  | 1.022 | 1.022 |
| siblings 20000 `paint_only_update` | 0.2405 | 1.023 | 1.023 |
| siblings 5000 `no_change_frame`    | 0.059  | 1.025 | 1.017 |
| siblings 5000 `paint_only_update`  | 0.061  | 1.025 | 1.016 |
| `steppers_1000` quiet              | 0.414  | 0.996 | 1.002 |
| held over siblings 5000, quiet     | 0.0595 | 1.020 | 1.026 |

Six rounds over every `render_timing` default, `--focus-only`, `--stepper-only`,
`--table-only`, `--list-only` and `--window-drag-only` row. Rows where PF-1 is more than
2% above main fall into three groups:

- **Twin rows level.** Default and `--list-only` both print list rows, and each of these
  is level in the other mode (PF-1 / main there): `window_change_frame` 20000 (1.000),
  `text_update_off_window` 5000 (0.960), list 20000 `hidden_toggle` (0.985) and
  `first_mount` (1.002), and `scroll_list` 5000 `hidden_toggle` (1.005). The default
  copies of the mount rows vary by 20–30% between rounds for all three binaries.
- **Unexplained, at most 1 µs.** `scroll_list` 5000 `tab_frame` (default mode only) read
  0.012 ms in four of six rounds against main's 0.011 in all six.
- **Quiet frames.** App and reflow 20000 `no_change_frame` and `paint_only_update` are
  +1.7–2.3% over main at the default 16 codegen units. At 8 and 32 units PF-1 is
  0.3–1.4% faster than main on all four rows (6 rounds). Built from `/tmp` source paths,
  as an archive build would be, PF-1 / main is 1.007–1.012 on them, and 0.996–1.008 on
  every other default and `--stepper-only` row measured (`views_1000` 0.912). So this
  is codegen layout as well.

**Residue: siblings at about 1.02 is codegen layout.** Siblings frames are 97%
`drain` on plain Views, a path PF-1 leaves unchanged in source. A 10-round bisect of
the siblings `no_change_frame` row (ratio to v0, 20000 and 5000 siblings):

| Siblings | TL-9  | DP-3  | DP-7  | DP-4  | 1f11f7ca | main  | PF-1  |
| -------- | ----- | ----- | ----- | ----- | -------- | ----- | ----- |
| 20000    | 1.009 | 0.983 | 0.983 | 1.017 | 1.022    | 1.020 | 1.015 |
| 5000     | 1.000 | 0.983 | 0.983 | 1.017 | 1.017    | 1.034 | 1.017 |

DP-4 changes no code on that path. With tansy-gpui at 8 / 16 / 32 codegen units, the
same PF-1 source gives siblings 20000 `no_change_frame` 1.009 / 1.022 / 0.972. The
same source swings 5% with unit grouping alone, so this row cannot meet the 1.01 gate
by a source change that stays inside the paint loop's rules. The reflow 5000 rows
behave the same way. PF-1 and main are within 0.6% of each other at 8 and 32 units
and differ by 1.3% only at the default 16. At 32 codegen units every row measured here meets its gate, siblings
included (0.972 and 0.966). That would be a workspace profile change, not part of PF-1.

Across codegen units (8 interleaved rounds, ratio to v0):

| Row                           | main 16 | PF-1 16 | main 8 | PF-1 8 | main 32 | PF-1 32 |
| ----------------------------- | ------- | ------- | ------ | ------ | ------- | ------- |
| focus 20000 tab_frame         | 1.078   | 0.985   | 1.013  | 0.963  | 1.043   | 0.940   |
| focus 5000 tab_frame          | 1.062   | 0.989   | 1.023  | 0.972  | 1.045   | 0.943   |
| `views_1000` quiet            | 1.104   | 1.009   | 1.007  | 1.005  | 1.100   | 1.001   |
| held over siblings_5000 quiet | 1.015   | 1.025   | 1.011  | 1.002  | 0.979   | 0.970   |

## Overlay scroll indicators hide at rest (SC-1)

With the overlay scroller style (`NSScroller.preferredScrollerStyle == .overlay`, System
Settings → Show scroll bars "When scrolling", or "Automatically" without a mouse),
the 6 pt indicator bars of ScrollViews, Lists and multiline TextInputs are hidden at
rest, as AppKit's knobs are. With the legacy style ("Always"), or where the platform
reports no style (headless tests, other platforms), every bar is always drawn, as before
SC-1. Tansy has no legacy track; that gap is unchanged.

**AppKit's numbers, read without a screen.** An offscreen probe
(`/tmp/tansy-sc1/probe/`, activation policy `.prohibited`, no window ordered on screen)
drove `NSScrollerImpPair`, the private object NSScrollView uses for overlay scrollers,
with a delegate that logs what AppKit asks for. It also polled a real NSScrollView's
knob alpha in an unordered window:

| Event                                                                          | AppKit asks for                                                                   |
| ------------------------------------------------------------------------------ | --------------------------------------------------------------------------------- |
| content scrolled (wheel, gesture, `scrollToPoint` + `reflectScrolledClipView`) | knob alpha 1, duration 0                                                          |
| 0.5 s after the last scroll, or after a scroll gesture ends                    | knob alpha 0, duration 0.25 s                                                     |
| `flashScrollers`                                                               | alpha 1 over 0.5 s, then alpha 0 over 0.25 s starting 1.0 s after the flash       |
| `mouseEnteredScroller` on the knob's scroller                                  | expansion 0.125 s, knob and track alpha 1; hide 0.5 s after `mouseExitedScroller` |

The sampled fade is S-shaped and about half way at its midpoint, so Tansy uses GPUI's
`ease_in_out`. A content-size change of a real NSScrollView (2000 → 4000 pt) and its
first attachment did not flash, but that window never reached a screen, so this does
not show what AppKit does on screen. `flashScrollers` is AppKit's explicit call; Tansy
never makes it (SC-2, below).

**On screen, AppKit does not flash a new scroll view (CUA-5).** AppKit showed no knob in
any of 7 tries. In 3 launches of a probe app, sampled from process start, the scroll
view's strip stayed at rest from the window's first frame (0.17–0.20 s) to 2.7 s. After
launch, the probe made a new NSScrollView once and a new window 3 times; each was
sampled for 2 s from about 0.25 s after creation. SC-1's first-appearance flash showed
on all 6 Tansy launches, so SC-2 removed it.

**Behaviour.** Every scroll that moves an offset shows the bar at once and restarts a
500 ms hold, then the bar fades out over 250 ms. Sources: wheel and trackpad (only the
containers that moved), keyboard focus reveals (`reveal_rect`), list keyboard reveals
and page/home/end, placeholder reveals, programmatic list scrolls (`place_list_scroll`)
and keyboard traversal reveals, multiline caret reveals, and selection and reorder
autoscroll. Layout anchoring, restores, clamps and `reset_list_offset` move offsets
without showing anything, as a content-size change does not show AppKit's knob. An area
that appears, at launch, in a new window or as a remounted node, is hidden from its
first frame until it scrolls (SC-2). While the pointer is over
the 17 pt strip (AppKit's regular overlay scroller width on macOS 26) along the edge of
a shown or fading bar, the bar stays fully shown. Leaving the strip or the window
restarts the hold. Hover is resolved on every pointer move and, against the strips just recorded, after every frame's recording at the still pointer, so a wheel under a resting pointer holds the bar and an area that moves away releases it. A hidden bar ignores the pointer. Tansy's bar has no hit region,
so it never intercepts presses, shown or hidden. Reduce Motion skips the fade: a bar
appears at full alpha and disappears when its hold ends.

**Cost.** `Animations` keeps a sparse `HashMap<NodeId, Shown>` of bars that are not
hidden (`retained/indicator.rs`). At rest it is empty, so `begin_frame` reads no clock
for it, a drawn scroll area with overflow costs one emptiness test, pointer moves test
nothing, and no frame or timer is requested. This holds from a window's first frame:
no per-area state exists for indicators, and `NodeState` keeps its size. Alpha is a
pure function of the latest activity, hover and the frame's clock. A rehover second
recording therefore draws the same value,
and an occluded window that misses frames catches up. The hold is waited out by one
surface timer (`Surface::arm_indicator_timer`, re-armed after every paint like the
tooltip timer); frames are requested only while an alpha moves. Entries exist only
after a scroll, which is noted in event handlers, prepaint or layout and never inside a
recording, and paint reads the clock before every recording while an entry exists, so
every entry is stamped by the frame that first draws it. Entries the final recording
did not draw are dropped at `end_frame`, so culled, scrolled-out and detached areas are
hidden when drawn again.

**Style reads.** `crate::scroller::Preference` reads `preferredScrollerStyle` at
startup and on every window activation (the reduce-motion path), never per frame. Tansy
does not subscribe to `NSPreferredScrollerStyleDidChangeNotification`, so a change made
while Tansy stays active applies at the next activation. Root `Cargo.toml` enables
objc2-app-kit's `NSScroller` feature for the binding.

**Not established; for the next on-screen check:** whether AppKit shows the knob on a
content-size change on screen (CUA-5 settled the hold, the fade and a scroll view's
first appearance); whether hovering the hidden knob's strip reveals it (the imp reveals once told the
pointer entered, but the pair-level pointer calls did nothing, so the tracking rule
lives in NSScroller); and AppKit's Reduce Motion behaviour. Known differences: AppKit
expands the knob and shows a track on hover, and Tansy does not; AppKit holds the knob
while trackpad fingers rest mid-gesture, and Tansy times the hold from the last moved
offset; AppKit's knob can be dragged, and Tansy's cannot.

## Native chevron mark (CHEV-1, protocol v50)

A View declaring `chevron` draws AppKit's combo-box chevron (`down`) or pop-up
button pair (`up_down`) natively. It replaced the "⌵" Menlo-Bold fallback glyph
that ComboBox's button used (13.6 pt bold, −6 top margin); the button now declares
the mark itself.

**Measured targets.** Measured without the screen: a Swift probe
(`/tmp/tansy-chev1/probe/probe.swift`) renders NSComboBox and NSPopUpButton at regular
size into 2x bitmaps with `cacheDisplay(in:to:)`. Activation policy is `.prohibited`,
and the window is never ordered on screen, so it is never key. macOS 26.5.1 (25F80).

- **NSComboBox** draws a 7.5 x 4.5 pt chevron (15 x 9 device px) whose box is
  centred exactly in its button, with whole-pixel edges. This agrees with CUA-3.
  Enabled and disabled, Light and Dark: same geometry.
- **NSPopUpButton (pop-up)** draws an up chevron over a down one, each 7.5 x 4.5 pt,
  centres 6 pt apart (10.5 pt in all). It draws no accent box here. The window was
  never key, so this is the inactive look. A pull-down draws a single down chevron.
- **Stroke.** Rendering candidates with CoreGraphics and fitting them to the 2x
  coverage gives 45 degree arms with a centre-line reach of about 2.95 pt, a stroke of
  1.45 to 1.55 pt, round caps and a round join. The covered area is about 14 pt² per
  chevron.
- **Inks.** Offscreen inks are not on-screen inks: ComboBox Light 48 on a 239 button
  (CUA-3 measured 36 on 236 on screen), Dark 229 on 63; disabled 158 and 111. The
  probe is used for geometry only, and the inks JS declares are unchanged.

**Template.** `retained/chevron.rs` builds both marks once (`LazyLock`):

- reach = drop = 3.0 pt, half stroke 0.75 pt, so the box is exactly 7.5 x 4.5 pt;
- 18 triangles per chevron, tiled without overlap, because GPUI's path pipeline blends
  each triangle over the last and an overlap would double a translucent ink;
- cap and join vertices on the box's extreme points, so the path bounds are the true
  ink box.

Recording translates the template: its box origin is snapped to whole device pixels
so that at 2x the 15 x 9 px box lies on pixel edges, as AppKit's does. CHEV-ALIGN (below)
kept this rounding for the ComboBox and Picker marks.

**Paint and layout.**

- **Interest.** `Interest` grew to 16 bits for the `CHEVRON` flag, part of the
  one-mask `NATIVE` test, so Views without a chevron take no new branch. `NodeState`
  stays 200 bytes. The paint-loop cost of the wider field is not measured: CHEV-1 ran
  no release build, so `render_timing` was not run.
- **Paint.** `record_chevron` pushes one `PaintOp::Path` in the declared colour times
  the inherited opacity, under the clip in effect. It records nothing at zero opacity.
- **Layout.** `convert_styles` gives the View the ink box on auto axes through
  `native_intrinsic`, as the Stepper's frame.
- **Accessibility.** Nothing new: an undeclared View is transparent to the
  accessibility walk.

**Bundles** (gzip level 9). "Before" is this tree with the base commit's
`op-emitter.ts` swapped back in, so it isolates the emitter's share:

| Measure                 | Before   | CHEV-1   | Ceiling              |
| ----------------------- | -------- | -------- | -------------------- |
| ComboBox                | 2,089 B  | 2,091 B  | 2,100 B, unchanged   |
| Common parts            | 68,836 B | 68,937 B | none                 |
| DatePicker field        | 897 B    | 903 B    | 903 B, was 900 B     |
| DatePicker with overlay | 4,077 B  | 4,097 B  | 4,097 B, was 4,080 B |
| DateCalendar            | 3,386 B  | 3,392 B  | 3,392 B, was 3,390 B |
| Both                    | 4,241 B  | 4,265 B  | 4,265 B, was 4,245 B |
| Environment facades     | 1,025 B  | 1,047 B  | 1,047 B, was 1,024 B |

- The common parts are the emitter code every app ships.
- The DatePicker and environment modules did not change. Their increments moved only
  because the shared emitter grew, so their ceilings take the measured values.

**Only an on-screen check confirms:**

- antialiasing of the 1.5 pt stroke against AppKit at 1x and 2x, since GPUI uses 4x
  MSAA for paths;
- Dark inks;
- whether the active pop-up button's accent box and white chevrons should be built;
- that the ComboBox mark sits where CUA-3 measured AppKit's.

## Initial window activation (INACT-1)

A surface starts in the activation state its window has when it is built, not in
"active". `Surface::new` calls `Surface::activation_changed`, the same method the
`observe_window_activation` subscription runs on every later change. So the initial
state and every change share one path. While the window is inactive, that path draws
no focus ring, grey Stepper and date chevrons, and inactive selection fills.
`Renderer::window_active` returns early only when the flag already matches. The flag
starts at "active", so an initial inactive call is never swallowed. An initial active
call is a no-op.

**What GPUI reports at the pinned commit (`58e29b6`):**

- `Window::new` opens the platform window first (`gpui/src/window.rs:1677`). It then
  seeds `Window::active` from `PlatformWindow::is_active()` (`window.rs:1716`).
  `is_window_active` returns that cell (`window.rs:3204`).
- On macOS `is_active` is `isKeyWindow` (`gpui_macos/src/window.rs:1848`). With
  `focus` and `show` set, which `WindowOptions` defaults to (`gpui/src/platform.rs:2801`),
  `MacWindow::open` (`gpui_macos/src/window.rs:985`, reached from the platform's
  `open_window`, `platform.rs:768`) calls `makeKeyAndOrderFront`
  (`gpui_macos/src/window.rs:1314`). This happens before `Window::new` reads
  `is_active`.
- `App::open_window` builds the root view (`gpui/src/app.rs:1616`) before the first
  `window.draw` (`app.rs:1625`). The surface's creation-time state is therefore the
  state of the first frame.
- Later changes come from `windowDidBecomeKey:` and `windowDidResignKey:`. AppKit sends
  them to `window_did_change_key_status` (`gpui_macos/src/window.rs:3217`), which
  spawns the activate callback on the foreground executor. That callback sets
  `Window::active` and runs the activation observers (`gpui/src/window.rs:2181–2193`).
  The observer is registered after the platform window opens, but the callback runs
  later on the executor, so a window that becomes key during creation still delivers
  one activation callback. It finds the flag already active and changes nothing.
- The test platform's `TestWindow::is_active` is always `false`
  (`gpui/src/platform/test/window.rs:432`). Its `activate` goes through
  `set_active_window`, which delivers the change on the next park
  (`platform/test/platform.rs:391–410`). Activating a window that is already the
  active one delivers nothing. An activation also runs `bounds_changed`, which
  re-reads the platform scale factor (`window.rs:3004`).

**First frame in each case:**

| Case                                         | `is_active()` when built     | First frame              | Later                                                |
| -------------------------------------------- | ---------------------------- | ------------------------ | ---------------------------------------------------- |
| App already frontmost, window opens key      | true                         | active look              | the deferred `didBecomeKey` callback changes nothing |
| Window opened while another app is frontmost | false                        | inactive look            | flips to active on the first real activation         |
| App launch, however it is started            | AppKit decides; not verified | the state AppKit reports | the observer flips it once the window is key         |

**Launch order (INACT-1b).** `run_with_environment` asks for activation,
`cx.activate(true)`, before it opens the window, not after `ready` as it did before.
The surface takes its first state from `isKeyWindow` when it is built, and a window
can only be key in an active app, so activating first is what gives an ordinary launch
the chance to build its surface active. The order is valid at that point:

- The run callback is invoked from `applicationDidFinishLaunching:`
  (`gpui_macos/src/platform.rs:1316`, the call at `:1349`), after the activation
  policy is set (`:1320`).
- `App::activate` (`gpui/src/app.rs:1641`) calls the platform's `activate`, which on
  macOS is only `NSApplication activateIgnoringOtherApps:`
  (`gpui_macos/src/platform.rs:647–650`). It reads no window and needs none.
- The window opens after it and `MacWindow::open` still calls `makeKeyAndOrderFront`
  (`gpui_macos/src/window.rs:1314`).
- On Linux and Windows `activate` does nothing (`gpui_linux/src/linux/platform.rs:755`,
  `gpui_windows/src/platform.rs:694`), so the order changes nothing there.

Whether AppKit makes the app active synchronously inside that call, so that
`isKeyWindow` is already true when `Window::new` reads it, is runtime behaviour this
source cannot show. If it is asynchronous, the third row still applies: the surface is
built inactive and the observer flips it when the window becomes key, as before the
reorder. No test can cover this. The test platform's `is_active` is hard-coded
`false` and `run_with_environment` needs the real platform. Only an on-screen launch
can confirm it.

`run_with_environment` opens Tansy's only native window. Sheets, modals, popovers,
tooltips and menus are layers inside that surface. Alerts are AppKit sheets on that
window (`crate::prompt::native`) and open no surface. `Headless` and the accessibility
measurement harness are test-support windows, covered below.

Before INACT-1 the second row drew the active look until the first activation change.
At launch the tree holds only the root until JS commits, so a frame drawn before
activation settles is usually the bare background.

**Audit of other activation-keyed state:**

- Selection colours are read at install (`install_selection_colors`), whatever the
  activation state.
- The motion preference is read when `follow_motion` installs it.
- The environment locale is captured when `environment::install` runs.

None of these waits for an activation. The creation-time sync runs before
`install_selection_colors`, so an active window reads the platform colours once. The
tooltip, press, date-timer and Stepper-timer work on the inactive branch has nothing
to act on at creation. A test asserts that the initial inactive sync posts no event
and arms no timer.

**Test harnesses (INACT-1b):** every test window is active, as it effectively was
before INACT-1, unless its test is about an inactive window.

- Unit tests open windows through `tests::OpenActive`
  (`add_active_window_view`, `add_active_window`, `open_active_window`). Each is
  GPUI's opener followed by `headless::activate`.
- `Headless::build` and the accessibility measurement harness call
  `headless::activate` too.
- `headless::activate` activates through the platform path, parks so the change lands
  before the caller commits or installs anything, and puts back a scale the test set
  before it. The activation's `bounds_changed` would otherwise reset that scale to the
  test platform's 2x.
- The surface is built while the window is still inactive and is then activated once.
  So it draws one more frame before the test's first commit than it did before
  INACT-1, or two when the build set a scale: one at the platform's 2x, then one after
  the scale is put back. With the restore removed, 16 tests fail.
- An opener on an app that already has a window deactivates that window. In the 17
  tests that open several windows on one app, each window is finished with before the
  next one opens.

GPUI's raw openers remain only where a test needs an inactive window or a second one:

- the `field_ring`, `date_field` and `selection_emphasis` harnesses, which can also
  open the inactive windows that INACT-1's tests need;
- the `selection_colors` platform-read test, which opens an empty window with no
  surface;
- the throwaway second windows in `environment` and `selection_emphasis`. Those tests
  are about another window's close, and activating that window would deactivate the
  window under test.

Whether a test's outcome depends on the activation was measured. With the opener's
activation removed, 180 tests fail, all of them in harnesses that were activated
before INACT-1 or by INACT-1. No test in the 53 files INACT-1 left unactivated changes
outcome, so none of their assertions held only because the window was inactive.

One test, `list::two_measured_lists_and_a_nested_list_share_tokens_and_rotate`, was
sensitive to the extra frame. The test failed after one extra frame even without any
activation. List row work rotates on `measurement_frame`, which counts every frame the
surface has drawn. So which viewport a given frame favours depends on how many frames
came before the commit. The test compared the discovery frame with the next one, and
that comparison held only for one parity. It now asserts that each later frame changes
the favoured viewport. That check holds after 0 to 6 earlier frames, which covers the
rotation's full period: `% 2` while discovering, `% 3` after. It still fails when
rotation is removed.

## Default text ink (DARK-TEXT-1, protocol v51)

Text with no colour follows the system label colour. The SEL-COLOR palette
(`selection_colors.rs`) gains `TextInks { label, text }`: `NSColor.labelColor` and
`NSColor.textColor`, read in the same `performAsCurrentDrawingAppearance` block of the
window's `effectiveAppearance` as the selection colours, converted to sRGB with alpha
kept, and each falling back alone to the appearance's measured member. The offscreen
probe (Swift, `NSAppearance(named:)`, no window) read:

| Appearance                        | labelColor               | textColor            |
| --------------------------------- | ------------------------ | -------------------- |
| aqua                              | 0, 0, 0 at 216/255       | 0, 0, 0 opaque       |
| darkAqua                          | 255, 255, 255 at 216/255 | 255, 255, 255 opaque |
| accessibilityHighContrastAqua     | 0, 0, 0 at 216/255       | 0, 0, 0 opaque       |
| accessibilityHighContrastDarkAqua | 255, 255, 255 at 216/255 | 255, 255, 255 opaque |

The named high-contrast appearances read the same as the plain ones; whether a window
under System Settings' Increase Contrast resolves `labelColor` differently was not
measured. `TextInks::LIGHT` and `DARK` hold those values and are what GPUI's test
window and non-macOS builds use.

**Where the ink enters.** Core keeps `color: Option<Color>` to paint; nothing turns an
absent colour into black before the renderer. `paragraph::styled` seeds the root span
with `label` in place of `gpui::black()`; a span with no colour takes its parent span's
colour, so an explicit ancestor colour still wins and only the root of an unset chain
takes the label ink. `input::Look::of` takes `text` for a value with no colour; the
caret, marked-text underline and placeholder (`PLACEHOLDER_ALPHA`, 0.5) derive from
the look's colour as before. ActivityIndicator's grey default, the date field, Stepper
and chevron inks, selection inks and every component that declares its own colour do
not read either ink.

**Refresh.** `Renderer::set_selection_colors` now takes the tree. When `ink` differs
from the cached one it rebuilds every paragraph (`rebuild_paragraph`) and refreshes
every input look (`refresh_input`), one pass over the live nodes. Paragraph rebuilds
see changed run colours and no shaping change, so they return `Repaint` and mark both
memoised shapings `colours_current = false`; the next paint reshapes the painted one
for its colours, keeping the measured size. Inputs see a changed `Look` and drop their
shaping and multiline row and placeholder caches. Nothing relays out and no JS runs.
The trigger is the existing one: `install_selection_colors` before the first frame,
`observe_window_appearance`, and window activation. A palette refresh whose inks did
not change rebuilds nothing.

**Tests.** `tests/text_ink.rs`: unset Text paints `LIGHT.label` and then `DARK.label`
after a flip through the appearance callback, with more shapes and the same layout
writes and measures; explicit black stays black in Dark; an explicit red parent's
unset child stays red; an unset chain takes the label ink; a one-line truncated
paragraph and a paragraph hidden during the flip show the new ink; TextInput values,
a multiline caret and a placeholder follow `text`; a window already Dark before its
first commit creates everything in Dark inks; a refresh with unchanged inks rebuilds
no paragraph. `selection_colors` tests check the per-member fallback. With the
refresh call removed, three of these fail; with the root seeded black again and
`Look::of` falling back to black, three fail. Existing paragraph, hover and animation
assertions that expected opaque black for unset text now expect the label ink (alpha
216/255 times any opacity).

**On-screen only.** Ink against a real NSTextField label and editable field in Light,
Dark and with Increase Contrast; that a flip in System Settings repaints open windows;
gallery cards in Dark.

## No scroller flash when a scroll area first appears (SC-2)

CUA-5 checked SC-1 on screen. AppKit showed no knob when a scroll view first appeared,
in any of 7 tries: 3 app launches sampled from process start, a new NSScrollView after
launch, and 3 new windows. Tansy flashed the gallery's page scroller on all 6 launches.
SC-2 removes the flash. No AppKit path that flashes on its own was measured, so nothing
of it is kept:

- `indicator.rs` has no flash cause, flash constants or fade-in. A shown entry always
  means "scrolled: shown at once, held 500 ms, faded 250 ms".
- `ScrollState` has no per-area flash flag. `shown_indicators` no longer takes the
  scroll state, so `visit_clipping` copies it as it did before SC-1; `record_input`
  borrows it (PF-2, below: the copy there cost 5% of a focus frame through codegen).
- `Indicators` has no `unstamped` flag, and `Animations::request_frame` is as it was
  before SC-1. The flag existed only for a flash noted mid-recording without a clock.
  `scrolled` is now the only source of entries. Every one of its 12 call sites runs in
  an event handler, in prepaint autoscroll or in layout. `begin_frame` or
  `ensure_clock` reads the clock before every recording while an entry exists. A
  clock-less sample of an existing entry is therefore unreachable, and it is asserted
  so. A one-off run of the whole workspace suite with overlay forced on never reached
  that assertion.
- A remounted area (for example a ScrollView in a row that a virtualised list
  remounts) is a new area, and it is also hidden until it scrolls.

The wheel show, the hold, the fade, the hover-strip hold, Reduce Motion and the legacy
"Always" style are unchanged.

Tests (`tests/scroll_indicators.rs`): a first-drawn overflowing ScrollView, List and
multiline TextInput, a ScrollView remounted after launch, and a first frame under
Reduce Motion. For each, the first frame draws no bar, leaves no indicator state, reads
no frame clock for it, requests no frame and arms no timer. 10 s later the window is
still at rest. Each area then shows its bar on a wheel, which proves it overflows. All
five fail on SC-1's code, as do the other tests whose helper now asserts a quiet first
frame.

## Window background follows the appearance (DARK-TEXT-2)

Since v51, unset text is near-white in Dark, so the window fill must follow the
appearance too. `Options::background` is now `Option<tansy_core::Color>` (public API of
`tansy-gpui`), default `None`; `Surface::background` and `Surface::new` take the same
`Option`. The runner and every example build `Options::default()` and set no
background, so they all get the system colour.

**Palette.** `SelectionColors` gains `window_background`: `NSColor.windowBackgroundColor`,
read in the same `performAsCurrentDrawingAppearance` block as the text inks, converted to
sRGB with alpha kept, and kept at the appearance's measured value when the conversion
fails (`with_window_background`). `with_appearance` picks the measured value: 255 in
Light and 30 in Dark, from DARK-TEXT-1's offscreen probe, which an offscreen
`NSAppearance` re-read confirmed (`controlBackgroundColor` reads the same). `FALLBACK`
is white, so GPUI's test window and non-macOS builds paint the Light window as before.

**Where it enters.** `Renderer::window_fill(explicit)` in `retained/paint.rs` returns
the explicit colour when the options set one, else the cached palette's
`window_background`; `RetainedElement::paint` passes it as the `fill` that
`record_frame` paints first. Paint reads only the cached `Hsla`, so no NSColor call
happens per frame. The refresh is the palette's: install before the first frame,
`observe_window_appearance`, window activation. A changed `window_background` makes
`set_selection_colors` return true, so the surface notifies and the next frame paints
the new fill in the same frame as the new inks. A background-only change rebuilds no
paragraph. No JS commit and no relayout is involved. An explicit `Some(colour)`, white
included, never reads the palette.

**Popover.** Popover's default panel (JS, `packages/tansy/src/popover.ts`) follows
`useColorScheme` as Modal's opaque fill does: `#ffffff` in Light and when the appearance
is unknown, `#1e1e1e` in Dark, with border `#c6c6c8`, radius 8 and padding 12 as before.
NSPopover's own panel was not measured. An offscreen probe
(`/tmp/tansy-darktext2/probe/popover.swift`) cannot show an NSPopover from a window that
is not on screen (`isShown` stays false), and the real panel is a vibrant
`NSVisualEffectView` that the window server composites. So the panel uses the window
colour. A Popover `style` with `backgroundColor` keeps that colour in both appearances.
The panel flips only when JS commits. The gallery's Popover card now sets white, because
its content is pinned black. Menu and Picker panels stay white with pinned black text.
DARK-POLISH (below) moved the Dark panel to `#242424` (36), NSPopover's material over
the Dark window drawn offscreen.
`Menu.Item` `children` documents that every Text inside must set a colour.

**Tests.**

- `tests/text_ink.rs` `an_unset_window_background_follows_the_appearance_with_the_ink`:
  a window with no background paints a full-viewport fill of 255. After a flip through
  the appearance callback, with no commit, it paints 30 and the unset label in Dark ink.
  Layout writes and measures do not change. Flipping back gives 255 again.
- `a_window_launched_in_dark_fills_with_the_dark_window_colour`: the window is already
  Dark when it opens, and its first frame is 30.
- `an_explicit_window_background_never_follows_the_appearance`: explicit white and
  explicit blue stay put across Dark and back, and also in a window opened in Dark.
- `tests/selection_colors.rs`
  `the_window_background_follows_the_appearance_and_keeps_it_on_a_failed_read`.
- Mutation checks: with the unset fill fixed at white, the flip and launch tests fail.
  With the explicit colour ignored, the explicit test fails.
- `popover.test.ts` "the default panel follows the %s appearance and an app background
  wins": Light/null `[255,255,255,255]`, Dark `[30,30,30,255]`. A colourless `style`
  keeps the appearance panel, and `backgroundColor` wins. With the panel reverted to
  white, the Dark case fails.

**On-screen only.**

- That the real `windowBackgroundColor` fill matches an AppKit window beside it in
  Light, Dark and Increase Contrast, under both titlebars, including during live resize.
- That a flip in System Settings repaints the fill and the text together.
- That a `#1e1e1e` Popover panel with the `#c6c6c8` border reads acceptably against a
  real NSPopover in Dark.

## Quit Apple Event hook (QUIT-1)

Quits that `AppKit` starts without the runner arrive as the quit Apple Event
(`kCoreEventClass`, `kAEQuitApplication`). That covers a scripted quit
(`osascript -e 'tell application … to quit'`) and logout, restart and shutdown, which
add a `kAEQuitReason` parameter (`AERegistry.h`: "in a kAEQuitApplication event, this
parameter if present is the reason the quit is being sent"). Dock Quit and Activity
Monitor's Quit are expected to send it too. Only the event itself was measured, sent
by process ID from another process; no real Dock, script or logout sent it. `AppKit`'s own
handler checks the attached sheet before it calls `terminate:`. Measured on macOS 26
with a plain `NSAlert` sheet and a quit event sent from another process:

| Sheet               | `AppKit`'s handler                                        |
| ------------------- | --------------------------------------------------------- |
| two or more buttons | replies `userCanceledErr` (-128); app keeps running       |
| one button          | presses that button (completion with its tag), then quits |
| none                | `terminate:` at once                                      |

In the first case neither `terminate:` nor a delegate `applicationShouldTerminate:`
is called, so adding that delegate method to GPUI's `GPUIApplicationDelegate` (which
has none, `gpui_macos/src/platform.rs:75-160`) would not help. A -128 reply to
loginwindow is expected to cancel the logout (not measured). With the old code, the
Tansy runner with a two-button alert answered -128 and was still running 5 s later. A one-button alert
quit, but through `AppKit`'s button press. Tansy's routing says that press reaches JS
as `button 0` rather than `window_closed`; that was inferred and not observed, because
the process exited first.

`quit_event.rs` replaces the event's handler. It is the only module in `tansy-gpui`
allowed `unsafe_code`, and it holds four `unsafe` sites, each with a `// SAFETY:`
proof:

- the `define_class!` declaration of `TansyQuitEventHandler`, an `NSObject` subclass
  with one ivar, an `async_channel::Sender<()>`, and one method,
  `handleQuitEvent:withReplyEvent:`, whose object arguments are taken as optional;
- `init` on the new object;
- `setEventHandler:andSelector:forEventClass:andEventID:`;
- `removeEventHandlerForEventClass:andEventID:`.

The last two are sent with `msg_send!`, because objc2-foundation 0.3.2 gates their
typed bindings behind `objc2-core-services`, which the workspace does not lock. objc2
checks their `UInt32` code encodings against the runtime in debug builds. A `Hook`
owns the handler. Its `Drop` removes the registration before it releases the handler,
so the manager never calls a released object.

The method only posts `()` with `try_send` on a one-slot channel and returns. The
event gets an empty (success) reply, so a logout is never cancelled and waits for the
process to exit. `application::receive_system_quit` is a foreground task. It takes the
first request and runs `Exit::quit`, outside the `AppKit` callback and with no app
borrow held: the alert resolves `window_closed`, the sheet ends in a later task, and
then `App::quit` runs. Two guards keep this to one quit:

1. `App::quit` sends `terminate:` directly (`gpui_macos/src/platform.rs:578-595`) and
   posts no quit event, so the exit never re-enters the handler.
2. A second event while the first request is pending finds the slot full. One after
   the route ran is received and ignored.

The task owns the hook for the app's life, so a later event still meets a live
handler. It is installed in the run callback, which GPUI calls from
`applicationDidFinishLaunching:`, after `AppKit` registered its own handler, so
Tansy's replaces it. If a later GPUI registers a quit event handler of its own after
that point, it would silently replace Tansy's. The real-app check below would catch
that. With no sheet up, the exit is `App::quit` at once, as before. The route never
touches JS or the command channel. The existing `on_app_quit` teardown interrupts JS
as it does for menu Quit, so a hung JS thread does not delay the exit.

Tests: `quit_event::tests` sends real quit events to its own process (the Apple Event
Manager dispatches those directly on the calling thread). One event posts one request,
a second absorbs into the pending one, a third posts again after the first is taken,
and dropping the hook releases the handler. The `alert` tests cover the route:

- a quit with a sheet up ends the sheet, then quits once, with one `window_closed`;
- requests before and after the route ran change nothing;
- a quit with no alert quits at once;
- the hook outlives the first quit;
- a JS submitter blocked in `submit_blocking` is released by the teardown, and the
  route does not wait for it.

Real-app check, debug build, no screen control: a scratch app opens an alert at launch
and a separate process sends it the quit event by PID
(`NSAppleEventDescriptor(processIdentifier:)`).

| Case                                        | Old code            | QUIT-1                                    |
| ------------------------------------------- | ------------------- | ----------------------------------------- |
| two buttons                                 | -128, still running | success reply, exit 0 in 0.37 s           |
| one button                                  | exit 0              | exit 0 in 0.38 s, JS gets `window_closed` |
| two buttons, reason `kAEReallyLogOut`       | not run             | success reply, exit 0 in 0.39 s           |
| two buttons, JS spinning in an endless loop | -128, still running | success reply, exit 0 in 0.38 s           |
| two events at once                          | not run             | both succeed, exit 0, one completion      |
| no alert                                    | exit 0 in 0.15 s    | exit 0 in 0.16 s                          |

No case wrote a crash report. Times include the 0.1 s exit poll.

Not verified: a real Dock menu Quit and a real logout, restart or shutdown. Both need
an on-screen check. That Dock Quit sends this event, rather than calling `terminate:`,
comes from the event's documented role, not a measurement. `AppKit`'s default handler
also does work that Tansy does not use: it consults `NSDocumentController` and passes
the quit reason on. Tansy's replacement drops both.

## A passive popover occludes what lies under it (POP-HIT, CUA-5 C5-1)

**Cause.** `place_popover` recorded a hit box only for the topmost blocking popover.
A passive one (the ComboBox popup, `navigation: "none"`) recorded nothing, and its
rows (plain Views and Text) record no region of their own. Every hit query over the
popup therefore resolved to whatever was painted beneath it. A row over a TextInput
then made `list_press_target` refuse the press: no hover highlight, no `row_action`,
and the popup stayed open. A row over a Button pressed the Button.

**Fix.** `place_popover` now records the passive popover's snapped placed box, the
same box the blocking path records, with `HitIndex::passive_popover_box`. It is an
ordinary occluding region (`Role::Plain`, no press) whose node is the popover. It is
recorded right before the popover's own visit, so it lies above everything painted
before it and below the popover's content and later layers. Consequences:

- Hover, cursor, tooltip owner, file-drop target and the press, slider, stepper and
  divider steps resolve to the popover there, or to a region inside it, never to a
  node beneath.
- A row with no region resolves through `scroll_chain` to its list. The popover
  encloses that list, so `list_press_target` passes its enclosure check, and hover
  highlight, press and release commit as over empty page.
- Press-down marks nothing beneath. Context-menu presses stop at the box.
- A window-drag claim walks from the popover, meets its layer and claims nothing.
- Not `Role::PopoverBox`: `consume_layer_press` absorbs no press on it, light dismiss
  of a passive popup is unchanged (`passive_outside_press` still uses painted
  geometry), and there is no focus scope. Pointer focus keeps its `passive_at` guard.

**Wheel.** `scroll_chain` reads scroll containers, not regions, so the box also records
a `WheelBarrier`: its bounds and how many scroll containers were recorded before it.
Wheel input inside the box whose topmost container was painted before the box gets an
empty chain. The popup's own list is painted after the box and still scrolls. A modal's
window-wide `scroll_floor` was not used, because it would stop wheel input everywhere.

**Layer order.** A passive popup painted above a blocking popover lies above that
popover's full-window dismiss region. A press on the popup is not the blocking layer's
outside, so it no longer light-dismisses it. A newer modal or blocking popover painted
later lies above the passive box, as before.

**Cost.** One 56-byte region and one 20-byte barrier per frame per shown passive
popover, both only on the cold `place_popover` path. Nothing changes without one: the
barrier vector stays empty, and `scroll_chain`'s extra check is one empty-slice `any`
per wheel event. The region adds at most `LARGE_CELLS` grid entries, or one entry in
the large list. The per-node paint loop is untouched. Not timed, because release
builds were out of scope.

**Tests.** `tests/popover_hit.rs` (module of `hit.rs`) checks these cases over a page
holding a TextInput and a pressable View under the popup:

- a row over the TextInput highlights (`SelectionChange`), shows the arrow, takes no
  hover or press beneath and commits `RowAction` then `RequestClose`;
- a row over the pressable never presses it;
- the padding presses, hovers and focuses nothing and keeps the popup open;
- wheel over the padding never scrolls the page, the list still scrolls, and the page
  scrolls again there once the popup is gone;
- presses outside close the popup and reach what they hit, exactly as before;
- `HitIndex`-level: context-menu, hover and press stop at the box and
  `popover_press` consumes nothing; a passive box above a blocking popover is not
  its outside.

`combobox_pointer.rs` now carries CB-FIX-5's probe as
`a_row_over_another_input_tracks_and_commits_like_any_row`. Without the
`place_popover` change, every end-to-end case fails except the two "outside"
controls. Without the per-frame barrier clear, the wheel test fails.

**Not covered by the index.** Overlay scroll-indicator hover strips
(`indicator.rs`, `Indicators::hover`) test raw geometry, so a page indicator under the
popup is still held visible while the pointer is over the popup. This is visual only.
There is no native accessibility hit test to fix.

**On-screen only.** The CUA-5 C5-1 repro (completing Fruit field, click Cherry over
the Catalogue input), the arrow cursor and row highlight over rows that lie over
inputs, and wheel over the popup padding against a scrolled gallery.

## Date-arrow chevrons carry NSDatePicker's ink (DP-FIX-7)

CUA-5 (C5-3) measured the date arrows' chevrons on screen. They had the same 7.5 × 4.5 pt
box as NSDatePicker's, but only 10.1 pt² of ink coverage each against AppKit's 13.05.
The cause was that the arrows drew the numeric Stepper's mitred shape scaled to 7.5 pt,
which gave about a 1.03 pt stroke.

**AppKit.** An offscreen probe drew NSDatePicker (text field and stepper) and NSStepper
cells at 2x into a bitmap. The window was never ordered front, and the activation policy
was `.prohibited`.

- NSDatePicker's chevrons read 13.03–13.06 pt² at both the regular and the small size,
  in Light and in Dark. CUA-5's on-screen 13.05 is reproduced.
- A least-squares fit to the 2x coverage map gives a 45° chevron with round caps. The
  round join fits better than a mitre (SSE 0.167 against 0.190). The fitted stroke is
  1.35–1.39 pt with a reach of about 3.1 pt.
- NSStepper's chevrons read 25.6–25.7 pt² (regular, 11.5 × 6.5 pt ink box), both offscreen
  and in CUA-5's captures. CUA-5's 10.94 for NSStepper was one arm only: `dchev.py` keeps
  the rightmost column cluster.

**GPUI's raster.** Paths are rasterised into a 4x MSAA target, so the coverage a capture
reads is the sample count, not the exact area. An emulation with Metal's standard four
sample positions reproduces the captures:

- the numeric Stepper reads exactly 26.875;
- the CHEV-1 ComboBox mark reads 13.69;
- the old date chevron reads 10.1875 against 10.125 on screen, one sample apart.

At the date arrows' phase (centres snapped to device pixels, 7.5 pt box centred), the
reading jumps by up to 15% for a 0.05 pt change of stroke or anchor. Constants were
therefore chosen from the middle of a plateau, not from the exact-area optimum.

**Change.** The date arrows now draw `chevron.rs`'s round-capped, round-joined builder
(CHEV-1's, now parametrised by `Stroke { reach, radius }`) with `DATE_STROKE`:

- reach 3.09 and half stroke 0.66, so the stroke is 1.32 pt and the box 7.5 × 4.41 pt;
- the box sat 0.15 pt towards the chevron's open side (`DATE_BASE_OFFSET`), where the
  scaled shape sat 0.05 pt that way. CHEV-ALIGN (below) replaced this anchor with
  AppKit's box position.

It reads 12.75 pt² at 2x, 2.3% under AppKit, and every radius and anchor within ±0.02 pt
reads 12.62–12.81. CHEV-1's own 1.5 pt constants would read 13.69 (+4.9%). That is inside
the bar but at its edge, and AppKit's fitted stroke is 1.35–1.39 pt, not 1.5. The mark
therefore keeps those constants, and the date arrows get their own stroke.

The emulated threshold ink box (`dchev.py`'s grey < 200) reads 8.0 × 4.5 pt for the
active inks, as the old shape's did in emulation; on screen that read 7.5 × 4.5. For the
inactive ink the new box reads 7.5 × 4.5, against the old shape's 7.0 × 4.5.

Both boxes moved about 0.1 pt towards the divider, so the pair is about 0.2 pt closer.
At 1x the new chevron reads 13.25–13.5 pt²; AppKit's 1x was not measured.

`stepper::Look` now carries `Chevrons::Numeric` or `Chevrons::Date { width }` in place of
a bare scale. A size cannot tell the two shapes apart: a date field near 20 pt would have
scale 1.

**Not changed:**

- The numeric Stepper is 26.875 against 25.65, or +4.8%, inside the 6% bar.
- Inks, centre snapping, the 7.5 pt width, faces and hit areas.

**Recorded, not built.** AppKit's 15 × 9 px date-chevron box lies on whole device pixels,
0.5 px left of and above each half's centre. Tansy's centre-snapped box straddles pixel
edges. A fit with that alignment matched AppKit's coverage map about ten times better
(SSE 0.36 against 3.5).

**Tests (`stepper.rs`).** A 4x MSAA raster of the real paths at 2x checks that:

- each date chevron is within 5% of 13.05 at three device-pixel centres;
- the numeric chevron is exactly 26.875 and within 6% of 25.65;
- the date boxes are 7.5 × 4.41 pt at their anchor, with a 1.32 pt stroke at 45°;
- another width scales the shape.

With the old scaled shape restored, both date tests fail (10.1875 pt²).

## Calendar focus never rests on a grey day (CAL-GREY)

AMENDMENTS-CUA2 C5-4 and DP-FIX-6's audit items 1 to 4. JS only
(`packages/tansy/src/date-calendar.ts`); no native or protocol change. "Date calendar"
above has the rules.

**The AppKit fact.** CUA-5 recorded Tab into an NSDatePicker that was paged by mouse
while focus was elsewhere: clicking a header arrow makes AppKit's calendar first
responder, and when Tab comes back to it, a ring goes around the whole calendar and no
cell is marked, with the paged month still shown. Tansy keeps R9, a ring on one day,
and puts it on the paged month's first day in range.

**What changed.**

- **Tab entry (audit item 3).** In a month paged away from the value, the shown month's
  first day in range declares `selected`, so native's group entry lands on it for Tab
  and Shift+Tab alike. Before, Shift+Tab fell back to the last stop, a trailing grey
  day. The value in its own month is still the target. Since CAL-ENTRY (v52) the
  grid declares that day as its `focus_entry` instead, and `selected` stays on the
  value; see "Declared focus-group entry" below.
- **Refused picks (items 1 and 2).** A pick while paged, or of another month's day,
  shows the value's month with the pressed node on the value at once. An accepting
  app's value wins in the same commit, so the accepted case still sends one batch.
  This replaces DP-FIX-4's "an app that rejects the day keeps the paged month", for
  the refused case only.
- **App value changes (item 4).** While the grid holds focus, the focused node takes
  the new value in the commit that shows it.

**Costs.** Gzip level 9, against 4,143 B, 3,454 B and 4,305 B at the base:

| Path               | CAL-GREY | Ceiling              |
| ------------------ | -------- | -------------------- |
| DatePicker overlay | 4,200 B  | 4,200 B, was 4,150 B |
| DateCalendar       | 3,522 B  | 3,525 B, was 3,455 B |
| Both               | 4,364 B  | 4,365 B, was 4,310 B |

Items 1 to 3 cost 24, 23 and 30 B. Item 4 costs 33, 45 and 29 B, with the paged month
folded into the state that records the last value. No path sends an extra batch.

**Accessibility cost.** While paged away, the first day reported `selected` to
assistive technology although it was not the value. CAL-ENTRY (v52) removed this cost:
the grid declares its entry cell, and `selected` stays on the value.

**Remaining gaps.**

- An app that accepts a pick only later (asynchronously) first shows the value's month
  for at least a frame, then the accepted day.
- A fast second arrow before JS's batch lands (DP-FIX-6 item 5) and a stale pending swap
  (item 6) are unchanged. A refused pick now always leaves its pending swap behind.
  If the value later becomes that day by another route while a different node holds
  focus, the stale swap overrides item 4's swap, and that one ring does not follow.

## TextInput value ink is the label colour; the gallery follows the appearance (DARK-TEXT-3)

CUA-6 measured an editable `NSTextField` on screen at 38–39 on white and 221 on 30.
That is `labelColor` (about 0.85 alpha), not the opaque `textColor` that DARK-TEXT-1
read offscreen. Its Dark placeholder read 154 on 30, white at about 0.55.

- **Inks.** `TextInks` is now `{ label, placeholder }`. The `textColor` read became an
  `NSColor.placeholderTextColor` read in the same `performAsCurrentDrawingAppearance`
  block. Each member falls back alone. The measured fallbacks:
  - `LIGHT.placeholder` is black at 0.5, the pre-v51 Light value. The live read gives
    127/255, the same pixel on white.
  - `DARK.placeholder` is white at 140/255.
- **`input.rs`.** `Look` carries `color` and `placeholder_color`:
  - an unset style takes `ink.label` for the value, caret and marked-text underline
    (CARET-1 moved an editable input's caret to the insertion point colour; see the
    end of this file),
    and `ink.placeholder` for the placeholder;
  - an explicit colour keeps its placeholder at `PLACEHOLDER_ALPHA` (0.5) of itself.
  - All three placeholder sites read `placeholder_color`: single-line shaping, the
    reorder preview and multiline placeholder rows. A flip changes `Look`, so the
    existing refresh drops shapes and multiline rows as before.
- **Tests.**
  - `text_ink.rs`:
    - `editable_text_follows_the_label_ink_and_an_explicit_colour_wins`;
    - `a_placeholder_follows_the_placeholder_ink_across_a_flip`, which also checks
      that an explicit red keeps red at 0.5 in both appearances;
    - the launch-in-Dark test;
    - the measured-ink test, which checks 140/255 and 0.5.
  - `input.rs` placeholder test and `reorder.rs` preview rows: Light value ink.
  - Mutations, run and restored:
    - value ink back to black: 4 tests fail;
    - placeholder back to half the value ink: 3 tests fail.
- **Gallery.** The gallery picks a registered Light or Dark sheet once per section with
  `useStyles()` (`useColorScheme`). This adds no per-Text wrappers, and the heap peak
  is 23.0 MB, under its 24 MiB bound.
  - The Dark page leaves the native window fill showing.
  - Cards take NSBox's Dark fill, 40 on the window's 30, probed offscreen
    (`/tmp/tansy-darktext3/probe/box.swift`; Light reads 249 on 255).
  - Card accents are mixed halfway to white in Dark.
  - Fields and Modal dialog panels follow the appearance, and the Popover card uses
    Popover's default panel. DARK-POLISH (below) replaced the unprobed Dark picks:
    dialogs are 30 and the field border 47; the field fill stays 30.
  - Chips with their own light fills keep them and keep dark ink: list and hover rows,
    pressable items, message bubbles, section headers, drop zones, the context-menu
    area, tooltip and segment tools.
  - `text-ink.test.tsx` mounts both appearances and checks two things:
    - every card paints 255 in Light and 40 in Dark;
    - no Text root or TextInput reads below 3:1 against its composited ancestors in
      Dark unless it does in Light too.
  - The Light mount differs from the base only by 88 removed `[0,0,0,255]` keys.
- **On screen only:**
  - the value ink against `NSTextField` (expected 39 on white, 221 on 30);
  - the Dark placeholder (154 on 30);
  - the gallery in Dark: Outline chevrons, SplitView dividers, card 34's grey 70
    selection under label ink, Disclosure marks, Modal, Popover and Sheet panels,
    Table and toolbar;
  - hover, pressed and selected styles, which the mount does not exercise.

## Paint-loop regression PF-2

SC-2 (f374c4b9) made focus frames about 5% slower and quiet sibling frames 3–4% slower.
PF-2 recovers both with one binding in `record_input` and changes no behaviour.

**Cause: one copy changed `drain`'s register allocation.** SC-2 turned
`record_input`'s `if let Some(scroll) = state.scroll.as_deref_mut()` into
`if let Some(&scroll) = state.scroll.as_deref()`, a copy of the `ScrollState`.
`record_input` and `visit_clipping` are inlined into `drain`. The copy grew `drain`'s
frame from 0x3f0 to 0x430 bytes and its stack reloads from 199 to 229, counted in the
disassembly. The focus fixture and the siblings fixtures hold only Views, so the
changed line never runs there. The cost is therefore codegen by construction: the
allocator spilled more of the per-node path. One-change builds at the default 16 codegen
units:

- Copy in `visit_clipping` only, borrow in `record_input` (a `&` or `&mut` borrow):
  v0 speed, with 200 reloads.
- Borrow in `visit_clipping`, copy in `record_input`: still 1.04 × v0, with 228 reloads.
- `#[inline(never)]` on `record_input`, with the copy kept: 1.09 × v0. Moving the
  function out of line is not a fix.
- `&` borrow in both functions: the same times as the fix on every row measured.
  `&mut` in both was slow in about a third of processes.

`visit_clipping` keeps SC-2's copy. The SC-2 section's sentence that both paint sites
copy the state no longer holds for `record_input`.

**This is a layout draw, not a cost of SC-2's logic.** v0's own source (82c73e36),
built with tansy-gpui at 8 and 32 codegen units, has 226 and 221 reloads in `drain`. It
measures 1.08 and 1.04 × the 16-unit v0 binary on focus frames. At 8 and 32 units, main
and PF-2 measure about the same (1.04–1.05). So v0's speed at 16 units is the good draw
of `drain`'s allocation. SC-2 lost that draw, and PF-2 restores it at the setting that
ships. Over 20 interleaved runs, the share of runs above 1.03 × v0 on focus frames is
0–3 of 20 for both v0 and PF-2, and 20 of 20 for main.

Release A/B (M4 Pro, 6 interleaved rounds, medians, ratio to v0 = 82c73e36; main =
264e314c):

| Row                                  | v0 ms  | main  | PF-2  |
| ------------------------------------ | ------ | ----- | ----- |
| focus 20000 `tab_frame`              | 0.319  | 1.052 | 0.989 |
| focus 20000 `focus_visible_frame`    | 0.319  | 1.050 | 0.989 |
| focus 5000 `tab_frame`               | 0.083  | 1.048 | 0.988 |
| focus 5000 `focus_visible_frame`     | 0.083  | 1.048 | 0.988 |
| held over siblings 5000 `held_quiet` | 0.0587 | 1.041 | 0.990 |
| held over siblings 5000 `tick`       | 0.0622 | 1.036 | 0.992 |
| siblings 20000 `no_change_frame`     | 0.2245 | 1.036 | 0.998 |
| siblings 20000 `paint_only_update`   | 0.2360 | 1.038 | 1.002 |
| siblings 5000 `no_change_frame`      | 0.0580 | 1.034 | 1.000 |
| siblings 5000 `paint_only_update`    | 0.0600 | 1.042 | 1.000 |
| `views_1000` quiet                   | 0.0484 | 1.006 | 0.992 |

Across the default, `--stepper-only`, `--list-only`, `--list-scroll-only` and
`--focus-only` modes there are 167 rows. Eight came out more than 2% above main in that
run. A 10-round rerun of the list modes left two, each a few microseconds:

- `list_scroll_end_append` 5000 `commit_frame`: 0.138 ms, against 0.135 for main and
  v0 (24 runs each).
- `scroll_list` 5000 `no_change_frame`: 0.014 ms in 22 of 24 runs, where main splits
  0.013 / 0.014. The row prints in 1 µs steps.

Both fixtures hold only Views, so the changed line never runs there either. The borrow
in both functions gives the same `commit_frame` time. The other six rows are noise:

- Two default-mode list rows where main had a fast mode in some rounds and PF-2 matched
  v0: 20000 `first_mount` and 20000 `text_update_in_window`.
- Four rows a 1 µs print step apart.

## TextInput insertion point and native blink (CARET-1)

CUA-7 (C7-2) found AppKit's caret accent blue and blinking on macOS 26, and Tansy's
steady and in label ink. CARET-1 probed AppKit offscreen in its own process and its own
window (`/tmp/tansy-caret1/probe/`), then matched it.

**What AppKit does (probe, macOS 26, default accent):**

- **Colour.** `NSColor.textInsertionPointColor` (macOS 14+) resolves to sRGB
  (0, 122, 255), opaque, under `aqua`, `darkAqua` and both high-contrast forms. It is
  the same as `controlAccentColor` (`colors.txt`). CUA-7's on-screen ≈ (52, 120, 246) is
  this colour after display colour management.
- **Independent of the text colour.** The field editor of a field whose `textColor` is
  `systemRed`, and an `NSTextView` whose `textColor` is green, both keep
  `insertionPointColor` = `textInsertionPointColor`. The text view's indicator `color`
  is the same catalog colour (`probe2/colour.txt`).
- **Shape.** The `NSTextInsertionIndicator` bar layer is 2 pt wide with corner radius
  1.1. CUA-7 measured about 1 pt on screen. `CARET_WIDTH` (1 pt) is unchanged.
- **Blink.** One repeating `CAAnimationGroup` of 1.0 s on `sublayers.indicator.opacity`,
  two discrete `CAKeyframeAnimation`s (`blink.txt`):
  - 0–0.65 s: 0, 0.25, 0.5, 0.75, 1 at 37.5 ms steps, then 1 held;
  - 0.65–1.0 s: 1, 0.75, 0.5, 0.25, 0 at 37.5 ms steps, then 0 held.

  This is a four-step ramp, not a hard toggle. The sampled presentation opacity
  matches it.
- **Defaults.** With `-NSTextInsertionPointBlinkPeriodOn 200
  -NSTextInsertionPointBlinkPeriodOff 800` the segments become 0.2 s and 0.8 s. The
  37.5 ms steps stay (`blink-defaults.txt`). Both keys are unset on the probe machine,
  so 650 / 350 ms is the default.
- **Restart.** `insertText:` removes the animation and shows the caret solid. The first
  fade-out then starts about 0.70 s after the edit: the keyframes' 0.65 s plus about
  50 ms before AppKit re-adds the group. Opacity 0.5 is crossed at about 0.74 s
  (off) and 1.09 s (on).
- **Inactive window.** A window that resigns key switches the indicator to
  `displayMode` Hidden, opacity 0. Regaining key fades it in over about 0.2 s, then the
  cycle restarts as after an edit.
- **Range selection.** A non-empty selection hides the indicator (`displayMode`
  Hidden).
- **Non-blinking setting.** `AXPrefersNonBlinkingTextInsertionIndicator()` is a public
  C function in `Accessibility.framework` (macOS 15+, `AXSettings.h`), with
  `AXPrefersNonBlinkingTextInsertionIndicatorDidChangeNotification`. It read `false`
  here. Native honours it since CARET-1b (below).

**What native does:**

- **Palette.** `SelectionColors::insertion_point` sits beside `ink`. It is resolved in
  the same `performAsCurrentDrawingAppearance` block as the other colours, behind
  `objc2::available!(macos = 14.0)`. A failed or missing read keeps the measured
  `INSERTION_POINT`, one value for both appearances. It refreshes exactly where `ink`
  does: install, appearance change and activation (accent changes arrive while another
  app is frontmost). `set_selection_colors` compares the whole palette, so a change to
  this member alone still repaints. It is not baked into `Look` or any shaping.
- **Which caret takes it.** The caret of the focused editable `TextInput`, single-line
  or multiline, whatever `color` its style declares. AppKit's insertion point does not
  follow `textColor`. A read-only input's caret keeps today's rule: its value ink,
  steady. So does an input whose accessibility state declares `disabled`. TextInput
  has no `disabled` prop of its own, and that declaration still leaves it focusable. The marked-text underline keeps the value ink in both paint paths. They used
  to share the caret's colour; they no longer do.
- **Blink.** Native paints the caret on or off and switches where AppKit's ramp crosses
  half opacity, so each toggle is one repaint. With the default periods (CARET-1b reads
  the user's), from a restart: shown 0–725 ms (the
  650 ms hold plus 75 ms, half the ramp), hidden for 350 ms, then shown 650 ms and
  hidden 350 ms per 1 s cycle. Phase 0 is solid. A boundary belongs to the phase it
  starts, and the next deadline is always strictly later, so a wake at exactly the
  deadline cannot re-arm a zero-length timer. The hidden share (35%) matches CUA-7's
  5 of 14 frames with no caret.
- **Restart.** The phase is keyed on (input, `EditState::revision`). Core bumps the
  revision on every text, selection and marked-text change. So an edit, a caret move,
  a selection change, an input-method update and a focus change all show the caret
  solid and restart the phase. A window regaining key draws a solid caret and restarts
  too, because an inactive frame draws no caret (`paint.rs`'s `focused` already
  excludes inactive windows) and so clears the key.
- **When it blinks.** Only when all of these hold: a focused editable input, an active
  window, an empty selection, blinking allowed by the settings (CARET-1b), a caret the
  frame recorded (not culled, and the multiline caret row in the viewport), and a
  renderer clock. The clock is read only once the other conditions hold. Otherwise
  there is no deadline and no timer. Since CARET-1b an editable input hides its caret
  beside a range selection; a read-only or disabled one keeps today's steady caret.
- **Per frame.** `Renderer::caret_frame` (`retained/input_caret.rs`, `#[inline(never)]`)
  runs once, after the recording pass, before `emit`. It reads the clock once (the same
  executor clock as tooltips) and returns a `Caret`. `emit` receives it in a `Marks`
  struct with the text selection, and only the `PaintOp::Input` arm reads it. Nothing
  was added to `Traversal`, `input::Frame`, `record_input` or `drain`. The palette
  struct `Traversal` copies grew by one `Hsla` (16 bytes).
- **Hidden phase.** A hidden phase skips only the caret quad. Caret geometry,
  `caret_bounds`, `Coordinates` and every IME rectangle are unchanged, so a blink never
  invalidates character coordinates.
- **Timer.** `Surface::arm_caret_timer` follows `arm_indicator_timer`. It runs from the
  element's paint, after the frame: at most one task, replaced when the deadline
  changes and dropped when there is none. The wake clears it and calls `cx.notify()`,
  nothing else. The frame that follows reads the phase from the clock and arms the
  next toggle. So a blink lays out, shapes and measures nothing, sends no batch and runs
  no JS, and a blocked JS thread does not stop it.
- **Benchmarks.** `render_timing` drives the GPUI test executor, whose clock moves only
  on `advance_clock`. The modes that advance it (sheet fade, Stepper ticks, the date
  and Stepper idle gates, the 16 ms list drag frames) have no focused editable input
  with an empty-range caret. The focus, multiline and date-keys rows never advance it
  by 725 ms with a caret shown, so no blink wake fires in any measured row. There is no
  bench-only switch.

  Rows that edit or move a painted caret (`--modal-only` typing, the multiline typing
  and navigation rows) still pay for the restart. Each such frame moves the deadline,
  so `arm_caret_timer` drops one task and spawns one new timer task inside the measured
  frame. Frames with no focused editable input pay only the focus lookup in
  `caret_frame`.

**Tests** (`src/tests/input_caret.rs`; phase units in `retained/input_caret.rs`):

- Colour: single-line and multiline carets paint `INSERTION_POINT`, an explicit red
  input's caret too, and a palette refresh repaints the new colour without a commit.
  The marked-text underline stays in label ink, and a read-only caret keeps its red
  value ink.
- Blink at 724/725, 1074/1075 and 1724/1725 ms, with one frame and one timer per
  toggle, zero layout writes, styles, shapes and measures, and no events.
- Solid restart on an edit, a caret move, marked text and regaining key.
- No frame and no timer over 5 s: with no focus, with a range selection, with focus
  on a View, with a read-only input, with an input declared disabled, with a multiline
  caret row wheeled out of the viewport, and with the window inactive.
- `text_ink.rs`'s `editable_text_follows_the_label_ink_and_an_explicit_colour_wins`
  now expects the caret in `INSERTION_POINT` in both appearances; it pinned label ink.
- Mutations, run and restored:
  - no range-selection check: 1 test fails;
  - revision left out of the restart key: 2 fail;
  - caret always shown: 5 fail;
  - caret ink never applied: 7 fail;
  - `drew_caret` ignored: 1 fails (the scrolled-out multiline caret);
  - the disabled declaration ignored: 1 fails.

**Gaps** (the first two and the range selection closed by CARET-1b, below):

- **Not reproduced:** the four-step ramp, which would take eight repaints a second
  instead of two; the ~0.2 s fade-in on regaining key; and about 50 ms of restart
  latency.
- **Not measured:** whether AppKit restarts the phase on a key or click that leaves
  the text and selection unchanged. Native does not restart then, because the revision
  does not move.
- **On screen:** not checked. Neither the blink nor the accent caret was captured
  against `NSTextField`.

### Blink settings and range selection (CARET-1b)

CARET-1b closes CARET-1's gaps 1, 2 and 4. The probes are in `/tmp/tansy-caret1b/probe/`
(`blink2` and `blink3` set the keys in the registration domain of their own process
only; nothing wrote the user's defaults or accessibility settings).

**What AppKit does with the period defaults (probe, macOS 26):**

- **Each key falls back alone.** On 200 with Off 0 gives 0.2 / 0.35 s. Unset, 0, a
  negative value, `nan` and non-numeric strings each give that key's default
  (650 or 350 ms).
- **Any positive value is honoured**, read as a double: "300.7" gives a 0.3007 s
  segment; 0.5, 0.01 and 1 ms all animate; Off = 10^8 ms gives a 100 000 s off
  segment. No clamp was found at either end.
- **The ramp compresses below 150 ms.** The four steps stay 37.5 ms in a segment of
  at least 150 ms. A shorter segment spreads them over the whole segment (100 ms:
  25 ms steps).
- **A restart holds the caret solid for one on segment.** The group is then added,
  starting at its off segment. With On = 1000 and 2000 ms the caret stayed solid for
  that long before the first fade, so a very long On shows the caret solid. Values
  above 2000 ms were not sampled past their on segment.

**What native does:**

- **Settings.** `CaretSettings { periods, steady }` lives in the renderer's blink
  state, not in `SelectionColors`, so `Traversal` does not grow. It is read by its own
  reader (`selection_colors::caret_reader`) at the palette refresh points: install,
  appearance change and activation. A change repaints once, and a blinking caret
  restarts solid under the new settings. A window without an `AppKit` view (GPUI's
  test window) reads AppKit's defaults, so no test reads the user's real settings.
- **Changed test.** In `tests/input.rs`,
  `shift_click_and_drag_select_and_the_rectangle_matches_the_line` used to assert a
  caret quad beside a selection. It now asserts the head geometry and no quad there.
- **Periods.** `NSUserDefaults.doubleForKey:` reads `NSTextInsertionPointBlinkPeriodOn`
  and `…Off`, so launch arguments, the app domain and the global domain apply as they
  do for AppKit. `BlinkPeriods::from_milliseconds` follows the probe. A value that is
  not a positive finite number takes that key's default. Other values clamp to
  [1 ms, 10^8 ms]:
  - The floor is Tansy's own deviation. It keeps the cycle non-zero, and AppKit below
    1 ms flickers faster than any display frame anyway.
  - The ceiling keeps every deadline representable and looks the same.
- **Phase.** Each segment switches at half its ramp, `min(75 ms, segment / 2)`. From a
  restart the caret is shown for `on + half(off)`, hidden until `on + off + half(on)`,
  and then repeats every `on + off`. The defaults give CARET-1's 725 / 350 / 650 ms
  exactly.
- **Prefer non-blinking.** `non_blinking.rs` loads `Accessibility.framework` with
  `dlopen` and looks up `AXPrefersNonBlinkingTextInsertionIndicator` and its
  notification name with `dlsym` at run time. A missing symbol (macOS 11–14) reads
  as "blink".
  - It is the only route. The SDK declares the setting only in `AXSettings.h` (no
    AppKit or Objective-C accessor), no crate in `Cargo.lock` binds the framework, and
    a static link would fail to launch before macOS 15.
  - It is `tansy-gpui`'s second allowlisted unsafe module, after `quit_event.rs`.
  - With the setting on, the caret stays shown and no timer runs.
  - A per-surface observer on the default notification center posts on a channel, and
    the surface's task re-reads the settings. The name's value on macOS 26 is
    `com.apple.accessibility.non.blinking.cursor.status`.
  - `NSUserDefaultsDidChangeNotification` is not observed: Foundation does not post
    it for changes from another process. Activation picks those up.
- **Range selection.** A focused editable input hides its caret quad while its
  selection is non-empty, single-line and multiline, and nothing wakes. Caret
  geometry, `caret_bounds` and every IME rectangle are unchanged. Collapsing the
  selection shows the caret solid and restarts the blink, through the edit revision.
  Read-only inputs and inputs declared disabled keep today's caret beside a selection.

**Tests:**

- Phase units: the 200 / 800 ms periods, a 100 ms segment switching half way, per-key
  fallback (0, negative, NaN, ±∞), the clamp at 10^-9 and 10^300, and a strictly-later
  sweep over four period pairs.
- Surface tests: the user periods set the phases; an activation re-read restarts the
  caret solid under new periods and an unchanged read repaints nothing; prefer
  non-blinking stays shown with zero timer starts (single-line, multiline, after an
  edit); the change notification re-reads it both ways.
- Range selection: hidden with its geometry kept and nothing waking, single-line and
  multiline; hidden even with non-blinking on; a read-only caret stays beside a
  selection.
- `non_blinking.rs`: both symbols resolve on macOS 15+, and a post on a private
  center reaches the channel, coalesces, ignores other names and stops when the
  observer drops. No test reads the user's real defaults or accessibility setting.
- Mutations, each run and restored: range never hidden, range allowed to blink,
  steady ignored, periods ignored, the refresh skipping the caret, the notification
  re-reading nothing, no restart on a change, a fixed 75 ms half ramp, keys falling
  back together, and no floor. Each fails at least one test.

**Gaps:**

- AppKit's own caret with "Prefer non-blinking" on was not measured; the setting was
  not toggled. Which center the system posts the change notification to is also
  unverified. The default center is the documented one, and activation re-reads the
  setting anyway.
- A defaults change made by another process while the window stays key waits for
  the next activation or appearance change.
- A selection inside marked text was not measured.

## Chevron boxes on AppKit's pixel positions (CHEV-ALIGN)

**Fact.** `NSDatePicker` lays each 7.5 × 4.5 pt arrow chevron box 0.25 pt up and to the
left of its half's centre, at both sizes and at 1x and 2x. Tansy centred the box on the
snapped centre instead. Its boxes straddled pixel edges at 2x, and the Up box sat half a
pixel below its half's centre. This is not a rule for every AppKit chevron. CHEV-1's
captures put the `NSPopUpButton` pair and the pull-down chevron 0.5 px below the
centre of their 48 px frame, and the `NSStepper` ink box reads 0.5 px right of centre at
2x.

**Evidence.**

- An offscreen AppKit probe drew `NSDatePicker` and `NSStepper` at 1x and 2x, regular
  and small, Light. Every date chevron box starts 0.25 pt up and left of its half's centre:
  - at 2x, that is whole pixels: `[c − 8, c + 7) × [c − 5, c + 4)` px;
  - at 1x, it is the pixel left of centre and half a pixel up.
- On screen (CUA-6), AppKit's regular boxes are 20 px apart top to top, and Tansy's
  were 19. The Up box sat 0.5 px below its half's centre and the Down box 0.5 px above,
  so the half pixel explains CUA-6 C6-3 completely.
- **ComboBox at 1x** (CHEV-1 capture, read from the pixels, not emulated):
  - across, the 7.5 pt box starts on the pixel left of centre;
  - down, the box top reads about 9.25–9.5 px, against a centred 9.75, so neither rule
    is exact there.
- **ComboBox and gallery Picker at 2x:** both centre on half pixels, so floor and round
  give the same box. This is argued from the geometry, not emulated.
- **Picker regression risk:** a Picker whose content centre lands on a whole pixel now
  draws its pair one device pixel higher than before. That runs against the popup
  evidence above, though Tansy's Picker layout is not `NSPopUpButton`'s (CUA-5
  C5-6).

**Method.** DP-FIX-7's 4x MSAA emulator rasterised Tansy's real triangles and compared
them with AppKit's coverage maps at fixed registration (half centre on half centre, no
free shift). The emulator reproduces Tansy's own on-screen capture of the old placement:
SSE 0.31 / 0.06. The table gives SSE per chevron, summed over the map.

| Kind                    | Scale | Case                                      | SSE before | SSE after | Ink before | Ink after | AppKit ink                                          |
| ----------------------- | ----- | ----------------------------------------- | ---------- | --------- | ---------- | --------- | --------------------------------------------------- |
| Date, regular and small | 2x    | offscreen, Up                             | 13.51      | 0.61      | 12.75      | 12.81     | 13.06                                               |
| Date, regular and small | 2x    | offscreen, Down                           | 3.85       | 0.61      | 12.75      | 12.81     | 13.05                                               |
| Date, regular           | 2x    | on screen (CUA-6), Up                     | 13.34      | 0.60      | 12.75      | 12.81     | 13.06                                               |
| Date, regular           | 2x    | on screen (CUA-6), Down                   | 3.82       | 0.61      | 12.75      | 12.81     | 13.06                                               |
| Date, regular           | 1x    | offscreen, Up                             | 2.83       | 0.21      | 13.25      | 13.25     | 13.03                                               |
| Date, regular           | 1x    | offscreen, Down                           | 0.40       | 0.33      | 13.25      | 13.50     | 13.03                                               |
| Date, small             | 1x    | offscreen, Up                             | 1.56       | 0.32      | 13.50      | 13.50     | 13.01                                               |
| Date, small             | 1x    | offscreen, Down                           | 0.68       | 0.28      | 13.50      | 13.25     | 13.92 (the window includes part of the divider row) |
| Numeric Stepper         | 2x    | offscreen, Up                             | 17.11      | unchanged | 26.875     | 26.875    | 25.70                                               |
| Numeric Stepper         | 2x    | offscreen, Down                           | 5.42       | unchanged | 26.875     | 26.875    | 25.72                                               |
| Numeric Stepper         | 1x    | offscreen, Up                             | 12.28      | unchanged | 24.25      | 24.25     | 25.68                                               |
| Numeric Stepper         | 1x    | offscreen, Down                           | 3.09       | unchanged | 24.25      | 24.25     | 25.75                                               |
| ComboBox / Picker mark  | 2x    | half-pixel centres (argued, not emulated) | —          | —         | 13.69      | 13.69     | about 14 (CHEV-1)                                   |

Ink stays within 5% of each kind's target at both scales: date 12.81 at 2x (−1.8% from
AppKit's 13.05), 13.25–13.5 at 1x (+1.7% to +3.6%). The stroke is unchanged.

**Rules adopted.**

- **`chevron.rs` mark (ComboBox, Picker `down` and `up_down`): unchanged, the centred
  box origin rounds to device pixels.** The delegate proposed a floor. The manager kept
  rounding because the evidence is mixed and was not emulated: floor matches the
  ComboBox across at 1x, but the `NSPopUpButton` pair sits 0.5 px _below_ centre, and
  floor would move a Picker whose centre lands on a whole pixel one device pixel up.
  `f32::round` breaks ties away from zero, so a mark at negative window coordinates
  rounds the other way; content there is not on screen.
- **Date arrows: `DATE_BOX` (7.5 × 4.5 pt) sits `DATE_BOX_SHIFT` = 0.25 pt up and left
  of the snapped half centre.** The apex touches the box edge it points at, and the
  4.41 pt stroke leaves its 0.09 pt spare on the open side. This replaces
  `DATE_BASE_OFFSET`. The offset is baked into the cached template, so paint gains no
  arithmetic.
  - At 2x it is the floor rule, because `Chrome::new` snaps the centres to device
    pixels.
  - At 1x the floor rule would put the box top on the pixel above. That reads SSE
    3.2–3.7 against AppKit, against 0.21–0.33 for AppKit's half-pixel position, so the
    date arrows follow AppKit there rather than the floor.
  - At 1.5x the box is on whole pixels across and 3.75 px down from the centre; no AppKit
    reference exists for that scale.
- **Pair.** Both boxes sit alike in their halves, so the pair is as far apart as the half
  centres: 20 px top to top at 2x for the regular field, AppKit's spacing.
- **Numeric Stepper: unchanged.** Its mitred ST-7 shape is not AppKit's. Sweeping a
  translation of both chevrons gives a best mean SSE of 5.3 at 2x, at +0.25 pt across
  and 0.25 pt up. That offset mends Up (17.1 → 2.6) but worsens Down (5.4 → 8.1), so the
  shape's Up/Down spacing is the mismatch, not its alignment.
  - At 1x the best sweep point moves the chevrons 0.625 pt up. That mostly undoes
    `Chrome::new`'s round-half-up of the odd 13 px halves (6.5 → 7).
  - Each offset also points across the other way from the date rule.
  - It is recorded, not built.

**Perf.** `chevron::path` is called only from `paint.rs`'s `record_chevron`, which is
`#[inline(never)]` and outside `drain`. In it `round` becomes `floor`, with no new
allocation and no new branch; the instruction counts were not checked. The date arrows'
paint path is untouched. Only the cached template's constants change.

**Tests.**

- **New:** `chevron::tests::a_box_that_cannot_centre_on_pixels_moves_up_and_left` checks
  1x, 2x and 1.5x, on both sides of zero.
- **New:** `stepper::tests::date_chevron_boxes_lie_on_device_pixels_as_nsdatepickers_do`
  checks the box 0.25 pt up and left at 2x and 1x, whole pixels at 2x, the 1x half pixel,
  and the pair spacing.
- **New:** a 1x ink loop in `date_chevrons_carry_nsdatepickers_ink_through_gpuis_msaa`.
- **Updated, because the rule changed:**
  - `chevron::tests::the_box_origin_lands_on_device_pixels_at_one_and_two_x`: the drift
    is now "centred, or up to one device pixel up and left", where it used to be "within
    half a pixel";
  - `stepper::tests::date_chevrons_fill_the_7_5_by_4_5_box_with_a_1_32_point_stroke`:
    the box position asserted is now AppKit's, where it used to be the 0.15 pt anchor.

## Declared focus-group entry (CAL-ENTRY, protocol v52)

CAL-GREY moved the calendar's `selected` declaration to a stand-in day while the grid
was paged, because native entry read only `selected`/`checked`. Its report and C5-4
recorded the cost: the tree and the accessibility mirror said a non-value day was
selected (CUA-6 C6-3 found it was not exposed as AXSelected on screen), and the value's
grey cell lost its accent while the grid held focus. Protocol v52 adds the View-only
`focus_entry` position (docs/protocol.md "Version 52"), and the calendar declares it
on the grid instead, so `selected` stays on the value.

**Why a group-level position.** The brief preferred a per-cell boolean. A cell flag
cannot keep an undeclared group's entry cost unchanged: the selected value can precede
the entry cell in tree order (a leading grey day), so a merged walk could no longer stop
at the first selected cell, and every group with an early selection would scan to its
end. A position on the group is read before any walk. It needs no Pressable forwarding
and adds nothing to the per-node walk loop. JS knows the position: the calendar's cells
are its 42 direct children in grid order. The cost is that the declaration is
positional and counts direct children only.

**Native.** See "Native Tab entry into declared focus groups" above. `group_entry`
tries the declared cell first and otherwise runs exactly the v32 walks, so a group
without the declaration visits the same nodes as before (a test pins 2 visits for a
1,000-member group selected first, and 1,001 selected last, as the v32 test does).
The `focus_siblings` rows Tab across plain siblings and never reach `group_entry`;
`tab_from`, `next`, `previous` and `can_focus` are unchanged.

**Change reporting.** A real change sets the existing `NodeChange::focus_group` bit,
which now covers both declarations, because the 32-byte record has no free bit and the
change-set contract reports every prop change. Its native consumers are the cached
accessibility snapshot rebuild and the v49 selected-style ownership (the group's cells
are re-owned once, O(cells)). Neither is per frame, and there is no layout or paint
invalidation.

**Costs.** Gzip level 9 against the v51 base (4,197 B, 3,509 B and 4,375 B; field
902 B; environment facades 1,057 B):

| Path                | CAL-ENTRY | Shared plumbing only | Calendar only |
| ------------------- | --------- | -------------------- | ------------- |
| DatePicker field    | 906 B     | 906 B                | 902 B         |
| DatePicker overlay  | 4,236 B   | 4,223 B              | 4,198 B       |
| DateCalendar        | 3,530 B   | 3,529 B              | 3,524 B       |
| Both                | 4,397 B   | 4,386 B              | 4,378 B       |
| Environment facades | 1,079 B   | 1,079 B              | 1,057 B       |

The shared plumbing is the `focusEntry` validation and the patch in the op emitter, in
every app. Its render-phase check runs inside `validateContextMenu`, which
`createInstance` already calls: a separate call in `host-config.ts` shifted esbuild's
frequency-based minified names (`r` and `s` swapped) in the toolbar, Table, Sheet and
SearchField "unused leaves 0 B" equality checks, and cost the locale hooks 4 B over
their 250 B ceiling. The calendar's own change is +1 to +15 B. The ceilings take the
CAL-ENTRY numbers; the field reaches its 906 B ceiling exactly.

## Picker and Menu follow the appearance (PICKER-DARK)

Until this stage Picker's trigger and every Menu panel (Picker's list included) were
white with pinned black ink in both appearances (DARK-TEXT-1), and the Picker chevron was
opaque black. They now follow the window's appearance the way Popover does: each reads
`useColorScheme()` once (Picker for its trigger, `AnchoredMenu` for its panel, which
hands `dark` to its items and separators through the existing menu context, so a
250-row Picker list adds no subscription per row). `null` counts as Light. JS only; no
native, wire or protocol change.

**Light is unchanged byte for byte**: every Light and `null` reconciler golden and Light
test assertion stays as it was. The probe below shows that NSPopUpButton's own Light face
is 236 with label ink (36 on it), not Tansy's white bordered face with black ink; CUA-5
recorded that before this stage, and Light keeps Tansy's bordered design.

**Probe** (`/tmp/tansy-pickerdark/probe/probe.swift`: offscreen, activation policy
prohibited, a never-ordered window, `cacheDisplay` at 2x, `NSAppearance(named:)` aqua and
darkAqua, semantic colours read in `performAsCurrentDrawingAppearance` as sRGB). The
NSPopUpButton images are read as raw RGBA (the flattening step of the probe did not
composite), so on-screen values below are that alpha composited by arithmetic:

| NSPopUpButton part  | Light raw       | Dark raw        | Dark composited               | CUA-5 on screen |
| ------------------- | --------------- | --------------- | ----------------------------- | --------------- |
| Face                | black at 20/255 | white at 20/255 | 47.6 on the 30 window         | 47 (Light 236)  |
| Border stroke       | none            | none            |                               |                 |
| Text and chevrons   | black, peak 219 | white, peak 219 | label ink 216: 223 on 47      | 223 (Light 36)  |
| Disabled face / ink | black 10 / 73   | white 10 / 71   | not used: Tansy keeps opacity |                 |

The coverage peak reads 219, but the on-screen inks (36 on 236, 223 on 47) are exactly
`labelColor` at 216/255, so Tansy uses that.

| Semantic colour (sRGB)                      | Light      | Dark             |
| ------------------------------------------- | ---------- | ---------------- |
| `labelColor`                                | 0,0,0 a216 | 255,255,255 a216 |
| `secondaryLabelColor`                       | 0,0,0 a127 | 255,255,255 a140 |
| `separatorColor`                            | 0,0,0 a25  | 255,255,255 a25  |
| `selectedContentBackgroundColor`            | 0,100,225  | 0,89,209         |
| `selectedMenuItemTextColor`                 | 255        | 255              |
| `controlAccentColor`                        | 0,122,255  | 0,122,255        |
| `NSVisualEffectView` `.menu`, behind window | 213        | 66               |
| `NSVisualEffectView` `.menu`, within window | 237        | 38               |

The two `.menu` rows are what AppKit draws for the material offscreen, where nothing is
composited behind it; the real panel is vibrant and was not measured.

**Picker trigger in Dark** (`packages/tansy/src/picker.ts`):

- Face white at 20/255 (`#ffffff14`), NSPopUpButton's raw face: 47 on the window, 57 on
  the gallery's 40 card. A translucent face keeps AppKit's relation to whatever is under
  it, as an opaque 47 would nearly vanish on a 40 card.
- The 1 pt border stays (geometry, and the focus border), in `separatorColor` (white at
  25/255). AppKit draws no stroke, so this rim is Tansy's.
- Value text and both chevrons in `labelColor` (white at 216/255), declared explicitly
  rather than left to the native unset ink, so the face, text and chevron change in the
  same JS batch on a flip. The chevron must be explicit on the wire anyway.
- Placeholder `secondaryLabelColor` (white at 140/255). Light's `#808080` is the same
  colour composited on white.
- Focus border `#007aff` (`controlAccentColor`, the same in both) and disabled opacity
  0.5, as in Light.

**Menu panel in Dark** (`packages/tansy/src/menu.ts`; Picker's list is a Menu):

- Fill 66 (`#424242`), the `.menu` material's offscreen behind-window fill. It is clearly
  distinct from the 30 window, the 40 card and the Picker face.
- Border and separators `separatorColor` (white at 25/255).
- Titles and check marks `labelColor` (white at 216/255), explicit as for the Picker.
- Highlight `selectedContentBackgroundColor` (0,89,209). Text cannot change colour with
  native focus, so the highlight must be a fill the resting ink reads on: the Dark label
  ink on it is about 5:1 and close to AppKit's white-on-accent row. Light keeps
  `#d5e3fb` under black.
- Disabled items keep opacity 0.4.
- A Menu item's custom `children` no longer need their own colour: unset text takes the
  native label ink, which reads on the default panel in both appearances.

**App colours win.** Picker `style` and `itemStyle`, Menu `style`, `Menu.Item` `style`
and `titleStyle` and `Menu.Separator` `style` merge after the defaults, as in Light. The
chevron and the Dark highlight have no app hook. An app that gives a Picker or a Menu
its own light surface in Dark can recolour the text through `itemStyle` or
`titleStyle`, but its chevron stays white at 216 (about 1:1 on `#fafafa`) and its
highlighted row stays 0,89,209 (about 2.6:1 under `#202020`). Before this stage both
read in Dark. DARK-POLISH (below) closed this: the chevron follows an `itemStyle` colour,
and Menu and Picker take a `highlightColor`.

**Flip.** A live appearance change patches an open menu's panel, rows, titles, marks and
separators and the Picker's face, text and chevron in one batch of patches only (no
creates); a closed menu has no layer and sends nothing; a flip to the same appearance
sends nothing. As with Popover and Modal, these surfaces change when JS commits, while
the window fill and unset inks change natively.

**Tests.**

- `menu.test.ts`: the default menu in Light, `null` and Dark (panel, border, title,
  mark, disabled title, highlights, separator); a live flip Light → Dark → Light on an
  open menu (patches only) and on a closed one (nothing sent); app colours over the Dark
  menu.
- `picker.test.ts`: the trigger, chevrons, placeholder, focus border and open list in
  Light, `null` and Dark; live flips of the closed and the open Picker both ways, and a
  repeated flip that sends nothing; app colours over the Dark Picker.
- `examples/gallery/src/text-ink.test.tsx`: presses the gallery's colour Picker and View
  menu in both appearances, then checks the panels (255 Light, 66 Dark), that every
  chevron in the gallery reads at least 3:1 on its face, that each menu row's ink reads
  at least 3:1 on its highlight fill, that the opened layers add no Dark text miss
  beyond Light's, and the Dark Picker face (57 on the card).
- Mutations, run and restored: the base `menu.ts` and `picker.ts` fail the four Dark
  and flip package tests and the gallery layer test; reading the scheme only once
  (a frozen first value) fails both flip tests; a pale Dark highlight fails the
  highlight audit (8 rows); a black Dark chevron fails the chevron audit (8 chevrons).
  The app-colour tests pass on the base, which already let app colours win; moving the
  Dark styles after the app's styles fails both of them.

**Bundles.** No ceiling moved: environment facades 1,057, DatePicker 906/4,198/3,510/
4,375, ComboBox 2,062 (was 2,093), Table 2,022, Stepper 138, Sheet 226, SearchField 564,
Toolbar 514, window hooks 948, locale 219; Counter and the forced Alert bundle are
unchanged. The full public barrel grew from 93,853 to 94,026 B. No ceiling covers Menu or
Picker alone; a minified production bundle that renders only a Menu grew from 61,276 to
61,759 B (+483) and one that renders only a Picker from 63,005 to 63,570 B (+565),
because the appearance store becomes reachable from them, as it already is from Modal,
Popover and ComboBox.

**UNPROBED, for the next on-screen check:**

1. A real NSMenu panel in Dark (fill, rim, separators) against Tansy's 66 panel, white at
   25 rim and separators, over the window and over the 40 card; whether the menu
   material's on-screen fill is near 66.
2. NSMenu's Dark highlight: `selectedContentBackgroundColor` (0,89,209) or the accent
   (0,122,255), and its text (opaque white versus Tansy's label ink at 216).
3. The Dark Picker against an NSPopUpButton beside it: face 47 on 30, text and chevrons
   223, and whether Tansy's white-at-25 rim reads heavier than AppKit's edge.
4. A Light ↔ Dark flip in System Settings with a menu open, then with the Picker
   focused: one repaint, no stale white panel or black chevron.
5. The gallery's Picker and Menu cards in Dark, including disabled rows and the Picker
   placeholder (white at 140).

## Dark fills and inks, second pass (DARK-POLISH)

JS only: no native, wire or protocol change and no version bump. It covers the Popover's
Dark panel, the SearchField's bezel and text ink, the gallery's unprobed Dark picks, and
the Picker and Menu hooks an app needs on its own light surface.

**Probe.** `/tmp/tansy-darkpolish/probe/` holds `probe.swift`, `vibrant.swift`,
`panel.swift` and `alert.swift`, with output in `run.txt`, `vibrant.txt` and
`panel.txt`. The probes run on macOS 26 with activation policy `.prohibited`; no window
is ever ordered on screen. Each control is drawn with `cacheDisplay` into a device-RGB
bitmap at 2×, over a parent view that fills a chosen backdrop (0, 30, 40 or 255, or none
for raw alpha), so AppKit composites its own pixels. Backdrops read back exactly. A
first run into a calibrated-RGB bitmap read 30 as 23 and was discarded. Translucent
parts differ by a few levels between colour paths: NSBox reads 37 on 30 here and 40 on
DARK-TEXT-3's path. The canonical numbers below are raw alpha plus arithmetic, checked
against on-screen points where they exist. Alphas are unpremultiplied.

| Part                                       | Light                            | Dark                                   |
| ------------------------------------------ | -------------------------------- | -------------------------------------- |
| NSTextField / NSComboBox fill              | opaque 255 on every backdrop     | opaque 30 on every backdrop            |
| Their bezel line                           | black at 23/255: 232 on 255      | grey 127 at 22/255: 39 on 30, 47 on 40 |
| NSSearchField fill                         | opaque 255                       | opaque 30                              |
| NSSearchField line                         | black at 23/255, as above        | white at 22/255: 49 on its 30 fill     |
| Field inside `.popover`                    | 255 on a 241 panel, line 219     | 30 on a 36 panel, line 44              |
| `.popover`, within window                  | 241 over 255                     | 27 over 0, 36 over 30, 40 over 40      |
| `.popover`, behind window                  | 199 on any backdrop (a fallback) | 75 on any backdrop (a fallback)        |
| NSPanel frame (titled, utility, doc-modal) | 255                              | 30                                     |
| NSAlert                                    | not measurable                   | not measurable                         |

- **Lines.** The line sits 1 pt outside the control's frame, over what is behind the
  control.
- **Vibrant appearances.** The field under `vibrantDark` or `vibrantLight` draws the same
  pixels as under `darkAqua` or `aqua`.
- **NSAlert.** On macOS 26 the alert is an `NSGlassView` hosting SwiftUI. Offscreen it
  draws nothing (255 everywhere in both appearances), so it is UNPROBED.

**Calibration.** In Dark the offscreen field line (39) matches CUA-3's on-screen date
and ComboBox bezel (39–40). In Light it does not: offscreen 232, on screen 243 (CUA-3,
CUA-4). JSP-1's "AppKit 215 / 50" for the SearchField is this same line over its
probe's 237 and 31 canvases. NSPopover's on-screen 20 (CUA-6) was read with black
around the panel, so 20 is its value over black. The offscreen material gives 27 over
black, about 8 levels high, so the offscreen number at 30 is not calibrated.

**Popover (item 4, C6-3).** The Dark panel is `#242424` (36), the offscreen `.popover`
material over the Dark window colour. That 36 comes from the within-window blend, the
only mode that composites offscreen; NSPopover itself blends behind its window, and that
mode draws a backdrop-independent fallback (75) offscreen. So 36 is a proxy. It is not 20, which is the over-black value. Light
stays `#ffffff`: an offscreen fallback fill (241) is not proof against it. Border, radius
and padding are unchanged, and an app `backgroundColor` still wins in both appearances.

**Field in a popover (item 1, C7-3).** NSTextField keeps an opaque 30 bezel fill inside
the material, so the field fill does not change. The gallery's `#1e1e1e` field already
equals AppKit's. C7-3 is resolved by the panel value alone: the 30 field now sits on the
36 panel, a small step (about 1.06:1) like AppKit's 30 on its material; whether it reads
on screen is UNPROBED.

**SearchField (item 2).**

- **Text.** The input no longer sets a colour (it was `#1d1d1f` / `#f5f5f7`). The value
  and placeholder take the native label and placeholder inks: Light value 39 on white
  (was 29), Light placeholder 128, Dark value 221, Dark placeholder 154 on 30.
  `inputStyle.color` still wins.
- **Bezel.** It is `#f3f3f3` / `#ffffff` in Light (was `#c6c6c8` / `#ffffff`) and
  `#313131` / `#1e1e1e` in Dark (was `#555558` / `#303033`).
  - The Light line takes ComboBox's on-screen 243, because AppKit draws the same line
    on all three text controls. The offscreen 232 is recorded, and the SearchField's
    own on-screen line is UNPROBED.
  - The Dark line is the offscreen 49.
- The magnifier and cancel inks are unchanged.

**ComboBox.** Its Light 243 / 255 and Dark 40 / 30 are within 3 levels of AppKit (on
screen and offscreen), so it is unchanged.

**Gallery (item 3).**

| Pick               | Was       | Now                    | Why                                                          |
| ------------------ | --------- | ---------------------- | ------------------------------------------------------------ |
| Field fill         | `#1e1e1e` | `#1e1e1e` (unchanged)  | NSTextField's opaque Dark bezel fill                         |
| Field border       | `#4a4740` | `#2f2f2f` (47)         | NSTextField's line on the 40 card                            |
| Dialog panel       | `#2b2b2b` | `#1e1e1e` (30)         | NSPanel's frame drawn offscreen; NSAlert UNPROBED            |
| Stepper field fill | none      | `#1e1e1e` in Dark only | the field fill, so the 47 line does not outline an empty box |

- **Field border.** Tansy draws the border over the field's own fill, so one opaque value
  cannot also give AppKit's 39 on a 30 panel or 44 on the popover. The border takes the
  on-card value.
- **Dialogs in Dark.** A field in a dialog sits on a panel of its own fill, as an
  NSTextField does on an NSPanel. Only the line separates them.

**Picker and Menu on app surfaces (item 5).**

- **Chevron.** The Picker's chevrons take the colour that `itemStyle` resolves to,
  through `normalizeStyle`, so nested arrays and registered sheets resolve as the Text
  does. `style` is a `ViewStyle` with no colour, so `itemStyle` is the only source. The
  chevron keeps the app's ink while the placeholder grey shows. Without an `itemStyle`
  colour the chevrons are unchanged.
  - This applies in Light too: an app that set an `itemStyle` colour in Light now gets
    chevrons in that colour, where they were black before.
- **`highlightColor` on Menu and Picker.** It replaces the focused-item fill in both
  appearances. It is needed for legibility: `#202020` on `#0059d1` is about 2.6:1, and
  the highlight is the row's `focusStyle`, which no item style reaches.
  - It is registered once per colour (`useMemo`, `StyleSheet.create`), so a 250-row list
    normalises it once.
  - Without the prop the rows use the same registered highlight style objects as
    before, so every golden is byte-identical.
  - An invalid colour fails the render before any batch, as a style colour does.

**Tests**, each failing on the base file. The mutations were run, then restored from a
backup, and `cmp` was clean.

- `search-field.test.ts`:
  - no input colour, and the bezel line and fill per appearance (`light`, `dark`,
    `null`);
  - app colours win;
  - base: 3 fail.
- `popover.test.ts`: the Dark panel is 36. Base: 1 fails.
- `picker.test.ts`:
  - chevrons follow `itemStyle` (nested arrays, `false`, placeholder state, no colour);
  - the app chevron survives a flip and patches on a change;
  - `highlightColor` reaches the open list;
  - app colours win;
  - base: 7 fail.
- `menu.test.ts`: `highlightColor` replaces the highlight in Light and Dark, patches the
  open menu, resets, survives a flip, and rejects `blue`. Base menu: 5 fail (3 menu,
  2 Picker).
- `examples/gallery/src/text-ink.test.tsx`, new test:
  - opens card 31's popover and card 18's menu dialog by native presses;
  - asserts the popover 255 / 36, the dialog 255 / 30, the field 255,253,248 / 30 and
    the border 201,194,178 / 47;
  - asserts the Dark field fill differs from its panel, every Dark field with the 47
    border paints 30 inside it, and card 35's SearchField bezel is 255 / 243 in Light
    and 30 / 49 in Dark;
  - runs the 3:1 audit over the open layers, where Dark adds no miss.
  - Mutations: Popover base, SearchField base, dialog `#2b2b2b`, border `#4a4740` and
    the stepper field without its Dark fill each fail it.
- Light byte-diff of the gallery mount, base vs now (plain and with the popover, dialog
  and Picker opened): 15,526 and 15,612 ops each, 2 differences each, both the
  SearchField's: its bezel `border_color` 198 → 243 and the input's removed `color`.

**Bundles** (gzip level 9, base acb0a912 → now). No ceiling moved.

| Measurement                              | Base                      | Now                       |
| ---------------------------------------- | ------------------------- | ------------------------- |
| SearchField added (ceiling 610)          | 561                       | 558                       |
| Public barrel                            | 94,133                    | 94,205                    |
| Menu-only / Picker-only                  | 61,852 / 63,678           | 61,895 / 63,737           |
| ComboBox / Table / Sheet / Stepper added | 2,060 / 2,005 / 214 / 135 | 2,052 / 2,007 / 213 / 132 |
| Toolbar / window hooks / locale added    | 489 / 921 / 224           | 527 / 931 / 204           |

Environment facades (1,079), DatePicker (906 / 4,236 / 3,530 / 4,397), Counter (60,473)
and the forced Alert bundle (60,791) are unchanged. Menu-only and Picker-only bundles
come from PICKER-DARK's `measure.mjs`.

**UNPROBED, for the next on-screen check:**

- the Dark Popover (36) beside a real NSPopover over the window, and whether its 30
  field reads on the 36 panel;
- the SearchField's own Light line (243 expected) and Dark line (49);
- NSAlert's glass panel against the gallery's 30 dialogs;
- the 47 field border on the 40 card against an NSTextField on an NSBox.

**Not changed, outside these paths:**

- Sheet's Dark panel is `#2b2b2b` (43). The offscreen `.sheet` material over the 30
  window reads 30.
- The gallery's `DARK_CARD` 40 is 3 levels above this probe's 37 (path difference).
- `docs/protocol.md` lines ~3343–3349 still say Popover's Dark panel is `#1e1e1e`.
- Popover's Dark border is still `#c6c6c8`.

## Toolbar inactive dimming (TL-5, protocol v53)

AppKit dims toolbar content and the title when a window is not key; Tansy greyed only
the traffic lights. Protocol v53 adds `inactive_style` (docs/protocol.md "Version 53"),
a declared-once overlay that native applies while the window is not key, and
`ToolbarItem` uses it.

**Measurement.** One process, its own windows only: an `NSWindow` with a unified
`NSToolbar` (title "Measure", a bordered title item, an unbordered symbol item, a label
view item, a disabled bordered item and a bordered symbol item), captured with
`screencapture -l` of that window's number at 2x. States: key; another window of the
same app key; and the app inactive (a second process of the same binary took
activation, which the first yielded). Darkest ink per region (Light) or brightest
(Dark), 8-bit grey, bar background 255 Light and 30 Dark:

| Region              | Light key | Light not key | Dark key | Dark not key |
| ------------------- | --------- | ------------- | -------- | ------------ |
| Title               | 76        | 183           | 233      | 86           |
| Bordered item text  | 75        | 178           | 232      | 110          |
| Label view item     | 76        | 183           | 232      | 96           |
| Disabled item text  | 174       | 218           | 96       | 66           |
| Bordered symbol     | 74        | 177           | 232      | 111          |
| Unbordered symbol   | 125       | 127           | 155      | 155          |
| Bordered bezel face | 249       | 242           | 26       | 45           |

- Another key window of the app and an inactive app gave byte-identical inks in both
  schemes, so the signal is "window not key", GPUI's `is_window_active`.
- Contrast against the bar falls to about 0.40 to 0.43 of the key value in Light
  (item 0.43, title and label 0.40) and 0.28 to 0.40 in Dark (title 0.28, label 0.33,
  item 0.40). It is not one alpha, so text declares a colour per scheme, not an opacity.
- The unbordered symbol did not change; the bordered symbol dimmed like text. The bar
  background did not change.

**What `ToolbarItem` declares.** Its label Text: `inactiveStyle.color` `#b2b2b2` (178)
in Light, `#6e6e6e` (110) in Dark, AppKit's item ink. Its icon Image: opacity 0.4, the
bordered symbol's ratio (0.43 Light, 0.40 Dark); a bitmap cannot be recoloured, and
`ToolbarItem` is a button, so it follows the bordered item, not the unbordered one. A
disabled item keeps its 0.5 opacity, which composes to 216.5 Light and 70 Dark against
AppKit's 218 and 66 (within 2 and 4 levels). The item box and the bar declare nothing:
the selected background's inactive face was not measured, and the bezel change (249 →
242, 26 → 45) belongs to AppKit's glass bezel, which Tansy's items do not draw. The
toolbar title is app-owned Text; an app dims it with `inactiveStyle: { color: dark ?
"#565656" : "#b7b7b7" }` (AppKit's 86 and 183).

**Native.** The renderer keeps an index of the nodes whose props declare the overlay,
updated at commit from the shared change bit (core reports it for created nodes that
declare one, so no other created node's props are read) and from destruction. The
activation path that already restyled the focus target now restyles exactly the indexed
nodes and settles once; a window with no declarations returns before any per-node work
(`a_window_that_declares_nothing_restyles_nothing_on_activation` counts 0 restyles, and
1 per change with one declaring node). Nothing runs per frame. Because nothing is
committed, the overlay follows activation while JS is blocked.

**Costs.** Gzip level 9, public entry:

| Path                | Base (v52) | TL-5     | Ceiling          |
| ------------------- | ---------- | -------- | ---------------- |
| DatePicker field    | 906 B      | 930 B    | 906 B → 930 B    |
| DatePicker overlay  | 4,238 B    | 4,208 B  | unchanged        |
| DateCalendar        | 3,530 B    | 3,503 B  | unchanged        |
| Both                | 4,397 B    | 4,374 B  | unchanged        |
| Environment facades | 1,077 B    | 1,064 B  | unchanged        |
| Toolbar             | 484 B      | 516 B    | 600 B, unchanged |
| Minimal app (parts) | 60,087 B   | 60,211 B | none             |

The shared plumbing (normalizing, diffing and emitting `inactiveStyle`) adds about
124 B to every app. The toolbar's delta goes from 484 B to 516 B: its two `inactiveStyle`
declarations, measured against the larger shared emitter. The field's ceiling moves because it is measured against that
minimal app; with the base emitter and shadow tree swapped back in it measures 906 B.
`selectedOverlay` and `inactiveOverlay` share one kind-checked helper, which saves about
150 B raw. The four "unused leaves 0 B" checks (Toolbar, Table, Sheet, SearchField)
compare minified bundles byte for byte, and esbuild's frequency-based renaming (which
counts all parsed source text, TypeScript types and tree-shaken code included) swapped
`r` and `s` until the two overlay wrappers became arrow constants; the bundles do not
differ in length either way.

## Paint-loop regression PF-3

CARET-1b (92a6df64) made focus frames and held-Stepper frames about 5% slower and quiet
sibling frames about 4% slower. PF-3 recovers CARET-1b's share and changes no behaviour.

**Cause: one spawned task regrouped the codegen units.** `paint::drain`'s source and its
callee set are the same before and after CARET-1b. One-change release builds on fb47f257
(16 codegen units) found the trigger:

| Build                                                       | `drain` reloads |
| ----------------------------------------------------------- | --------------- |
| fb47f257 (and v0)                                           | 151             |
| + the two `objc2-foundation` features                       | 151             |
| + `input_caret.rs` (blink settings in `Blink`)              | 151             |
| + `non_blinking.rs` and its `mod` line                      | 151             |
| + `selection_colors.rs` (md5-identical to 92a6df64's build) | 178             |
| main without the spawned caret task (screen only)           | 151             |

The count is `ldr`/`ldur` from `[sp]` in the disassembly; the frame stays 0x430 bytes.
The build with all of CARET-1b except `selection_colors.rs` timed at b2's speed (focus
1.005 × v0), so the whole regression comes with that file, and within it with the task
`install_selection_colors` spawns. That task runs only at install and on a non-blinking
notification, never in a measured frame. With it spawned inline, `drain` sits in a
different codegen unit (511 functions instead of 473, read from the rlib's objects).
None of the functions that differ between the two units is one `drain` calls, and the
allocator spills more of the per-node loop. The exact LLVM mechanism was not identified.

**Fix.** The task is spawned from `selection_colors::caret_changes::watch`, a nested
module with the same body. `drain` is then instruction-identical to v0's (constant-pool
labels aside), and `emit` to the fast build without `selection_colors.rs`. A plain free
function in the same module (178 kept) and `#[inline(never)]` on it did not help.
Applied to 92a6df64 itself, the same change measures b2's speed: focus 0.988–1.003,
held over siblings 0.995–0.998 × v0 (12 rounds).

**TL-5 residue.** On main (8ceb5dfa) the same fix leaves 1.2–2.0% on focus and
2.2–3.1% on held rows (12 rounds). The fixed main's `drain` and `emit` are identical to
the fast builds. TL-5's activation restyle and declaration index run only on activation
and at commit. It also adds an 8-byte `inactive_style` overlay to every node's props and
one more check to overlay resolution. The remainder was not attributed further. That
TL-5 measured level with CARET-1b is consistent with both sharing the slow draw.

Release A/B (M4 Pro, medians, ratio to v0 = 7d933a18; main = 8ceb5dfa). Focus and held
rows come from 12 interleaved rounds, the siblings rows from a 4-round run of all modes:

| Row                                  | v0 ms  | main  | PF-3  |
| ------------------------------------ | ------ | ----- | ----- |
| focus 20000 `tab_frame`              | 0.3175 | 1.061 | 1.020 |
| focus 20000 `focus_visible_frame`    | 0.3180 | 1.060 | 1.019 |
| focus 5000 `tab_frame`               | 0.0830 | 1.060 | 1.012 |
| focus 5000 `focus_visible_frame`     | 0.0830 | 1.048 | 1.012 |
| held over siblings 5000 `held_quiet` | 0.0581 | 1.059 | 1.031 |
| held over siblings 5000 `tick`       | 0.0616 | 1.050 | 1.022 |
| siblings 20000 `no_change_frame`     | 0.2275 | 1.040 | 1.004 |
| siblings 20000 `paint_only_update`   | 0.2390 | 1.040 | 1.015 |
| siblings 5000 `no_change_frame`      | 0.0580 | 1.052 | 1.017 |
| siblings 5000 `paint_only_update`    | 0.0600 | 1.050 | 1.017 |
| `views_1000` quiet                   | 0.0478 | 1.018 | 1.009 |

In the 4-round run, 9 of 179 rows across the default, `--stepper-only`, `--list-only`,
`--list-scroll-only`, `--multiline-only` and `--focus-only` modes are more than 2%
above main:

- Six are default-mode list and `scroll_list` rows whose rounds spread 10–20% in every
  binary. Their `--list-only` twins are within 1.5% of main.
- Three print in 1 µs steps.

Like PF-2, this restores a draw; it is not a structural guarantee. The next change that
adds code anywhere in the crate can regroup the units again, and the `drain` reload
count is the cheap check.
