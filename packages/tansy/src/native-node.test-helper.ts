import { isDeepStrictEqual } from "node:util";
import { FIRST_DAY, LAST_DAY } from "./date-iso.js";
import type { Batch, Event, Op } from "./protocol.js";
import { clampStepper, snapSlider } from "./shadow-tree.js";
import { schemaPairs } from "./wire-prop-cases.test-helper.js";

/**
 * A model of what tansy-core retains for one element's props: create, patch (keep,
 * reset, set) and the controlled-value requests, with the refusals of a single node's
 * declaration. An op it does not model is refused, never skipped. It leaves out what core
 * checks at batch end against other nodes (a list's row metadata, the parent of an
 * outline row, a table's shape) and byte and count limits.
 * Dev-only: nothing in the package entry reaches this file.
 */

export type Declaration = Readonly<Record<string, unknown>>;

/** What native holds for one element. */
export interface NativeState {
  /** The wire kind's tag. */
  readonly tag: string;
  /** The retained declaration without the fields that hold their default. */
  readonly declared: Declaration;
  /** A Slider's or Stepper's live value, or a TextInput's live text. */
  readonly live: number | string | undefined;
}

interface Node {
  readonly tag: string;
  declared: Record<string, unknown>;
  live: number | string | undefined;
  revision: number;
}

/** Core refused the batch; `message` starts with the error code. */
class Refusal extends Error {}

const KIND_KEYS: ReadonlyMap<string, ReadonlySet<string>> = new Map(
  schemaPairs().map(({ tag, keys }) => [tag, new Set(keys)]),
);

/**
 * The wire defaults an emitter may send, or leave out, for the same declaration, nested
 * as declared. Every other prop must reach native the same way by both paths.
 */
const DEFAULTS: Declaration = {
  animating: true,
  change_text: false,
  chevron: { direction: "down" },
  ellipsize_mode: "tail",
  error: false,
  hidden: false,
  layer: {
    popover: { initial_focus: "first" },
    sheet: { open: true },
  },
  list: {
    row_metadata: [],
    selection: { allow_empty: true, highlight: "native" },
  },
  load: false,
  load_start: false,
  press: false,
  resize_mode: "contain",
  split: {
    direction: "row",
    thickness: 1,
    divider_color: [0, 0, 0, 38],
    split_change: false,
    drag: "adjacent",
    divider_inset: 0,
  },
  split_pane: {
    min: 0,
    priority: 250,
    collapsible: false,
    default_collapsed: false,
  },
  submit: false,
  table: { alternating: false },
};

/** Kinds that are focusable unless they declare otherwise. */
const FOCUSABLE_KINDS = new Set(["text_input", "slider", "stepper"]);

export function isDeclaration(value: unknown): value is Declaration {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** `declared` without the fields equal to `defaults`, at every depth. */
function withoutDefaults(
  declared: Declaration,
  defaults: Declaration,
): Declaration {
  const kept: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(declared)) {
    const fallback = defaults[key];
    if (isDeclaration(value))
      kept[key] = withoutDefaults(
        value,
        isDeclaration(fallback) ? fallback : {},
      );
    else if (!isDeepStrictEqual(value, fallback)) kept[key] = value;
  }
  return kept;
}

/** A Slider's or Stepper's declared bounds and step, with date mode's bounds. */
function rangeOf({ date, min, max, step }: Declaration) {
  return {
    ...(date === undefined ? {} : { min: FIRST_DAY, max: LAST_DAY }),
    ...(typeof min === "number" ? { min } : {}),
    ...(typeof max === "number" ? { max } : {}),
    ...(typeof step === "number" ? { step } : {}),
  };
}

/** The value a Slider or Stepper declaring `declared` stores for `requested`. */
export function settle(
  tag: string,
  declared: Declaration,
  requested: number,
): number {
  const range = rangeOf(declared);
  return tag === "slider"
    ? snapSlider(range, requested)
    : clampStepper(range, requested);
}

const isNumeric = (tag: string) => tag === "slider" || tag === "stepper";

/** The live value a node starts with. */
function initial(tag: string, declared: Declaration): Node["live"] {
  const value = declared.value ?? declared.default_value;
  if (tag === "text_input") return String(value ?? "");
  if (!isNumeric(tag)) return undefined;
  if (typeof value === "number") return settle(tag, declared, value);
  // Native starts at the minimum, and a date field at day 0.
  const start = declared.date === undefined ? Number.NEGATIVE_INFINITY : 0;
  return settle(tag, declared, start);
}

/** Refuses what core refuses after the fields of a create or patch apply. */
function checkDeclaration(tag: string, declared: Declaration): void {
  const present = (key: string) => declared[key] !== undefined;
  const scrolls = present("scroll") && declared.scroll !== "none";
  if (
    (present("list") && scrolls) ||
    (present("split") && (scrolls || present("list"))) ||
    (present("table") && (scrolls || present("list") || present("split")))
  )
    throw new Refusal("conflict");
  const { list, split_pane: pane } = declared;
  if (
    isDeclaration(list) &&
    list.outline === true &&
    (list.axis !== "vertical" ||
      list.selection === undefined ||
      list.reorder === true ||
      !isDeepStrictEqual(list.row_metadata ?? [], []))
  )
    throw new Refusal("conflict: outline list");
  if (
    isDeclaration(pane) &&
    typeof pane.max === "number" &&
    pane.max < Number(pane.min ?? 0)
  )
    throw new Refusal("split_range");
  const { min, max } = rangeOf(declared);
  if (min !== undefined && max !== undefined && max < min)
    throw new Refusal(`${tag}_range`);
  if (declared.multiline !== undefined && declared.combobox !== undefined)
    throw new Refusal("input_mode: multiline combobox");
}

/** The node model of one window root, and the events its batches owe JS. */
export function createNative() {
  const nodes = new Map<number, Node>();
  let attached: number[] = [];
  const events: Event[] = [];

  function node(id: number): Node {
    const found = nodes.get(id);
    if (!found) throw new Refusal(`missing ${id}`);
    return found;
  }

  function post(id: number, sync: boolean): void {
    const { live, revision } = node(id);
    if (typeof live === "number")
      events.push({
        node: id,
        kind: "value_change",
        priority: "discrete",
        value: live,
        revision,
        sync,
      });
    else if (live !== undefined)
      events.push({
        node: id,
        kind: "change_text",
        priority: "discrete",
        text: live,
        revision,
        selection: { anchor: live.length, head: live.length },
        composing: null,
        sync,
      });
  }

  function create(op: Extract<Op, { op: "create" }>): void {
    const [tag, declaration] = Object.entries(op.kind)[0] ?? ["", undefined];
    if (!isDeclaration(declaration)) throw new Refusal(`not modelled: ${tag}`);
    const declared = { ...declaration };
    if (declared.value !== undefined && (declared.default_value ?? "") !== "")
      throw new Refusal(`mode: ${tag} value and default_value`);
    checkDeclaration(tag, declared);
    const live = initial(tag, declared);
    checkText(declared, live);
    nodes.set(op.id, { tag, declared, live, revision: 0 });
  }

  function checkText(declared: Declaration, live: Node["live"]): void {
    if (
      typeof live === "string" &&
      live.length > Number(declared.max_length_utf16 ?? live.length)
    )
      throw new Refusal("input_text");
  }

  /** Applies one non-keep field, or refuses it. */
  function patchField(target: Node, key: string, change: unknown): void {
    const { tag, declared } = target;
    if (!KIND_KEYS.get(tag)?.has(key)) throw new Refusal(`kind: ${tag}.${key}`);
    const reset = change === "reset";
    const value =
      isDeclaration(change) && "set" in change ? change.set : undefined;
    const previous = declared[key];
    if (key === "value") throw new Refusal(`mode: ${tag}.value patch`);
    // Initial only: later patches are validated and ignored.
    if (key === "default_value") return;
    if (key === "source" && reset) throw new Refusal("image_source");
    if (
      (key === "date" || key === "multiline") &&
      (reset || previous === undefined)
    )
      throw new Refusal(`mode: ${tag}.${key} patch`);
    if (key === "combobox" && declared.multiline !== undefined)
      throw new Refusal("input_mode: multiline combobox");
    if (reset) delete declared[key];
    // A set over a declaration keeps what initialized the pane's live state.
    else if (key === "split_pane" && isDeclaration(previous))
      declared[key] = {
        ...(isDeclaration(value) ? value : {}),
        default_size: previous.default_size,
        default_collapsed: previous.default_collapsed ?? false,
      };
    else if (
      key === "source" &&
      isDeclaration(value) &&
      isDeclaration(previous) &&
      Number(value.request) <= Number(previous.request) &&
      !isDeepStrictEqual(value, previous)
    )
      throw new Refusal("image_request");
    else declared[key] = value;
  }

  function patch(op: Extract<Op, { op: "patch" }>, clamped: Set<number>): void {
    const target = node(op.id);
    target.declared = { ...target.declared };
    for (const [key, change] of Object.entries(op.props))
      if (change !== "keep") patchField(target, key, change);
    checkDeclaration(target.tag, target.declared);
    const { tag, declared, live } = target;
    // A range patch settles the live value; only a Slider snaps to its step.
    const { min, max, step } = op.props;
    if (
      typeof live === "number" &&
      (min ?? max ?? (tag === "slider" ? step : undefined)) !== undefined
    ) {
      target.live = settle(tag, declared, live);
      if (target.live !== live) {
        target.revision++;
        if (declared.value !== undefined || declared.value_change === true)
          clamped.add(op.id);
      }
    }
  }

  /** A conditional request: current applies, stale is answered, ahead is refused. */
  function request(
    op: Extract<
      Op,
      { op: "set_input_state" | "set_slider_value" | "set_stepper_value" }
    >,
    replies: Set<number>,
  ): void {
    const target = node(op.id);
    const expected = {
      set_input_state: "text_input",
      set_slider_value: "slider",
      set_stepper_value: "stepper",
    }[op.op];
    if (target.tag !== expected) throw new Refusal(`kind: ${op.op}`);
    if (target.declared.value === undefined)
      throw new Refusal(`mode: ${op.op} on an uncontrolled ${target.tag}`);
    if (replies.has(op.id) || op.expected_revision > target.revision)
      throw new Refusal(`revision: ${op.op}`);
    if (op.op === "set_input_state") checkText(target.declared, op.text);
    if (op.expected_revision < target.revision) {
      replies.add(op.id);
      return;
    }
    const next =
      op.op === "set_input_state"
        ? (op.text ?? target.live)
        : settle(target.tag, target.declared, op.value);
    if (next === target.live) return;
    target.live = next;
    target.revision++;
    replies.add(op.id);
  }

  return {
    /** Applies `batch`, throwing `Refusal` where core refuses it. */
    apply(batch: Batch): void {
      const replies = new Set<number>();
      const clamped = new Set<number>();
      for (const op of batch.ops)
        switch (op.op) {
          case "create":
            create(op);
            break;
          case "patch":
            patch(op, clamped);
            break;
          case "append":
            if (op.parent !== 0) throw new Refusal("not modelled: children");
            attached.push(op.child);
            break;
          case "remove":
            node(op.child);
            attached = attached.filter((id) => id !== op.child);
            break;
          case "destroy":
            node(op.id);
            nodes.delete(op.id);
            break;
          case "set_input_state":
          case "set_slider_value":
          case "set_stepper_value":
            request(op, replies);
            break;
          default:
            throw new Refusal(`not modelled: ${op.op}`);
        }
      // Replies go first, then the snapshots of values a range patch moved.
      for (const id of replies) post(id, true);
      for (const id of clamped) post(id, false);
    },
    /** The next event native owes JS. */
    nextEvent: (): Event | undefined => events.shift(),
    /** What native holds for the root's only element. */
    state(): NativeState {
      const [id, ...others] = attached;
      if (id === undefined || others.length > 0)
        throw new Error(`Expected one mounted element, found ${attached}`);
      const { tag, declared, live } = node(id);
      return {
        tag,
        declared: withoutDefaults(declared, {
          ...DEFAULTS,
          focusable: FOCUSABLE_KINDS.has(tag),
        }),
        live,
      };
    },
  };
}
