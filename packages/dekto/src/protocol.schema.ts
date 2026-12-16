import { z } from "zod";
import type {
  MenuBar,
  MenuItem,
  MenuModifier,
  StatusItemDeclaration,
  StatusMenuEntry,
} from "./protocol.js";
/** Every wire change requires a matching native version. */
import {
  MAX_ACCESSIBILITY_TEXT_BYTES,
  MAX_ASPECT_RATIO,
  MAX_BATCH_LIST_METADATA_ENTRIES,
  MAX_DROP_BYTES,
  MAX_DROP_FILES,
  MAX_DROP_NAME_BYTES,
  MAX_DROP_PATH_BYTES,
  MAX_FONT_FAMILIES,
  MAX_FONT_FAMILY_BYTES,
  MAX_IMAGE_DATA_BYTES,
  MAX_IMAGE_PATH_BYTES,
  MAX_KEY_BYTES,
  MAX_LIST_COUNT,
  MAX_LIST_METADATA_ENTRIES,
  MAX_LIST_RUNS,
  MAX_LIST_SPLICES,
  MAX_MENU_DEPTH,
  MAX_MENU_ITEMS,
  MAX_MENU_LABEL_BYTES,
  MAX_MENU_SHORTCUTS,
  MAX_MENUS,
  MAX_MULTILINE_LINES,
  MAX_NUMBER_OF_LINES,
  MAX_REQUEST_ROWS,
  MAX_SCROLL_OFFSET,
  MAX_SELECTION_RANGES,
  MAX_SHADOW_BLUR,
  MAX_SHADOW_OFFSET,
  MAX_SLIDER_NUMBER,
  MAX_SPLIT_PANES,
  MAX_SPLIT_THICKNESS,
  MAX_STATUS_ICON_PATH_BYTES,
  MAX_STATUS_ITEMS,
  MAX_STATUS_MENU_ITEMS,
  MAX_STATUS_SYMBOL_BYTES,
  MAX_STATUS_TEXT_BYTES,
  MAX_STATUS_TITLE_BYTES,
  MAX_TABLE_COLUMN,
  MAX_TEXT_BYTES,
  MAX_TOOLBAR_OVERFLOW_ITEMS,
  MAX_TOTAL_MENU_LABEL_BYTES,
  MAX_TOTAL_STATUS_LABEL_BYTES,
  MAX_TRANSITION_DURATION_MS,
  MAX_TRANSPARENT_TITLEBAR,
  MAX_WINDOW_TITLE_BYTES,
  MIN_ASPECT_RATIO,
  MIN_TRANSPARENT_TITLEBAR,
  PROTOCOL_VERSION,
} from "./protocol.js";
import { MAX_LAYOUT_POINTS } from "./style.js";
import {
  isLocaleText,
  localePatternError,
  localeWireBytes,
} from "./validate-locale.js";

export { PROTOCOL_VERSION };
export const id = z.number().int().min(0).max(Number.MAX_SAFE_INTEGER);
/** A UTF-16 code-unit offset; scalar-boundary checks need the text it indexes. */
const utf16Offset = z.number().int().min(0).max(Number.MAX_SAFE_INTEGER);
export const nonnegative = z.number().min(0).max(MAX_LAYOUT_POINTS);
export const finite = z.number().min(-MAX_LAYOUT_POINTS).max(MAX_LAYOUT_POINTS);
const channel = z.int().min(0).max(255);
export const color = z.tuple([channel, channel, channel, channel]);
export const systemColor = z.enum([
  "label",
  "secondary_label",
  "tertiary_label",
  "placeholder",
  "link",
  "separator",
  "window_background",
  "control_background",
  "text_background",
  "fill",
  "accent",
  "accent_pressed",
  "selection",
  "selected_label",
  "destructive",
  "destructive_pressed",
  "focus_ring",
]);
export const colorValue = z.union([
  color,
  systemColor,
  z.tuple([
    channel,
    channel,
    channel,
    channel,
    channel,
    channel,
    channel,
    channel,
  ]),
]);
const edges = (n: z.ZodNumber) => z.tuple([n, n, n, n]);
const marginEdge = z.union([finite, z.literal("auto")]);
export const marginSchema = z.tuple([
  marginEdge,
  marginEdge,
  marginEdge,
  marginEdge,
]);
export const direction = z.enum(["row", "column"]);
export const justify = z.enum([
  "start",
  "center",
  "end",
  "space_between",
  "space_around",
  "space_evenly",
]);
export const align = z.enum(["start", "center", "end", "stretch"]);
export const flexWrap = z.enum(["no_wrap", "wrap"]);
export const alignContent = z.enum([
  "start",
  "center",
  "end",
  "stretch",
  "space_between",
  "space_around",
  "space_evenly",
]);
export const alignSelf = z.enum(["auto", "start", "center", "end", "stretch"]);
export const textAlign = z.enum(["start", "center", "end"]);
export const fontWeight = z.enum(["normal", "medium", "semibold", "bold"]);
export const genericFontFamily = z.enum(["system", "monospace"]);
/**
 * A declared font family name: an ASCII letter, then ASCII letters, digits, `-` or `_`, at
 * most `MAX_FONT_FAMILY_BYTES` in all, and never `system` or `monospace` in any case.
 */
export const fontFamilyName = z
  .string()
  .regex(new RegExp(`^[A-Za-z][A-Za-z0-9_-]{0,${MAX_FONT_FAMILY_BYTES - 1}}$`))
  .refine((name) => {
    const lower = name.toLowerCase();
    return lower !== "system" && lower !== "monospace";
  });
/**
 * A generic family or a declared family's name, by the name grammar only: whether the
 * session declares the name is a decode check, against `Startup.fonts`.
 */
export const fontFamily = z.union([genericFontFamily, fontFamilyName]);
export const fontStyle = z.enum(["normal", "italic"]);
export const fontNumericSpacing = z.enum(["proportional", "tabular"]);
export const borderStyle = z.enum(["solid", "dashed"]);
export const textDecorationLine = z.enum([
  "none",
  "underline",
  "line_through",
  "underline_line_through",
]);
export const overflow = z.enum(["visible", "hidden"]);
export const scroll = z.enum(["none", "vertical", "horizontal", "both"]);
const listIndex = z.int().min(0).max(0xffffffff);
export const rowMetadata = z
  .array(
    z.union([
      z.strictObject({
        index: z
          .int()
          .min(0)
          .max(MAX_LIST_COUNT - 1),
        kind: z.literal("item"),
        sticky: z.literal(true),
      }),
      z
        .strictObject({
          index: z
            .int()
            .min(0)
            .max(MAX_LIST_COUNT - 1),
          kind: z.literal("header"),
          sticky: z.literal(true).optional(),
        })
        .refine((value) => !("sticky" in value) || value.sticky === true),
      z.strictObject({
        index: z
          .int()
          .min(0)
          .max(MAX_LIST_COUNT - 1),
        kind: z.literal("decoration"),
      }),
    ]),
  )
  .max(MAX_LIST_METADATA_ENTRIES)
  .refine((entries) =>
    entries.every(
      (entry, index) =>
        index === 0 || (entries[index - 1]?.index ?? Infinity) < entry.index,
    ),
  );
export const selectionConfig = z
  .strictObject({
    mode: z.enum(["single", "multiple"]),
    allow_empty: z.boolean().optional(),
    highlight: z.enum(["native", "none"]).optional(),
  })
  .refine((value) =>
    Object.values(value).every((field) => field !== undefined),
  );
const selectionIndex = z
  .number()
  .int()
  .min(0)
  .max(MAX_LIST_COUNT - 1);
export const selectionRanges = z
  .array(
    z.strictObject({
      start: z.number().int().min(0).max(0xffff_ffff),
      count: z.number().int().min(1).max(0xffff_ffff),
    }),
  )
  .max(MAX_SELECTION_RANGES)
  .refine((ranges) =>
    ranges.every((range, index) => {
      const previous = ranges[index - 1];
      return (
        previous === undefined || range.start > previous.start + previous.count
      );
    }),
  );
export const list = z.union([
  z
    .strictObject({
      axis: z.enum(["vertical", "horizontal"]),
      item_extent: z.number().gt(0).max(MAX_LAYOUT_POINTS),
      overscan: nonnegative.optional(),
      windowed: z.literal(true).optional(),
      reorder: z.literal(true).optional(),
      selection: selectionConfig.optional(),
      outline: z.literal(true).optional(),
      row_metadata: rowMetadata.optional(),
      stick_to_end: z.boolean().optional(),
    })
    .refine(
      (value) =>
        (!("overscan" in value) || value.overscan !== undefined) &&
        (!("windowed" in value) || value.windowed !== undefined) &&
        (!("reorder" in value) || value.reorder !== undefined) &&
        (!("outline" in value) || value.outline !== undefined) &&
        (!("selection" in value) || value.selection !== undefined) &&
        (!("row_metadata" in value) || value.row_metadata !== undefined) &&
        (!("stick_to_end" in value) || value.stick_to_end !== undefined),
    ),
  z
    .strictObject({
      axis: z.enum(["vertical", "horizontal"]),
      estimated_item_extent: z.number().gt(0).max(MAX_LAYOUT_POINTS),
      overscan: nonnegative.optional(),
      windowed: z.literal(true).optional(),
      reorder: z.literal(true).optional(),
      selection: selectionConfig.optional(),
      outline: z.literal(true).optional(),
      row_metadata: rowMetadata.optional(),
      stick_to_end: z.boolean().optional(),
    })
    .refine(
      (value) =>
        (!("overscan" in value) || value.overscan !== undefined) &&
        (!("windowed" in value) || value.windowed !== undefined) &&
        (!("reorder" in value) || value.reorder !== undefined) &&
        (!("outline" in value) || value.outline !== undefined) &&
        (!("selection" in value) || value.selection !== undefined) &&
        (!("row_metadata" in value) || value.row_metadata !== undefined) &&
        (!("stick_to_end" in value) || value.stick_to_end !== undefined),
    ),
]);
export const cursor = z.enum(["default", "pointer", "text"]);
export const layerAnimation = z.enum(["none", "fade", "slide"]);
/** Exactly one variant key; null, `{}`, unknown and extra keys all fail. */
export const layer = z.union([
  z.strictObject({
    sheet: z
      .strictObject({ open: z.boolean().optional() })
      .refine((value) => !("open" in value) || value.open !== undefined),
  }),
  z.strictObject({
    modal: z
      .strictObject({ animation: layerAnimation, open: z.boolean() })
      .partial()
      .refine((value) => Object.values(value).every((v) => v !== undefined)),
  }),
  z.strictObject({
    popover: z
      .strictObject({
        anchor: z.union([
          z.strictObject({ node: id }),
          z.strictObject({ point: z.tuple([finite, finite]) }),
        ]),
        side: z.enum(["top", "bottom", "left", "right"]).optional(),
        align: z.enum(["start", "center", "end"]).optional(),
        offset: nonnegative.optional(),
        match_width: z.boolean().optional(),
        navigation: z.enum(["menu", "tab", "none"]).optional(),
        initial_focus: z.enum(["first", "checked"]).optional(),
      })
      .refine((value) =>
        Object.values(value).every((entry) => entry !== undefined),
      ),
  }),
]);
export const accessibilityRole = z.enum([
  "none",
  "button",
  "link",
  "text",
  "header",
  "image",
  "checkbox",
  "switch",
  "radio",
  "radiogroup",
  "tab",
  "tablist",
  "tabpanel",
  "list",
  "menu",
  "menuitem",
  "menuitemcheckbox",
  "menuitemradio",
  "toolbar",
  "alert",
  "searchbox",
  "textbox",
  "dialog",
  "alertdialog",
  "combobox",
  "progressbar",
  "grid",
]);
const accessibilityText = z
  .string()
  .refine(
    (value) =>
      value.length <= MAX_ACCESSIBILITY_TEXT_BYTES &&
      wellFormed(value) &&
      new TextEncoder().encode(value).length <= MAX_ACCESSIBILITY_TEXT_BYTES,
  );
export const accessibilityState = z
  .strictObject({
    disabled: z.boolean(),
    selected: z.boolean(),
    checked: z.union([z.boolean(), z.literal("mixed")]),
    expanded: z.boolean(),
    busy: z.boolean(),
  })
  .partial()
  .refine((value) => Object.values(value).every((v) => v !== undefined));
export const accessibilityValue = z
  .strictObject({
    text: accessibilityText,
    now: z.number().min(-Number.MAX_SAFE_INTEGER).max(Number.MAX_SAFE_INTEGER),
    min: z.number().min(-Number.MAX_SAFE_INTEGER).max(Number.MAX_SAFE_INTEGER),
    max: z.number().min(-Number.MAX_SAFE_INTEGER).max(Number.MAX_SAFE_INTEGER),
  })
  .partial()
  .refine((value) => Object.values(value).every((v) => v !== undefined))
  .refine(
    (value) =>
      (value.now === undefined &&
        value.min === undefined &&
        value.max === undefined) ||
      (value.now !== undefined &&
        value.min !== undefined &&
        value.max !== undefined &&
        value.min <= value.now &&
        value.now <= value.max),
  );
export const accessibility = z
  .strictObject({
    role: accessibilityRole,
    live: z.enum(["polite", "assertive"]),
    label: accessibilityText,
    hint: accessibilityText,
    tooltip: accessibilityText,
    value: accessibilityValue,
    hidden: z.boolean(),
    state: accessibilityState,
  })
  .partial()
  .refine((value) => Object.values(value).every((v) => v !== undefined));
export const length = z.union([
  z.literal("auto"),
  z.strictObject({ points: nonnegative }),
  z.strictObject({ percent: nonnegative }),
]);
export const signedLength = z.union([
  z.literal("auto"),
  z.strictObject({ points: finite }),
  z.strictObject({ percent: finite }),
]);
export const position = z.enum(["relative", "absolute"]);
const shadowOffset = z.number().min(-MAX_SHADOW_OFFSET).max(MAX_SHADOW_OFFSET);
export const shadow = z.strictObject({
  color,
  offset_x: shadowOffset,
  offset_y: shadowOffset,
  blur: z.number().min(0).max(MAX_SHADOW_BLUR),
});
export const styleSchema = z
  .strictObject({
    direction,
    justify,
    align,
    flex_wrap: flexWrap,
    align_content: alignContent,
    align_self: alignSelf,
    aspect_ratio: z.number().min(MIN_ASPECT_RATIO).max(MAX_ASPECT_RATIO),
    gap: nonnegative,
    row_gap: nonnegative,
    column_gap: nonnegative,
    padding: edges(nonnegative),
    margin: marginSchema,
    position,
    inset: z.tuple([signedLength, signedLength, signedLength, signedLength]),
    width: length,
    height: length,
    min_width: length,
    min_height: length,
    max_width: length,
    max_height: length,
    grow: nonnegative,
    shrink: nonnegative,
    basis: length,
    background: colorValue,
    border_width: z.union([nonnegative, edges(nonnegative)]),
    border_color: colorValue,
    border_radius: z.union([nonnegative, edges(nonnegative)]),
    border_style: borderStyle,
    opacity: nonnegative.max(1),
    transition_duration: z
      .number()
      .int()
      .min(0)
      .max(MAX_TRANSITION_DURATION_MS),
    transition_easing: z.enum(["linear", "ease_in", "ease_out", "ease_in_out"]),
    color: colorValue,
    font_size: nonnegative,
    font_weight: fontWeight,
    font_family: fontFamily,
    font_style: fontStyle,
    font_numeric_spacing: fontNumericSpacing,
    line_height: nonnegative,
    text_align: textAlign,
    text_decoration_line: textDecorationLine,
    text_decoration_color: colorValue,
    overflow,
    cursor,
    shadow,
  })
  .partial()
  .refine((value) => Object.values(value).every((v) => v !== undefined));
/** A focus group's entry position (v52): any u32, as native decodes it. */
const focusEntry = z.number().int().min(0).max(4_294_967_295);
const focusGroupOptions = {
  wrap: z.boolean(),
  activation: z.enum(["manual", "automatic"]),
};
export const focusGroup = z
  .union([
    z
      .strictObject({
        orientation: z.enum(["horizontal", "vertical"]),
        ...focusGroupOptions,
      })
      .partial(),
    // A grid (v47) is two-dimensional; absent orientation defaults to `both`.
    z
      .strictObject({
        orientation: z.literal("both"),
        ...focusGroupOptions,
        columns: z.number().int().min(1).max(1024),
      })
      .partial(),
  ])
  .refine((value) =>
    Object.values(value).every((field) => field !== undefined),
  );
export const outlineRow = z
  .strictObject({
    level: z.number().int().min(1).max(4096),
    expandable: z.boolean(),
    expanded: z.boolean(),
  })
  .refine((row) => row.expandable || !row.expanded);
export const table = z
  .strictObject({ alternating: z.boolean() })
  .partial()
  .refine((value) =>
    Object.values(value).every((field) => field !== undefined),
  );
export const chevron = z.strictObject({
  direction: z.enum(["down", "up_down", "double_right", "search"]).optional(),
  color: colorValue,
  inactive_color: colorValue.optional(),
});
/** A toolbar role (v58): exactly one key, each body an object; only `item` has a field. */
export const toolbar = z.union([
  z.strictObject({ bar: z.strictObject({}) }),
  z.strictObject({
    item: z
      .strictObject({ priority: z.enum(["low", "standard", "high"]) })
      .partial()
      .refine(
        (value) => !("priority" in value) || value.priority !== undefined,
      ),
  }),
  z.strictObject({ space: z.strictObject({}) }),
  z.strictObject({ overflow: z.strictObject({}) }),
]);
export const tableCell = z.strictObject({
  column: z.number().int().min(0).max(MAX_TABLE_COLUMN),
});
export const split = z
  .strictObject({
    direction,
    thickness: z.number().min(0).max(MAX_SPLIT_THICKNESS),
    divider_color: colorValue,
    split_change: z.boolean(),
    drag: z.enum(["adjacent", "last"]),
    divider_inset: nonnegative,
  })
  .partial()
  .refine((value) =>
    Object.values(value).every((field) => field !== undefined),
  );
/** `max < min` is accepted here and rejected at apply with `split_range`. */
export const splitPane = z
  .strictObject({
    min: nonnegative,
    max: nonnegative,
    priority: z.number().int().min(1).max(999),
    collapsible: z.boolean(),
    default_size: nonnegative,
    default_collapsed: z.boolean(),
  })
  .partial()
  .refine((value) =>
    Object.values(value).every((field) => field !== undefined),
  );
/** A press focuses a `true` node; `"keyboard"` leaves the focus where it is (HUE-1). */
const focusable = z.union([z.boolean(), z.literal("keyboard")]);
export const props = z
  .strictObject({
    style: styleSchema,
    hover_style: styleSchema,
    focus_style: styleSchema,
    pressed_style: styleSchema,
    press: z.boolean(),
    context_menu: z.boolean(),
    focusable,
    hidden: z.boolean(),
    scroll,
    list,
    accessibility,
    layer,
    focus_group: focusGroup,
    window_drag: z.literal(true),
    focus_ring: z.literal(true),
    drop: z.strictObject({ files: z.literal(true) }),
    drop_style: styleSchema,
    selected_style: styleSchema,
    inactive_style: styleSchema,
    split,
    split_pane: splitPane,
    outline_row: outlineRow,
    table,
    table_cell: tableCell,
    chevron,
    focus_entry: focusEntry,
    toolbar,
    stick_to_end: z.boolean(),
    at_end_change: z.boolean(),
    default_action: z.boolean(),
    layout_change: z.boolean(),
  })
  .partial()
  .refine((value) => Object.values(value).every((v) => v !== undefined));
/**
 * Common props of the leaf kinds (TextInput, Image, ActivityIndicator, Slider): Text
 * props without `context_menu` or `selectable`; naming either fails decode.
 */
const leafProps = z
  .strictObject({
    style: styleSchema,
    hover_style: styleSchema,
    focus_style: styleSchema,
    pressed_style: styleSchema,
    press: z.boolean(),
    focusable,
    hidden: z.boolean(),
    accessibility,
  })
  .partial()
  .refine((value) => Object.values(value).every((v) => v !== undefined));
/** Text has no `scroll` key, so a Text that names one fails to decode. */
export const textProps = leafProps
  .safeExtend({
    context_menu: z.boolean().optional(),
    selectable: z.boolean().optional(),
    number_of_lines: z
      .number()
      .int()
      .min(1)
      .max(MAX_NUMBER_OF_LINES)
      .optional(),
    ellipsize_mode: z.enum(["tail", "middle", "head", "clip"]).optional(),
    selected_style: styleSchema.optional(),
    inactive_style: styleSchema.optional(),
    layout_change: z.boolean().optional(),
  })
  .refine((value) => Object.values(value).every((v) => v !== undefined));
const patch = <T extends z.ZodType>(value: T) =>
  z.union([
    z.literal("keep"),
    z.literal("reset"),
    z.strictObject({ set: value }),
  ]);
export const multiline = z
  .strictObject({
    enter: z.enum(["newline", "submit"]).optional(),
    min_lines: z.number().int().min(1).max(MAX_MULTILINE_LINES).optional(),
    max_lines: z.number().int().min(1).max(MAX_MULTILINE_LINES).optional(),
  })
  .refine(
    (value) =>
      Object.values(value).every((field) => field !== undefined) &&
      (value.max_lines === undefined ||
        (value.min_lines ?? 1) <= value.max_lines),
  );
export const combobox = z
  .strictObject({ list: id.optional(), button: id.optional() })
  .refine((value) =>
    Object.values(value).every((field) => field !== undefined),
  );

export const textInputProps = leafProps
  .safeExtend({
    default_value: z
      .string()
      .refine((value) => wellFormed(value))
      .optional(),
    placeholder: z
      .string()
      .refine((value) => wellFormed(value))
      .optional(),
    editable: z.boolean().optional(),
    secure: z.boolean().optional(),
    frame: z.boolean().optional(),
    max_length_utf16: z
      .number()
      .int()
      .min(0)
      .max(Number.MAX_SAFE_INTEGER)
      .optional(),
    value: z
      .string()
      .refine((value) => wellFormed(value))
      .optional(),
    change_text: z.boolean().optional(),
    submit: z.boolean().optional(),
    multiline: multiline.optional(),
    combobox: combobox.optional(),
    inactive_style: styleSchema.optional(),
    layout_change: z.boolean().optional(),
  })
  .refine((value) =>
    Object.values(value).every((field) => field !== undefined),
  );
const imageString = (limit: number) =>
  z
    .string()
    .refine(
      (value) =>
        value.length <= limit &&
        wellFormed(value) &&
        new TextEncoder().encode(value).length <= limit,
    );
export const imageSource = z.union([
  z.strictObject({ dropped: z.number().int().min(1).max(0xffff_ffff) }),
  z.strictObject({ bundle: imageString(MAX_IMAGE_PATH_BYTES) }),
  z.strictObject({ file: imageString(MAX_IMAGE_PATH_BYTES) }),
  z.strictObject({ data: imageString(MAX_IMAGE_DATA_BYTES) }),
]);
export const imageRequest = z.strictObject({ request: id, value: imageSource });
export const resizeMode = z.enum(["contain", "cover", "stretch", "center"]);
export const imageProps = leafProps
  .safeExtend({
    source: imageRequest,
    resize_mode: resizeMode.optional(),
    load_start: z.boolean().optional(),
    load: z.boolean().optional(),
    error: z.boolean().optional(),
    inactive_style: styleSchema.optional(),
    layout_change: z.boolean().optional(),
  })
  .refine((value) =>
    Object.values(value).every((field) => field !== undefined),
  );
export const activityIndicatorProps = leafProps
  .safeExtend({ animating: z.boolean().optional() })
  .refine((value) =>
    Object.values(value).every((field) => field !== undefined),
  );
/** Numeric slider inputs use the safe-integer magnitude bound, including fractions. */
export const sliderNumber = z
  .number()
  .min(-MAX_SLIDER_NUMBER)
  .max(MAX_SLIDER_NUMBER);
export const sliderProps = leafProps
  .safeExtend({
    default_value: sliderNumber.optional(),
    value: sliderNumber.optional(),
    min: sliderNumber.optional(),
    max: sliderNumber.optional(),
    step: sliderNumber.min(0).optional(),
    disabled: z.boolean().optional(),
    value_change: z.boolean().optional(),
    slide: z.boolean().optional(),
    track_color: colorValue.optional(),
    fill_color: colorValue.optional(),
    thumb_color: colorValue.optional(),
  })
  .refine((value) =>
    Object.values(value).every((field) => field !== undefined),
  );
const dateMode = z
  .strictObject({ arrows: z.boolean().optional() })
  .refine((value) =>
    Object.values(value).every((field) => field !== undefined),
  );
export const stepperProps = leafProps
  .omit({ press: true })
  .safeExtend({
    min: sliderNumber.optional(),
    max: sliderNumber.optional(),
    step: sliderNumber.positive().optional(),
    value: sliderNumber.optional(),
    default_value: sliderNumber.optional(),
    date: dateMode.optional(),
    wraps: z.boolean().optional(),
    autorepeat: z.boolean().optional(),
    disabled: z.boolean().optional(),
    value_change: z.boolean().optional(),
  })
  .refine((value) =>
    Object.values(value).every((field) => field !== undefined),
  );
export const propsPatch = z
  .strictObject({
    date: patch(dateMode),
    wraps: patch(z.boolean()),
    autorepeat: patch(z.boolean()),
    min: patch(sliderNumber),
    max: patch(sliderNumber),
    step: patch(sliderNumber.min(0)),
    disabled: patch(z.boolean()),
    value_change: patch(z.boolean()),
    slide: patch(z.boolean()),
    track_color: patch(colorValue),
    fill_color: patch(colorValue),
    thumb_color: patch(colorValue),

    animating: patch(z.boolean()),
    source: patch(imageRequest),
    resize_mode: patch(resizeMode),
    load_start: patch(z.boolean()),
    load: patch(z.boolean()),
    error: patch(z.boolean()),
    default_value: patch(
      z.union([z.string().refine((value) => wellFormed(value)), sliderNumber]),
    ),
    placeholder: patch(z.string().refine((value) => wellFormed(value))),
    editable: patch(z.boolean()),
    secure: patch(z.boolean()),
    frame: patch(z.boolean()),
    max_length_utf16: patch(
      z.number().int().min(0).max(Number.MAX_SAFE_INTEGER),
    ),
    value: patch(
      z.union([z.string().refine((value) => wellFormed(value)), sliderNumber]),
    ),
    change_text: patch(z.boolean()),
    submit: patch(z.boolean()),
    multiline: patch(multiline),
    combobox: patch(combobox),
    style: patch(styleSchema),
    hover_style: patch(styleSchema),
    focus_style: patch(styleSchema),
    pressed_style: patch(styleSchema),
    press: patch(z.boolean()),
    context_menu: patch(z.boolean()),
    selectable: patch(z.boolean()),
    number_of_lines: patch(z.number().int().min(1).max(MAX_NUMBER_OF_LINES)),
    ellipsize_mode: patch(z.enum(["tail", "middle", "head", "clip"])),
    focusable: patch(focusable),
    hidden: patch(z.boolean()),
    scroll: patch(scroll),
    list: patch(list),
    accessibility: patch(accessibility),
    layer: patch(layer),
    focus_group: patch(focusGroup),
    window_drag: patch(z.literal(true)),
    focus_ring: patch(z.literal(true)),
    drop: patch(z.strictObject({ files: z.literal(true) })),
    drop_style: patch(styleSchema),
    selected_style: patch(styleSchema),
    inactive_style: patch(styleSchema),
    split: patch(split),
    split_pane: patch(splitPane),
    outline_row: patch(outlineRow),
    table: patch(table),
    table_cell: patch(tableCell),
    chevron: patch(chevron),
    focus_entry: patch(focusEntry),
    toolbar: patch(toolbar),
    stick_to_end: patch(z.boolean()),
    at_end_change: patch(z.boolean()),
    default_action: patch(z.boolean()),
    layout_change: patch(z.boolean()),
  })
  .partial()
  .refine((value) => Object.values(value).every((v) => v !== undefined));
export const kind = z
  .union([
    z.strictObject({ stepper: stepperProps }),
    z.strictObject({ slider: sliderProps }),
    z.strictObject({ activity_indicator: activityIndicatorProps }),
    z.strictObject({ image: imageProps }),
    z.strictObject({ text_input: textInputProps }),
    z.strictObject({ view: props }),
    z.strictObject({ text: textProps }),
    z.strictObject({ raw: z.string() }),
  ])
  .refine((kind) => {
    if ("text_input" in kind || "raw" in kind) return true;
    const declaration =
      "view" in kind
        ? kind.view
        : "text" in kind
          ? kind.text
          : "image" in kind
            ? kind.image
            : "slider" in kind
              ? kind.slider
              : "stepper" in kind
                ? kind.stepper
                : kind.activity_indicator;
    return declaration.accessibility?.role !== "searchbox";
  }, "searchbox role requires TextInput");
const setInputStateFields = {
  op: z.literal("set_input_state"),
  id,
  expected_revision: z.number().int().min(0).max(Number.MAX_SAFE_INTEGER),
};
const inputText = z.string().refine((value) => wellFormed(value));
const inputSelection = z.strictObject({
  anchor: utf16Offset,
  head: utf16Offset,
});
/**
 * `set_input_state` carries text, a selection or both; the two shapes keep the
 * inferred type equal to the wire union. Scalar boundaries are checked by Rust,
 * against the resulting text.
 */
const setInputState = z
  .union([
    z.strictObject({
      ...setInputStateFields,
      text: inputText,
      selection: inputSelection.optional(),
    }),
    z.strictObject({
      ...setInputStateFields,
      text: inputText.optional(),
      selection: inputSelection,
    }),
  ])
  .refine((value) =>
    Object.values(value).every((field) => field !== undefined),
  );
/** `set_split_pane` carries a size, a collapsed state or both; two shapes keep the
 * inferred type equal to the wire union. */
const setSplitPane = z
  .union([
    z.strictObject({
      op: z.literal("set_split_pane"),
      id,
      size: nonnegative,
      collapsed: z.boolean().optional(),
    }),
    z.strictObject({
      op: z.literal("set_split_pane"),
      id,
      size: nonnegative.optional(),
      collapsed: z.boolean(),
    }),
  ])
  .refine((value) =>
    Object.values(value).every((field) => field !== undefined),
  );
const scrollListFields = {
  op: z.literal("scroll_list"),
  id,
  animated: z.boolean().optional(),
};
/**
 * Separate exact shapes reject alignment fields on offset and end requests. Which target
 * takes an `index` or `animated: true` is an apply check: only Rust knows its kind.
 */
const scrollList = z
  .union([
    z.strictObject({
      ...scrollListFields,
      index: z
        .int()
        .min(0)
        .max(MAX_LIST_COUNT - 1),
      view_position: z.number().min(0).max(1).optional(),
      view_offset: z
        .number()
        .min(-MAX_LAYOUT_POINTS)
        .max(MAX_LAYOUT_POINTS)
        .optional(),
    }),
    z.strictObject({
      ...scrollListFields,
      offset: z.number().min(0).max(MAX_SCROLL_OFFSET),
    }),
    z.strictObject({ ...scrollListFields, end: z.literal(true) }),
  ])
  .refine((value) =>
    Object.values(value).every((field) => field !== undefined),
  );
const menuLabel = z.string().refine(
  (value) =>
    value.length <= MAX_MENU_LABEL_BYTES &&
    wellFormed(value) &&
    new TextEncoder().encode(value).length >= 1 &&
    new TextEncoder().encode(value).length <= MAX_MENU_LABEL_BYTES &&
    Array.from(value).every((character) => {
      const code = character.charCodeAt(0);
      return code > 31 && (code < 127 || code > 159);
    }),
);
const windowTitle = z.string().refine(
  (value) =>
    value.length <= MAX_WINDOW_TITLE_BYTES &&
    wellFormed(value) &&
    new TextEncoder().encode(value).length <= MAX_WINDOW_TITLE_BYTES &&
    Array.from(value).every((character) => {
      const code = character.charCodeAt(0);
      return code > 31 && (code < 127 || code > 159);
    }),
);
const menuModifier = z.enum(["cmd", "ctrl", "alt", "shift"]);
const menuShortcut = z
  .strictObject({ key: z.string(), mods: z.array(menuModifier).max(4) })
  .refine(({ key, mods }) => {
    const order: MenuModifier[] = ["cmd", "ctrl", "alt", "shift"];
    const printable = /^[a-z0-9\-=[\]\\;',./`]$/u.test(key);
    const validKey =
      printable ||
      /^(?:f(?:[1-9]|1[0-9]|20)|up|down|left|right|home|end|pageup|pagedown|escape|space|backspace|delete)$/u.test(
        key,
      );
    return (
      validKey &&
      mods.every(
        (mod, index) =>
          index === 0 ||
          order.indexOf(mod) > order.indexOf(mods[index - 1] ?? mod),
      ) &&
      (!(printable || key === "space") ||
        mods.includes("cmd") ||
        mods.includes("ctrl"))
    );
  });
// Build exactly four schema levels; cyclic or deeper input cannot extend traversal.
function menuItems(depth: number): z.ZodType<MenuItem[]> {
  const command = z
    .strictObject({
      item: id,
      label: menuLabel,
      shortcut: menuShortcut.optional(),
      checked: z.boolean().optional(),
      disabled: z.boolean().optional(),
    })
    .refine((value) =>
      Object.values(value).every((field) => field !== undefined),
    );
  const role = z.strictObject({
    role: z.enum([
      "about",
      "hide",
      "hideOthers",
      "showAll",
      "quit",
      "undo",
      "redo",
      "cut",
      "copy",
      "paste",
      "selectAll",
      "minimize",
      "zoom",
      "close",
      "services",
    ]),
  });
  const separator = z.strictObject({ separator: z.literal(true) });
  const leaf = z.union([command, role, separator]);
  return z
    .array(
      depth === MAX_MENU_DEPTH
        ? leaf
        : z.union([
            leaf,
            z.strictObject({ label: menuLabel, items: menuItems(depth + 1) }),
          ]),
    )
    .max(MAX_MENU_ITEMS) as z.ZodType<MenuItem[]>;
}
const menuEntries = menuItems(1);
const menuBarShape = z
  .strictObject({
    app_items: menuEntries,
    menus: z
      .array(
        z.union([
          z.strictObject({ standard: z.enum(["edit", "window"]) }),
          z.strictObject({ label: menuLabel, items: menuEntries }),
        ]),
      )
      .max(MAX_MENUS),
  })
  .refine((menu) => {
    let count = 0;
    let shortcutCount = 0;
    let bytes = 0;
    const tokens = new Set<number>();
    const shortcuts = new Set([
      "q:cmd",
      "h:cmd",
      "h:cmd,alt",
      "m:cmd",
      "w:cmd",
      "z:cmd",
      "z:cmd,shift",
      "x:cmd",
      "c:cmd",
      "v:cmd",
      "a:cmd",
    ]);
    const pending = [menu.app_items];
    const label = (value: string) => {
      bytes += new TextEncoder().encode(value).length;
    };
    for (const entry of menu.menus)
      if ("label" in entry) {
        label(entry.label);
        pending.push(entry.items);
      }
    while (pending.length > 0) {
      const entries = pending.pop();
      if (entries === undefined) throw new Error("pending length invariant");
      count += entries.length;
      if (count > MAX_MENU_ITEMS) return false;
      for (const entry of entries) {
        if ("label" in entry) label(entry.label);
        if ("items" in entry) pending.push(entry.items);
        if ("item" in entry) {
          if (tokens.has(entry.item)) return false;
          tokens.add(entry.item);
          if (entry.shortcut) {
            if (++shortcutCount > MAX_MENU_SHORTCUTS) return false;
            const shortcut = `${entry.shortcut.key}:${entry.shortcut.mods.join(",")}`;
            if (shortcuts.has(shortcut)) return false;
            shortcuts.add(shortcut);
          }
        }
      }
    }
    return bytes <= MAX_TOTAL_MENU_LABEL_BYTES;
  });

// Reject broad/deep graphs before Zod allocates output or explores union branches.
function boundedMenuGraph(value: unknown): boolean {
  if (
    typeof value !== "object" ||
    value === null ||
    !("app_items" in value) ||
    !("menus" in value) ||
    !Array.isArray(value.menus) ||
    value.menus.length > MAX_MENUS
  )
    return false;
  const pending: { items: unknown; depth: number }[] = [
    { items: value.app_items, depth: 1 },
  ];
  for (const menu of value.menus) {
    if (typeof menu === "object" && menu !== null && "items" in menu)
      pending.push({ items: menu.items, depth: 1 });
  }
  let count = 0;
  while (pending.length > 0) {
    const current = pending.pop();
    if (current === undefined) throw new Error("pending length invariant");
    if (
      current.depth > MAX_MENU_DEPTH ||
      !Array.isArray(current.items) ||
      current.items.length > MAX_MENU_ITEMS - count
    )
      return false;
    count += current.items.length;
    for (const item of current.items) {
      if (typeof item === "object" && item !== null && "items" in item)
        pending.push({ items: item.items, depth: current.depth + 1 });
    }
  }
  return true;
}
export const menuBarSchema: z.ZodType<MenuBar> = z
  .unknown()
  .transform((value, context) => {
    if (!boundedMenuGraph(value)) {
      context.addIssue({ code: "custom", message: "menu count or depth" });
      return z.NEVER;
    }
    return value;
  })
  .pipe(menuBarShape);

/** Status item text (v68): 1..=`limit` UTF-8 bytes, well formed, no C0 or C1 controls. */
const statusText = (limit: number) =>
  z.string().refine(
    (value) =>
      value.length <= limit &&
      wellFormed(value) &&
      new TextEncoder().encode(value).length >= 1 &&
      new TextEncoder().encode(value).length <= limit &&
      Array.from(value).every((character) => {
        const code = character.charCodeAt(0);
        return code > 31 && (code < 127 || code > 159);
      }),
  );
const statusRole = z.enum(["open", "quit"]);
/** An SF Symbols name or a bundle PNG (v68); `template` exists only on a bundle icon. */
const statusIcon = z.union([
  z.strictObject({
    symbol: z
      .string()
      .max(MAX_STATUS_SYMBOL_BYTES)
      .regex(/^[a-z0-9]+(?:\.[a-z0-9]+)*$/u),
  }),
  z
    .strictObject({
      bundle: statusText(MAX_STATUS_ICON_PATH_BYTES),
      template: z.boolean().optional(),
    })
    .refine((value) =>
      Object.values(value).every((field) => field !== undefined),
    ),
]);
// Build exactly four schema levels; cyclic or deeper input cannot extend traversal.
function statusMenu(depth: number): z.ZodType<StatusMenuEntry[]> {
  const command = z
    .strictObject({
      item: id,
      label: menuLabel,
      checked: z.boolean().optional(),
      disabled: z.boolean().optional(),
      activates: z.boolean().optional(),
    })
    .refine((value) =>
      Object.values(value).every((field) => field !== undefined),
    );
  const leaf = z.union([
    command,
    z.strictObject({ role: statusRole }),
    z.strictObject({ separator: z.literal(true) }),
  ]);
  return z
    .array(
      depth === MAX_MENU_DEPTH
        ? leaf
        : z.union([
            leaf,
            z.strictObject({ label: menuLabel, items: statusMenu(depth + 1) }),
          ]),
    )
    .max(MAX_STATUS_MENU_ITEMS) as z.ZodType<StatusMenuEntry[]>;
}
const statusItem = z
  .strictObject({
    icon: statusIcon.optional(),
    title: statusText(MAX_STATUS_TITLE_BYTES).optional(),
    tooltip: statusText(MAX_STATUS_TEXT_BYTES).optional(),
    label: statusText(MAX_STATUS_TEXT_BYTES).optional(),
    menu: statusMenu(1).optional(),
  })
  .refine(
    (item) =>
      Object.values(item).every((field) => field !== undefined) &&
      (item.icon !== undefined || item.title !== undefined),
  );
const statusItemsShape = (
  z.array(statusItem).max(MAX_STATUS_ITEMS) as z.ZodType<
    StatusItemDeclaration[]
  >
).refine((items) => {
  let count = 0;
  let bytes = 0;
  const tokens = new Set<number>();
  const pending = items.map((item) => item.menu ?? []);
  while (pending.length > 0) {
    const entries = pending.pop();
    if (entries === undefined) throw new Error("pending length invariant");
    count += entries.length;
    if (count > MAX_STATUS_MENU_ITEMS) return false;
    for (const entry of entries) {
      if ("label" in entry)
        bytes += new TextEncoder().encode(entry.label).length;
      if ("items" in entry) pending.push(entry.items);
      if ("item" in entry) {
        if (tokens.has(entry.item)) return false;
        tokens.add(entry.item);
      }
    }
  }
  return bytes <= MAX_TOTAL_STATUS_LABEL_BYTES;
});

// Reject broad or deep status menus before Zod allocates output or explores union branches.
function boundedStatusGraph(value: unknown): boolean {
  if (!Array.isArray(value) || value.length > MAX_STATUS_ITEMS) return false;
  const pending: { items: unknown; depth: number }[] = [];
  for (const item of value)
    if (typeof item === "object" && item !== null && "menu" in item)
      pending.push({ items: item.menu, depth: 1 });
  let count = 0;
  while (pending.length > 0) {
    const current = pending.pop();
    if (current === undefined) throw new Error("pending length invariant");
    if (!Array.isArray(current.items)) continue;
    if (
      current.depth > MAX_MENU_DEPTH ||
      current.items.length > MAX_STATUS_MENU_ITEMS - count
    )
      return false;
    count += current.items.length;
    for (const entry of current.items)
      if (typeof entry === "object" && entry !== null && "items" in entry)
        pending.push({ items: entry.items, depth: current.depth + 1 });
  }
  return true;
}
/** The `items` of a `status_items` op (v68), with every rule apply checks. */
export const statusItemsSchema: z.ZodType<StatusItemDeclaration[]> = z
  .unknown()
  .transform((value, context) => {
    if (!boundedStatusGraph(value)) {
      context.addIssue({
        code: "custom",
        message: "status item count or depth",
      });
      return z.NEVER;
    }
    return value;
  })
  .pipe(statusItemsShape);

/** A window size or minimum size (v65): finite points above 0, at most 2^24. */
const windowExtent = z.number().positive().max(MAX_LAYOUT_POINTS);
/** The exact `open_window` spec (v65); `null` and unknown keys are refused. */
export const windowSpec = z
  .strictObject({
    width: windowExtent,
    height: windowExtent,
    min_width: windowExtent.optional(),
    min_height: windowExtent.optional(),
    resizable: z.boolean().optional(),
    closable: z.boolean().optional(),
    titlebar: z
      .union([
        z.literal("standard"),
        z.strictObject({
          transparent: z.strictObject({
            height: z
              .number()
              .min(MIN_TRANSPARENT_TITLEBAR)
              .max(MAX_TRANSPARENT_TITLEBAR),
          }),
        }),
      ])
      .optional(),
  })
  .refine((value) => Object.values(value).every((v) => v !== undefined));
/** Multishape ops sit beside the union of operations with a single tagged shape. */
export const op = z.union([
  scrollList,
  z.discriminatedUnion("op", [
    z
      .strictObject({
        op: z.literal("set_list_selection"),
        id,
        expected_revision: z.number().int().min(0).max(Number.MAX_SAFE_INTEGER),
        ranges: selectionRanges,
        anchor: selectionIndex.optional(),
        cursor: selectionIndex.optional(),
      })
      .refine((value) =>
        Object.values(value).every((field) => field !== undefined),
      ),
    z.strictObject({
      op: z.literal("menu_bar"),
      root: id,
      menu: menuBarSchema.nullable(),
    }),
    z.strictObject({
      op: z.literal("status_items"),
      root: id,
      items: statusItemsSchema,
    }),
    z.strictObject({
      op: z.literal("open_window"),
      root: id,
      window: windowSpec,
    }),
    z.strictObject({ op: z.literal("close_window"), root: id }),
    z.strictObject({ op: z.literal("focus"), id, focused: z.boolean() }),
    z
      .strictObject({
        op: z.literal("window"),
        root: id,
        title: windowTitle.nullable(),
        edited: z.boolean(),
      })
      .refine((value) => value.title !== null || value.edited === false),
    z
      .strictObject({
        op: z.literal("list_rows"),
        id,
        revision: utf16Offset,
        count: z.int().min(0).max(MAX_LIST_COUNT),
        mounted: z
          .array(
            z.strictObject({
              start: listIndex,
              count: listIndex.min(1),
            }),
          )
          .max(MAX_LIST_RUNS),
        splices: z
          .array(
            z
              .strictObject({
                at: listIndex,
                remove: listIndex,
                insert: listIndex,
              })
              .refine((value) => value.remove > 0 || value.insert > 0),
          )
          .min(1)
          .max(MAX_LIST_SPLICES)
          .optional(),
      })
      .refine((value) => !("splices" in value) || value.splices !== undefined),
    z.strictObject({
      op: z.enum(["set_slider_value", "set_stepper_value"]),
      id,
      expected_revision: utf16Offset,
      value: sliderNumber,
    }),
    z.strictObject({ op: z.literal("create"), id, kind }),
    z.strictObject({ op: z.literal("patch"), id, props: propsPatch }),
    z.strictObject({ op: z.literal("text"), id, text: z.string() }),
    z.strictObject({ op: z.literal("append_text"), id, text: z.string() }),
    z.strictObject({ op: z.literal("append"), parent: id, child: id }),
    z.strictObject({
      op: z.literal("insert"),
      parent: id,
      child: id,
      before: id,
    }),
    z.strictObject({ op: z.literal("remove"), parent: id, child: id }),
    z.strictObject({ op: z.literal("destroy"), id }),
  ]),
  setInputState,
  setSplitPane,
]);
/** Exact wire decoder; numeric validity is checked here, arena semantics in Rust. */
export const batchSchema = z
  .strictObject({
    version: z.number().int().min(0).max(4294967295),
    ops: z.array(op),
  })
  .refine((batch) => {
    let entries = 0;
    // Only identities created in this batch have a known kind; existing arena
    // identities are checked by Rust when applying the patch.
    const inputKinds = new Map<number, boolean>();
    for (const operation of batch.ops) {
      if (operation.op === "create")
        inputKinds.set(operation.id, "text_input" in operation.kind);
      if (operation.op === "destroy") inputKinds.delete(operation.id);
      if (operation.op === "patch" && inputKinds.get(operation.id) === false) {
        const update = operation.props.accessibility;
        if (typeof update === "object" && update.set.role === "searchbox")
          return false;
      }
      if (operation.op === "create" && "view" in operation.kind)
        entries += operation.kind.view.list?.row_metadata?.length ?? 0;
      if (
        operation.op === "patch" &&
        operation.props.list &&
        typeof operation.props.list === "object"
      )
        entries += operation.props.list.set.row_metadata?.length ?? 0;
    }
    return entries <= MAX_BATCH_LIST_METADATA_ENTRIES;
  });
// Host requests count all own keys, including nonenumerable and symbol properties.
function exactHostObject<Shape extends Record<string, z.ZodType>>(
  shape: Shape,
) {
  const fields = Object.keys(shape);
  return z.preprocess((value) => {
    if (typeof value !== "object" || value === null || Array.isArray(value))
      return undefined;
    const keys = Reflect.ownKeys(value);
    if (
      keys.length !== fields.length ||
      keys.some((key) => typeof key !== "string" || !fields.includes(key))
    )
      return undefined;
    return value;
  }, z.strictObject(shape));
}

const localeText = (maximum: number) =>
  z.string().refine((text) => isLocaleText(text, maximum));
const localeNames = (count: number) =>
  z.array(localeText(128)).length(count).readonly();
/** v45 locale (v49 arrays included): per-field bounds, the grammar, then the 8 KiB rule. */
export const localeSchema = exactHostObject({
  tag: z.string().regex(/^[A-Za-z0-9-]{1,64}$/),
  date_pattern: z
    .string()
    .refine((pattern) => localePatternError(pattern, "date") === undefined),
  long_date_pattern: z
    .string()
    .refine(
      (pattern) => localePatternError(pattern, "long_date") === undefined,
    ),
  first_weekday: z.number().int().min(1).max(7),
  digits: z.array(localeText(8)).length(10).readonly(),
  months: localeNames(12),
  months_standalone: localeNames(12),
  months_standalone_abbreviated: localeNames(12),
  weekdays: localeNames(7),
  weekdays_very_short: localeNames(7),
  weekdays_standalone_short: localeNames(7),
}).refine((locale) => localeWireBytes(locale) <= 8192);

export const environmentSchema = exactHostObject({
  root: id.max(65535),
  revision: id,
  locale: localeSchema,
  titlebar: exactHostObject({
    style: z.enum(["standard", "transparent"]),
    height: z.number().min(0).max(MAX_LAYOUT_POINTS),
    leading: z.number().min(0).max(MAX_LAYOUT_POINTS),
  }),
  color_scheme: z.enum(["light", "dark"]).nullable(),
  window: exactHostObject({
    width: z.number().min(0).max(MAX_LAYOUT_POINTS),
    height: z.number().min(0).max(MAX_LAYOUT_POINTS),
    scale: z.number().gt(0).max(16),
    font_scale: z.literal(1),
  }),
});
export const startupSchema = exactHostObject({
  version: z
    .number()
    .int()
    .refine((version) => version === PROTOCOL_VERSION),
  roots: z.array(id).length(1),
  environment: environmentSchema,
  // ASCII names, so `<` is byte order: strictly increasing means sorted and unique.
  fonts: z
    .array(fontFamilyName)
    .max(MAX_FONT_FAMILIES)
    .refine((fonts) =>
      fonts.every((name, index) => {
        const previous = fonts[index - 1];
        return previous === undefined || previous < name;
      }),
    ),
}).refine((value) => value.roots[0] === value.environment.root);
export const acknowledgementSchema = exactHostObject({
  version: z.number().int().min(0).max(4294967295),
});

/** Counts UTF-8 bytes without accepting replacement characters for lone surrogates. */
function validText(text: string, maximum: number): boolean {
  let bytes = 0;
  for (const character of text) {
    const scalar = character.codePointAt(0);
    if (scalar === undefined || (scalar >= 0xd800 && scalar <= 0xdfff))
      return false;
    bytes +=
      scalar <= 0x7f ? 1 : scalar <= 0x7ff ? 2 : scalar <= 0xffff ? 3 : 4;
    if (bytes > maximum) return false;
  }
  return true;
}
export const clipboardRequestSchema = z.union([
  exactHostObject({ root: id.max(65535), op: z.literal("get_string") }),
  exactHostObject({
    root: id.max(65535),
    op: z.literal("set_string"),
    text: z.string().refine((text) => validText(text, 1_048_576)),
  }),
]);
export const urlSchema = z.string().refine((url) => {
  if (
    !validText(url, 8192) ||
    url.length === 0 ||
    /\s/u.test(url) ||
    url.includes("\\")
  )
    return false;
  for (const character of url) {
    const scalar = character.codePointAt(0);
    if (
      scalar !== undefined &&
      (scalar < 32 || (scalar >= 127 && scalar <= 159))
    )
      return false;
  }
  for (let index = 0; index < url.length; index++) {
    if (url[index] !== "%") continue;
    const percentEscape = url.slice(index + 1, index + 3);
    if (!/^[0-9a-f]{2}$/i.test(percentEscape)) return false;
    const byte = Number.parseInt(percentEscape, 16);
    if (byte < 32 || byte === 127) return false;
    index += 2;
  }
  const match = /^([a-z][a-z0-9+.-]*):(.*)$/i.exec(url);
  if (!match) return false;
  const scheme = match[1]?.toLowerCase();
  const rest = match[2];
  if (rest === undefined) return false;
  if (scheme === "https" || scheme === "http") {
    const authority = /^\/\/([^/?#]*)/.exec(rest)?.[1];
    if (!authority || authority.includes("@") || authority.startsWith(":"))
      return false;
  }
  if (scheme === "mailto" && (!rest || /[?#]/.test(rest))) return false;
  return true;
});
export const linkingRequestSchema = exactHostObject({
  root: id.max(65535),
  op: z.enum(["open_url", "can_open_url"]),
  url: urlSchema,
});
export const modifiersSchema = z.strictObject({
  control: z.boolean(),
  alt: z.boolean(),
  shift: z.boolean(),
  platform: z.boolean(),
  function: z.boolean(),
});
const key = z
  .string()
  .refine(
    (value) =>
      value.length > 0 &&
      new TextEncoder().encode(value).length <= MAX_KEY_BYTES,
  );
const isHighSurrogate = (unit: number) => unit >= 0xd800 && unit <= 0xdbff;
const isLowSurrogate = (unit: number) => unit >= 0xdc00 && unit <= 0xdfff;
/** Rust strings cannot hold an unpaired surrogate, so the wire cannot either. */
const wellFormed = (value: string) => {
  for (let index = 0; index < value.length; index++) {
    const unit = value.charCodeAt(index);
    if (isHighSurrogate(unit) && isLowSurrogate(value.charCodeAt(index + 1)))
      index++;
    else if (isHighSurrogate(unit) || isLowSurrogate(unit)) return false;
  }
  return true;
};
// Every UTF-16 unit encodes to at least one UTF-8 byte, so the length test is a
// cheap early rejection before encoding.
const eventText = z
  .string()
  .refine(
    (value) =>
      value.length <= MAX_TEXT_BYTES &&
      wellFormed(value) &&
      new TextEncoder().encode(value).length <= MAX_TEXT_BYTES,
  );
/** Offset within `text` that does not split a surrogate pair. */
const scalarBoundary = (text: string, offset: number) =>
  offset <= text.length &&
  !(
    isHighSurrogate(text.charCodeAt(offset - 1)) &&
    isLowSurrogate(text.charCodeAt(offset))
  );
const eventBase = { node: id, priority: z.literal("discrete") };
const imageBase = { node: id, priority: z.literal("default"), request: id };
const droppedHandle = z.number().int().min(1).max(0xffff_ffff);
const rowIndex = z
  .number()
  .int()
  .min(0)
  .max(MAX_LIST_COUNT - 1);
const dropText = (cap: number) =>
  z
    .string()
    .refine(
      (text) =>
        wellFormed(text) && new TextEncoder().encode(text).length <= cap,
    );
export const eventSchema = z.union([
  z.strictObject({
    ...eventBase,
    kind: z.literal("disclosure"),
    rows_revision: id,
    index: selectionIndex,
    action: z.enum(["right", "left", "expand", "collapse"]),
    recursive: z.boolean(),
    input: z.enum(["keyboard", "pointer", "accessibility"]),
  }),
  z.strictObject({
    node: id,
    priority: z.literal("continuous"),
    kind: z.literal("split_change"),
    panes: z
      .array(
        z.strictObject({ node: id, size: nonnegative, collapsed: z.boolean() }),
      )
      .min(1)
      .max(MAX_SPLIT_PANES),
    active: z.boolean(),
  }),
  z.strictObject({
    node: id,
    priority: z.literal("continuous"),
    kind: z.literal("layout_change"),
    x: finite,
    y: finite,
    width: nonnegative,
    height: nonnegative,
  }),
  z.strictObject({
    node: id,
    priority: z.literal("continuous"),
    kind: z.literal("at_end_change"),
    at_end: z.boolean(),
  }),
  z.strictObject({
    ...eventBase,
    kind: z.literal("selection_change"),
    revision: id,
    rows_revision: id,
    ranges: selectionRanges,
    anchor: selectionIndex.nullable(),
    cursor: selectionIndex.nullable(),
    sync: z.boolean(),
  }),
  z.strictObject({
    ...eventBase,
    kind: z.literal("row_action"),
    row: id,
    index: selectionIndex,
  }),
  z
    .strictObject({
      ...eventBase,
      kind: z.literal("drop_files"),
      x: finite,
      y: finite,
      files: z
        .array(
          z.strictObject({
            name: dropText(MAX_DROP_NAME_BYTES).refine(
              (name) =>
                name.length > 0 && !name.includes("/") && !name.includes("\0"),
            ),
            handle: droppedHandle,
            path: dropText(MAX_DROP_PATH_BYTES)
              .refine((path) => path.startsWith("/") && !path.includes("\0"))
              .nullable(),
          }),
        )
        .max(MAX_DROP_FILES),
      total: z.number().int().min(0).max(0xffff_ffff),
    })
    .refine(
      (drop) =>
        drop.total >= drop.files.length &&
        drop.files.reduce(
          (bytes, file) =>
            bytes +
            new TextEncoder().encode(file.name).length +
            new TextEncoder().encode(file.path ?? "").length,
          0,
        ) <= MAX_DROP_BYTES,
    ),
  z
    .strictObject({
      ...eventBase,
      kind: z.literal("reorder"),
      row: id,
      from: rowIndex,
      to: rowIndex,
      input: z.enum(["pointer", "keyboard"]),
    })
    .refine((reorder) => reorder.from !== reorder.to),
  z.strictObject({ ...eventBase, kind: z.literal("menu_select"), item: id }),
  z.strictObject({
    ...eventBase,
    kind: z.literal("toolbar_overflow"),
    items: z.array(id).min(1).max(MAX_TOOLBAR_OVERFLOW_ITEMS),
  }),
  z
    .strictObject({
      node: id,
      kind: z.literal("list_range"),
      priority: z.literal("continuous"),
      revision: id,
      start: z.number().int().min(0).max(MAX_LIST_COUNT),
      end: z.number().int().min(0).max(MAX_LIST_COUNT),
      drag: z
        .number()
        .int()
        .min(0)
        .max(MAX_LIST_COUNT - 1)
        .nullable(),
      focus: z
        .number()
        .int()
        .min(0)
        .max(MAX_LIST_COUNT - 1)
        .nullable(),
    })
    .refine(
      (range) =>
        range.start <= range.end && range.end - range.start <= MAX_REQUEST_ROWS,
    ),
  z.strictObject({
    ...eventBase,
    kind: z.literal("value_change"),
    value: sliderNumber,
    revision: id,
    sync: z.boolean(),
  }),
  z.strictObject({
    ...eventBase,
    kind: z.literal("context_menu"),
    x: finite,
    y: finite,
  }),
  z.strictObject({ ...imageBase, kind: z.literal("image_load_start") }),
  z.strictObject({
    ...imageBase,
    kind: z.literal("image_load"),
    width: z.number().int().min(1).max(4096),
    height: z.number().int().min(1).max(4096),
  }),
  z.strictObject({
    ...imageBase,
    kind: z.literal("image_error"),
    code: z.enum([
      "denied",
      "not_found",
      "too_large",
      "unsupported_format",
      "decode",
      "resource_limit",
    ]),
  }),
  z.strictObject({
    ...eventBase,
    kind: z.enum([
      "press",
      "focus",
      "blur",
      "submit",
      "request_close",
      "window_key",
      "show",
      "dismiss",
      "slide_start",
      "slide_end",
    ]),
  }),
  z.strictObject({
    ...eventBase,
    kind: z.literal("key_down"),
    key,
    modifiers: modifiersSchema,
    repeat: z.boolean(),
  }),
  z.strictObject({
    ...eventBase,
    kind: z.literal("key_up"),
    key,
    modifiers: modifiersSchema,
  }),
  z
    .strictObject({
      ...eventBase,
      kind: z.literal("change_text"),
      text: eventText,
      revision: z.number().int().min(0).max(Number.MAX_SAFE_INTEGER),
      selection: z.strictObject({ anchor: utf16Offset, head: utf16Offset }),
      composing: z
        .strictObject({ start: utf16Offset, end: utf16Offset })
        .nullable(),
      sync: z.boolean(),
    })
    .refine(
      (event) =>
        scalarBoundary(event.text, event.selection.anchor) &&
        scalarBoundary(event.text, event.selection.head) &&
        (event.composing === null ||
          (event.composing.start <= event.composing.end &&
            scalarBoundary(event.text, event.composing.start) &&
            scalarBoundary(event.text, event.composing.end))),
    ),
]);
export const reasonSchema = z.union([
  z.strictObject({
    code: z.literal("menu_bar"),
    root: id,
    reason: z.enum([
      "count",
      "depth",
      "label",
      "label_budget",
      "shortcut",
      "shortcut_count",
      "duplicate_shortcut",
      "duplicate_item",
    ]),
  }),
  z.strictObject({
    code: z.literal("status_items"),
    root: id,
    reason: z.enum([
      "count",
      "depth",
      "label",
      "label_budget",
      "text",
      "symbol",
      "path",
      "content",
      "duplicate_item",
    ]),
  }),
  z.strictObject({ code: z.literal("window_title"), root: id }),
  z.strictObject({
    code: z.literal("window"),
    root: id,
    reason: z.enum(["size", "native", "not_empty"]),
  }),
  z.strictObject({
    code: z.literal("version"),
    actual: z.int().nonnegative(),
    expected: z.int().nonnegative(),
  }),
  z.strictObject({
    code: z.literal("limit"),
    resource: z.enum([
      "depth",
      "nodes",
      "ops",
      "text_bytes",
      "total_text_bytes",
      "batch_text_bytes",
      "image_bytes",
      "batch_image_bytes",
      "list_metadata_entries",
      "batch_list_metadata_entries",
      "total_list_metadata_entries",
      "total_image_bytes",
      "split_panes",
      "toolbar_children",
      "windows",
    ]),
    limit: z.int().nonnegative(),
    value: z.int().nonnegative(),
  }),
  z.strictObject({ code: z.literal("revision") }),
  z.strictObject({ code: z.literal("id"), id, high_water: id.optional() }),
  z.strictObject({ code: z.literal("missing"), id }),
  z.strictObject({ code: z.literal("kind"), id }),
  z.strictObject({ code: z.literal("conflict"), id }),
  z.strictObject({ code: z.literal("stepper_range"), id }),
  z.strictObject({ code: z.literal("stepper_mode"), id }),
  z.strictObject({ code: z.literal("stepper_revision"), id }),
  z.strictObject({ code: z.literal("slider_range"), id }),
  z.strictObject({ code: z.literal("slider_mode"), id }),
  z.strictObject({ code: z.literal("slider_revision"), id }),
  z.strictObject({ code: z.literal("scroll_request"), id }),
  z.strictObject({ code: z.literal("list_rows"), id }),
  z.strictObject({ code: z.literal("list_selection"), id }),
  z.strictObject({ code: z.literal("split_range"), id }),
  z.strictObject({ code: z.literal("split_request"), id }),
  z.strictObject({ code: z.literal("outline_row"), id }),
  z.strictObject({ code: z.literal("table"), id }),
  z.strictObject({ code: z.literal("toolbar"), id }),
  z.strictObject({ code: z.literal("list_metadata"), id }),
  z.strictObject({ code: z.literal("input_mode"), id }),
  z.strictObject({
    code: z.enum([
      "input_text",
      "input_revision",
      "image_request",
      "image_source",
    ]),
    id,
  }),
  z.strictObject({ code: z.literal("attached"), id, parent: id }),
  z.strictObject({ code: z.literal("child_kind"), parent: id, child: id }),
  z.strictObject({ code: z.literal("cycle"), parent: id, child: id }),
  z.strictObject({ code: z.literal("not_child"), parent: id, child: id }),
]);
export const applyErrorSchema = z.union([
  z.strictObject({ level: z.literal("batch"), reason: reasonSchema }),
  z.strictObject({
    level: z.literal("op"),
    op: z.int().nonnegative(),
    reason: reasonSchema,
  }),
]);

export const edgesSchema = edges(finite);
export const patchSchema = patch(z.string());
