import { readFileSync } from "node:fs";
import { isDeepStrictEqual } from "node:util";
import { describe, expect, test } from "vitest";
import {
  createNative,
  type Declaration,
  isDeclaration,
  type NativeState,
  settle,
} from "./native-node.test-helper.js";
import { batchSchema } from "./protocol.schema.js";
import { createRealm } from "./realm.test-helper.js";
import {
  BUNDLES,
  CASES,
  fresh,
  HOST_TYPES,
  type HostProps,
  KIND_ALWAYS,
  lookup,
  PAIRS,
  type WireCase,
} from "./wire-prop-cases.test-helper.js";

/*
 * Updating an element to a set of props must leave native holding what mounting that
 * set does. Create and update map every prop by hand and separately, so a default, a
 * falsy value or an equality one of them reads differently shows here: every value of
 * every (kind, key) case is reached from every other value, and compared with a mount,
 * in a model of core. Only what protocol.md fixes at creation may differ (`FIXED`).
 */

/** What one render leaves behind. */
type Outcome =
  | { readonly state: NativeState }
  /** React, the emitter or native refused it; the session is over. */
  | { readonly refused: string };

const isRefused = (
  outcome: Outcome,
): outcome is Extract<Outcome, { refused: string }> => "refused" in outcome;

/** A host element of `type` in a realm whose native is the model. */
function openSession(script: string, type: string, always: HostProps) {
  const native = createNative();
  const refusals: unknown[] = [];
  const realm = createRealm(script, {
    services: () => ({
      commit(batch) {
        try {
          batchSchema.parse(batch);
          native.apply(JSON.parse(JSON.stringify(batch)));
        } catch (error) {
          refusals.push(error);
          throw error;
        }
      },
    }),
  });
  const api = realm.globals.api as {
    render(type: string, props: unknown): void;
  };
  let mounts = 0;
  function render(props: HostProps): Outcome {
    const declared = { ...always, ...props };
    const draw = () =>
      api.render(type, {
        ...Object.fromEntries(
          Object.entries(declared).map(([prop, value]) => [prop, fresh(value)]),
        ),
        key: String(mounts),
        // As the components do: an owed request gets a commit to travel in.
        reconcileInput: draw,
      });
    draw();
    realm.drain();
    let answered = 0;
    for (
      let event = native.nextEvent();
      event;
      event = native.nextEvent(), answered++
    ) {
      if (answered === 10) throw new Error("native and JS never settle");
      realm.event(event);
    }
    const [refusal] = [...refusals, ...realm.caught, ...realm.errors.flat()];
    return refusal === undefined
      ? { state: native.state() }
      : { refused: String(refusal) };
  }
  return {
    /** Renders `props` on a new element. */
    mount(props: HostProps): Outcome {
      mounts++;
      return render(props);
    },
    /** Renders `props` on the element mounted last. */
    update: render,
  };
}

/** Sessions of one element, replaced after a refusal ends one. */
function elements(script: string, type: string, always: HostProps) {
  let session: ReturnType<typeof openSession> | undefined;
  const run = (step: "mount" | "update", props: HostProps): Outcome => {
    session ??= openSession(script, type, always);
    const outcome = session[step](props);
    if (isRefused(outcome)) session = undefined;
    return outcome;
  };
  return {
    mount: (props: HostProps) => run("mount", props),
    update: (props: HostProps) => run("update", props),
  };
}

type Tag = keyof typeof CASES;

const TAGS = Object.keys(CASES);

function casesOf(tag: string): Readonly<Record<string, WireCase>> {
  const cases = lookup<Readonly<Record<string, WireCase>>>(CASES, tag);
  if (!cases) throw new Error(`no cases for ${tag}`);
  return cases;
}

function caseOf(tag: string, key: string): WireCase {
  const wire = lookup(casesOf(tag), key);
  if (!wire) throw new Error(`no case for ${tag}.${key}`);
  return wire;
}

/** The host type and constant props of a case, or of a kind without one. */
function elementOf(tag: string, wire?: WireCase) {
  const type = wire?.type ?? lookup(HOST_TYPES, tag);
  if (type === undefined) throw new Error(`no host type for ${tag}`);
  return { type, always: { ...lookup(KIND_ALWAYS, tag), ...wire?.always } };
}

/**
 * Host props beside the cases' own: each explicit default, which an equality may treat
 * as absence, and bounds that move a live value.
 */
const MORE_VALUES: {
  readonly [Kind in Tag]?: { readonly [Key in string]: readonly HostProps[] };
} = {
  view: {
    style: [{ style: {} }, { style: [] }],
    hover_style: [{ hoverStyle: {} }],
    accessibility: [
      { accessibilityLabel: "" },
      { accessibilityState: {} },
      { accessibilityState: { disabled: false, busy: false } },
    ],
    focus_group: [
      { focusGroup: { orientation: "both", wrap: true, activation: "manual" } },
    ],
    scroll: [{ scroll: "none" }],
    list: [
      {
        list: {
          axis: "vertical",
          item_extent: 20,
          selection: { mode: "single", allow_empty: true, highlight: "native" },
          row_metadata: [],
        },
      },
    ],
    split: [
      {
        split: {
          direction: "row",
          thickness: 1,
          divider_color: [0, 0, 0, 38],
          split_change: false,
          drag: "adjacent",
          divider_inset: 0,
        },
      },
    ],
    split_pane: [
      {
        splitPane: {
          min: 0,
          priority: 250,
          collapsible: false,
          default_collapsed: false,
        },
      },
    ],
    table: [{ table: { alternating: false } }],
    chevron: [{ chevron: { direction: "down", color: [0, 0, 0, 255] } }],
    layer: [
      { layer: { modal: {} } },
      { layer: { sheet: {} } },
      {
        layer: {
          popover: { anchor: { point: [0, 0] }, initial_focus: "first" },
        },
      },
    ],
  },
  text: { ellipsize_mode: [{ ellipsizeMode: "tail" }] },
  text_input: {
    placeholder: [{ placeholder: "" }],
    multiline: [
      { multiline: { enter: "newline", min_lines: 1, max_lines: 3 } },
    ],
    combobox: [{ combobox: {} }],
    value: [{ value: "" }, { value: "abcdefgh" }],
    default_value: [{ defaultValue: "" }],
  },
  image: { resize_mode: [{ resizeMode: "contain" }] },
  slider: {
    min: [{ slider: { min: 0 } }, { slider: { min: 0.5 } }],
    max: [{ slider: { max: 1 } }, { slider: { max: 0.5 } }],
    step: [{ slider: { step: 0 } }],
  },
  stepper: {
    min: [{ stepper: { min: 0 } }, { stepper: { min: 5 } }],
    max: [{ stepper: { max: 59 } }, { stepper: { max: 1 } }],
    step: [{ stepper: { step: 1 } }],
    date: [{ stepper: { date: {} } }],
  },
};

/**
 * Props whose null and false are left out: their types refuse both, and create and
 * update disagree about them. Where an update goes wrong is an open defect.
 */
const FALSY_LEFT_OUT: Readonly<Record<string, string>> = {
  value:
    "open: null mounts a controlled, empty TextInput, and its next update throws in mapSelection",
  defaultValue: "native refuses it at create, and an update never sends it",
  layer:
    "open: create takes null for an ordinary View, and equalLayer throws on it; only the package's layer components set it",
};

const show = (props: HostProps) =>
  JSON.stringify(props, (_, value) =>
    value === undefined || typeof value === "function" ? String(value) : value,
  );

/** Every host value of a case that declares it, in full or in part. */
function declaredValues(
  tag: string,
  key: string,
  wire: WireCase,
): readonly HostProps[] {
  const variants = "variants" in wire ? (wire.variants ?? []) : [];
  const more = lookup<Readonly<Record<string, readonly HostProps[]>>>(
    MORE_VALUES,
    tag,
  );
  return [
    wire.declared,
    ...("changed" in wire && wire.changed ? [wire.changed] : []),
    ...variants.flatMap(({ from, to }) => [from, to]),
    ...((more && lookup(more, key)) ?? []),
  ];
}

/** Every host value the differential test gives a case, with absence and falsy ones. */
function valuesOf(tag: string, key: string, wire: WireCase): HostProps[] {
  const values = [
    {},
    ...declaredValues(tag, key, wire),
    ...Object.keys(wire.declared).flatMap((prop) => [
      { [prop]: undefined },
      ...(prop in FALSY_LEFT_OUT ? [] : [{ [prop]: null }, { [prop]: false }]),
    ]),
  ];
  // Variants share a base, and every pair of values costs two renders.
  return [...new Map(values.map((props) => [show(props), props])).values()];
}

/** `declared` with `key` as `other` has it. */
function withKey(
  declared: Declaration,
  key: string,
  other: Declaration,
): Declaration {
  const { [key]: _, ...rest } = declared;
  return other[key] === undefined ? rest : { ...rest, [key]: other[key] };
}

/** A prop an update does not change the way a mount sets it. */
interface FixedProp {
  readonly name: string;
  /** The words that fix it, in docs/protocol.md unless `file` names another. */
  readonly contract: readonly string[];
  /** Relative to this directory. */
  readonly file?: string;
  /** `expected`, as an update of a node that holds `held` leaves it. */
  readonly hold: (held: NativeState, expected: NativeState) => Outcome;
  /** An update that differs from a mount for this reason. */
  readonly witness: {
    readonly tag: Tag;
    readonly from: HostProps;
    readonly to: HostProps;
  };
}

/** `expected` with `fields` declared. */
const declaring = (expected: NativeState, fields: Declaration): Outcome => ({
  state: { ...expected, declared: { ...expected.declared, ...fields } },
});

/** `expected` with `key` as native holds it. */
const keeps = (
  key: string,
  held: NativeState,
  expected: NativeState,
): Outcome => ({
  state: {
    ...expected,
    declared: withKey(expected.declared, key, held.declared),
  },
});

const controlled = ({ declared }: NativeState) => declared.value !== undefined;

/** Applied in order, each to what the ones before it expect. */
const FIXED: readonly FixedProp[] = [
  {
    name: "the multiline mode of a TextInput",
    contract: [
      "Presence selects creation-fixed multiline mode; absence selects single-line.",
    ],
    hold: (held, expected) =>
      (held.declared.multiline === undefined) ===
      (expected.declared.multiline === undefined)
        ? { state: expected }
        : { refused: "TextInput cannot switch multiline mode" },
    witness: {
      tag: "text_input",
      from: {},
      to: { multiline: { max_lines: 3 } },
    },
  },
  {
    name: "the initial size and collapsed state of a split pane",
    contract: [
      "A set over an existing declaration replaces `min`, `max`, `priority` and `collapsible` and keeps the retained `default_size` and `default_collapsed`",
    ],
    hold(held, expected) {
      const { split_pane: before } = held.declared;
      const { split_pane: after } = expected.declared;
      if (!isDeclaration(before) || !isDeclaration(after))
        return { state: expected };
      const pane = ["default_size", "default_collapsed"].reduce(
        (declared, key) => withKey(declared, key, before),
        after,
      );
      return declaring(expected, { split_pane: pane });
    },
    witness: {
      tag: "view",
      from: { splitPane: { default_size: 50 } },
      to: { splitPane: { default_size: 60 } },
    },
  },
  {
    name: "the request number of an Image source",
    contract: [
      "The React emitter starts each Image at request 1 and increments only at committed source changes",
    ],
    hold(held, expected) {
      const { source: before } = held.declared;
      const { source: after } = expected.declared;
      if (!isDeclaration(before) || !isDeclaration(after))
        return { state: expected };
      const advance = isDeepStrictEqual(before.value, after.value) ? 0 : 1;
      const request = Number(before.request) + advance;
      return declaring(expected, { source: { ...after, request } });
    },
    witness: {
      tag: "image",
      from: { source: { bundle: "a" } },
      to: { source: { bundle: "b" } },
    },
  },
  {
    name: "the date mode of a Stepper",
    contract: ["**Presence fixes the mode at creation**"],
    hold: (held, expected) =>
      (held.declared.date === undefined) ===
      (expected.declared.date === undefined)
        ? { state: expected }
        : keeps("date", held, expected),
    witness: {
      tag: "stepper",
      from: {},
      to: { stepper: { date: { arrows: true } } },
    },
  },
  {
    // Native accepts a new `date` on a date Stepper, and the emitter never sends one:
    // DatePicker, the only component that declares it, throws on a changed `display`
    // (date-picker.test.ts).
    name: "the arrows of a date Stepper",
    file: "date-picker.ts",
    contract: ["Fixed at mount."],
    hold: (held, expected) => keeps("date", held, expected),
    witness: {
      tag: "stepper",
      from: { stepper: { date: { arrows: true } } },
      to: { stepper: { date: { arrows: false } } },
    },
  },
  {
    name: "the live value of an uncontrolled input, slider or stepper",
    contract: [
      "Initializes the core node's owned `editing::EditState` once",
      "`default_value` initializes once.",
      "Later default_value patches validate but do not reinitialize the value.",
    ],
    hold(held, expected) {
      const { tag, declared } = expected;
      if (held.live === undefined || (controlled(held) && controlled(expected)))
        return { state: expected };
      const live =
        typeof held.live === "number"
          ? settle(tag, declared, held.live)
          : held.live;
      return { state: { ...expected, live } };
    },
    witness: {
      tag: "slider",
      from: { slider: { default_value: 0.25 } },
      to: { slider: { default_value: 0.5 } },
    },
  },
  {
    name: "the declared initial value of an input, slider or stepper",
    contract: [
      "The prop is never the live buffer. Remount to reinitialize.",
      "they never change the declaration or live state.",
    ],
    hold: (held, expected) => keeps("default_value", held, expected),
    witness: {
      tag: "text_input",
      from: { defaultValue: "a" },
      to: { defaultValue: "b" },
    },
  },
  {
    name: "the mode and declared value of an input, slider or stepper",
    contract: [
      "**Mode is fixed at creation.**",
      "Value presence fixes controlled mode.",
    ],
    hold: (held, expected) => keeps("value", held, expected),
    witness: { tag: "text_input", from: { value: "a" }, to: {} },
  },
];

/** What an update of a node holding `held` must leave, given what a mount leaves. */
function expectedUpdate(held: NativeState, mounted: NativeState): Outcome {
  let expected: Outcome = { state: mounted };
  for (const fixed of FIXED)
    if (!isRefused(expected)) expected = fixed.hold(held, expected.state);
  return expected;
}

/** Asserts that updating a node that holds `held` to props equals mounting them. */
function expectEqualUpdate(
  updated: Outcome,
  held: NativeState,
  mounted: Outcome,
  step: () => string,
): void {
  const expected = isRefused(mounted)
    ? mounted
    : expectedUpdate(held, mounted.state);
  // Deep equality first: naming the step and diffing cost more than the update.
  if (isDeepStrictEqual(updated, expected)) return;
  if (isRefused(updated) && isRefused(expected)) {
    // Create and update refuse a set in different words; a held mode has its own.
    if (!isRefused(mounted))
      expect(updated.refused, step()).toContain(expected.refused);
  } else expect(updated, step()).toEqual(expected);
}

/** Compares an update from each of `values` to each of them with a mount. */
function expectEqualUpdates(
  element: ReturnType<typeof elements>,
  name: string,
  values: readonly HostProps[],
): Outcome[] {
  const mounts = values.map((props) => ({
    props,
    mounted: element.mount(props),
  }));
  for (const { props: from, mounted: held } of mounts) {
    if (isRefused(held)) continue;
    for (const { props: to, mounted } of mounts) {
      element.mount(from);
      expectEqualUpdate(
        element.update(to),
        held.state,
        mounted,
        () => `${name} ${show(from)} -> ${show(to)}`,
      );
    }
  }
  return mounts.map(({ mounted }) => mounted);
}

/** A deterministic generator of numbers in [0, 1) (mulberry32). */
function seeded(seed: number): () => number {
  let state = seed;
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let mixed = Math.imul(state ^ (state >>> 15), 1 | state);
    mixed = (mixed + Math.imul(mixed ^ (mixed >>> 7), 61 | mixed)) ^ mixed;
    return ((mixed ^ (mixed >>> 14)) >>> 0) / 2 ** 32;
  };
}

/** Host props of both, with the `slider` or `stepper` declarations merged. */
function merged(left: HostProps, right: HostProps): HostProps {
  const props = { ...left, ...right };
  for (const control of ["slider", "stepper"]) {
    const before = left[control];
    const after = right[control];
    if (isDeclaration(before) && isDeclaration(after))
      props[control] = { ...before, ...after };
  }
  return props;
}

/**
 * Keys left out of sets of several props: `layer` has a host type of its own, and a
 * Stepper's `date`, which an update holds, changes what its bounds default to.
 */
const ALONE = new Set(["layer", "date"]);

const WALKS = 12;
const STEPS = 6;

describe.for(BUNDLES)(
  "updating to a set of props equals mounting with them, $mode",
  ({ script }) => {
    test.for(PAIRS)(
      "$name, every value from every other",
      ({ tag, key, name }) => {
        const wire = caseOf(tag, key);
        const { type, always } = elementOf(tag, wire);
        const outcomes = expectEqualUpdates(
          elements(script, type, always),
          name,
          valuesOf(tag, key, wire),
        );
        const states = outcomes.filter((outcome) => !isRefused(outcome));
        const distinct = new Set(
          states.map((outcome) => JSON.stringify(outcome)),
        );
        expect(distinct.size, `${name} states`).toBeGreaterThan(1);
      },
    );

    test.for(TAGS)("%s, props of other kinds", (tag) => {
      const { type, always } = elementOf(tag);
      const own = new Set(
        Object.values(casesOf(tag)).flatMap(({ declared }) =>
          Object.keys(declared),
        ),
      );
      const element = elements(script, type, always);
      for (const { tag: otherTag, key, name } of PAIRS) {
        const wire = caseOf(otherTag, key);
        if (Object.keys(wire.declared).some((prop) => own.has(prop))) continue;
        expectEqualUpdates(element, `${tag} with ${name}`, [
          {},
          wire.declared,
          ...("changed" in wire && wire.changed ? [wire.changed] : []),
        ]);
      }
    });

    test.for(TAGS)("%s, sets of several props", (tag) => {
      const random = seeded(1);
      const { type, always } = elementOf(tag);
      const cases = Object.entries(casesOf(tag))
        .filter(([key]) => !ALONE.has(key))
        .map(([key, wire]) => declaredValues(tag, key, wire));
      const draw = () =>
        cases.reduce<HostProps>((props, values) => {
          const value = values[Math.floor(random() * values.length)];
          return random() < 0.3 && value ? merged(props, value) : props;
        }, {});
      const mounter = elements(script, type, always);
      /** A drawn set that mounts; a set that conflicts with itself is drawn again. */
      const drawMountable = () => {
        for (;;) {
          const props = draw();
          const mounted = mounter.mount(props);
          if (!isRefused(mounted)) return { props, mounted };
        }
      };
      const updater = elements(script, type, always);
      let compared = 0;
      for (let walk = 0; walk < WALKS; walk++) {
        const start = drawMountable();
        let at: Outcome = updater.mount(start.props);
        const path = [start.props];
        for (let step = 0; step < STEPS && !isRefused(at); step++) {
          const { props, mounted } = drawMountable();
          path.push(props);
          const updated = updater.update(props);
          expectEqualUpdate(updated, at.state, mounted, () =>
            path.map(show).join(" -> "),
          );
          at = updated;
          compared++;
        }
      }
      expect(compared, "compared updates").toBeGreaterThan(WALKS);
    });

    test.for(FIXED)("an update keeps $name", ({ witness, contract, file }) => {
      const { type, always } = elementOf(witness.tag);
      const element = elements(script, type, always);
      const mounted = element.mount(witness.to);
      expect(isRefused(mounted)).toBe(false);
      element.mount(witness.from);
      expect(element.update(witness.to)).not.toEqual(mounted);
      const source = file ?? "../../../docs/protocol.md";
      const text = readFileSync(new URL(source, import.meta.url), "utf8");
      for (const words of contract)
        expect(text.replaceAll(/[\s*]+/g, " ")).toContain(
          words.replaceAll(/[\s*]+/g, " "),
        );
    });
  },
);
