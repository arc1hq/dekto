import { captureOwnerStack, createContext } from "react";
import { DefaultEventPriority } from "react-reconciler/constants.js";
import { disabledHostConfig } from "./disabled-host-config.js";
import type { SupportedHostConfig } from "./host-config-types.js";
import {
  focusEntryOf,
  inputProps,
  normalizeFocusGroup,
  validateDragDropAndContextMenu,
  validateIndicator,
  validateInputText,
  validateLayer,
  validateRole,
  validateStepper,
  validateStructure,
  validateTextLines,
} from "./host-validate.js";
import type { createEmitter } from "./op-emitter.js";
import { readOwnerStacksWith, withOwnerStack } from "./owner-stack.js";
import type { HostProps } from "./shadow-tree.js";
import {
  type ChildNode,
  link,
  makeElement,
  makeRaw,
  type ParentNode,
  type RawNode,
  type RootNode,
} from "./shadow-tree.js";
import { boundedInput, boundedText } from "./wire-text.js";

/**
 * The internal layer host types and the public component that portals each to a root.
 * "Popover" predates the public Popover and is Menu's; Popover renders "PopoverLayer".
 */
const LAYER_COMPONENTS: ReadonlyMap<string, string> = new Map([
  ["Layer", "Modal"],
  ["Popover", "Menu"],
  ["PopoverLayer", "Popover"],
]);

export function createHostConfig(
  emitter: ReturnType<typeof createEmitter>,
  priority: { current: number },
) {
  const doNothing = () => {};
  const returnFalse = () => false;
  const config: SupportedHostConfig & typeof disabledHostConfig = {
    ...disabledHostConfig,
    rendererVersion: "0.0.2",
    rendererPackageName: "@dekto/core",
    isPrimaryRenderer: true,
    supportsMutation: true,
    supportsPersistence: false,
    supportsHydration: false,
    supportsResources: false,
    supportsSingletons: false,
    supportsTestSelectors: false,
    warnsIfNotActing: false,
    supportsMicrotasks: true,
    getRootHostContext: () => "Root",
    // Children of a layer report the public component name in their errors.
    getChildHostContext: (_context: string, type: string) =>
      LAYER_COMPONENTS.get(type) ?? type,
    getPublicInstance: emitter.handleOf,
    createInstance: (
      type: string,
      declared: HostProps,
      _root: RootNode,
      context: string,
    ) => {
      const props = type === "TextInput" ? inputProps(declared) : declared;
      const component = LAYER_COMPONENTS.get(type);
      if (component !== undefined) {
        // Only a portal into the root container (Modal's, Menu's or Popover's) has the
        // root context; native would reject the batch with `child_kind` anyway.
        if (context !== "Root")
          throw new TypeError(
            `${type} must be a direct child of a root; render a ${component} instead`,
          );
        validateLayer(type, props.layer);
      } else if (props.layer !== undefined)
        throw new TypeError(
          `${type} cannot carry layer; render a Modal instead`,
        );
      // A layer is a View natively, and gets every check a View does.
      const kind = component === undefined ? type : "View";
      if (
        kind !== "View" &&
        kind !== "Text" &&
        kind !== "TextInput" &&
        kind !== "Image" &&
        kind !== "ActivityIndicator" &&
        kind !== "Slider" &&
        kind !== "Stepper"
      )
        throw new TypeError(`Unknown Dekto host component ${type}`);
      if (
        context === "TextInput" ||
        context === "Image" ||
        context === "ActivityIndicator" ||
        context === "Slider" ||
        context === "Stepper"
      )
        throw new TypeError(`${context} cannot contain children`);
      if (context === "Text" && kind !== "Text")
        throw new TypeError(
          "Text cannot contain View; use nested Text for spans",
        );
      // A bad `focusEntry` (v52) throws at render, before anything commits.
      focusEntryOf(kind, props.focusEntry);
      validateDragDropAndContextMenu(kind, props);
      validateTextLines(kind, props);
      normalizeFocusGroup(kind, props.focusGroup);
      if (kind === "Text" && props.scroll !== undefined)
        throw new TypeError("Text cannot scroll; wrap it in a ScrollView");
      if (kind === "TextInput") {
        validateInputText(props);
        // Native reads defaultValue once, at creation, and only without a value, so
        // only creation refuses one it could not take; a later one is ignored.
        if (props.value === undefined)
          boundedInput(
            "defaultValue",
            props.defaultValue,
            props.multiline !== undefined,
          );
      }
      validateRole(kind, props);
      const element = makeElement(kind, props);
      // The emitter's create must not throw: by then React has placed the element and
      // would later remove it, destroying a node native never had. These run after the
      // styles, so the error that wins is the one it was when create checked them.
      if (kind === "ActivityIndicator") validateIndicator(props);
      if (kind === "Stepper") validateStepper(props);
      validateStructure(kind, props);
      return element;
    },
    createTextInstance: (text: string, _root: RootNode, context: string) => {
      if (context !== "Text")
        throw new TypeError(
          `${context} cannot contain raw text; wrap strings and numbers in Text`,
        );
      // At render, so a boundary above it catches a refusal before anything commits.
      return makeRaw(boundedText(text, "Text"));
    },
    appendInitialChild: link,
    finalizeInitialChildren: returnFalse,
    shouldSetTextContent: returnFalse,
    prepareForCommit: () => null,
    resetAfterCommit: emitter.flush,
    appendChild: emitter.place,
    appendChildToContainer: emitter.place,
    insertBefore: emitter.place,
    insertInContainerBefore: emitter.place,
    removeChild: emitter.remove,
    removeChildFromContainer: emitter.remove,
    clearContainer: (container: ParentNode) => {
      while (container.first) emitter.remove(container, container.first);
    },
    commitUpdate: emitter.update,
    commitTextUpdate: (instance: RawNode, _old: string, text: string) =>
      emitter.updateText(instance, text),
    hideInstance: (instance: ChildNode) => emitter.visibility(instance, true),
    hideTextInstance: (instance: ChildNode) =>
      emitter.visibility(instance, true),
    unhideInstance: (instance: ChildNode) =>
      emitter.visibility(instance, false),
    unhideTextInstance: (instance: ChildNode) =>
      emitter.visibility(instance, false),
    detachDeletedInstance: doNothing,
    commitMount: doNothing,
    resetTextContent: doNothing,
    preparePortalMount: doNothing,
    prepareScopeUpdate: doNothing,
    getInstanceFromScope: () => null,
    scheduleTimeout: setTimeout,
    cancelTimeout: clearTimeout,
    noTimeout: -1,
    scheduleMicrotask: queueMicrotask,
    setCurrentUpdatePriority: (value: number) => {
      priority.current = value;
    },
    getCurrentUpdatePriority: () => priority.current,
    resolveUpdatePriority: () => priority.current || DefaultEventPriority,
    shouldAttemptEagerTransition: returnFalse,
    trackSchedulerEvent: doNothing,
    resolveEventType: () => null,
    resolveEventTimeStamp: () => -1.1,
    maySuspendCommit: returnFalse,
    maySuspendCommitOnUpdate: returnFalse,
    maySuspendCommitInSyncRender: returnFalse,
    preloadInstance: () => true,
    startSuspendingCommit: doNothing,
    suspendInstance: doNothing,
    suspendOnActiveViewTransition: doNothing,
    waitForCommitToBeReady: () => null,
    getSuspendedCommitReason: () => null,
    NotPendingTransition: null,
    HostTransitionContext: createContext(null),
    resetFormInstance: doNothing,
    bindToConsole: (_method: string, args: unknown[]) => () =>
      console.error(...args),
  };
  // React runs each of these with the element's fiber as its current one.
  if (process.env.NODE_ENV !== "production") {
    // A development React has it; a React of another release may not.
    if (typeof captureOwnerStack === "function")
      readOwnerStacksWith(captureOwnerStack);
    config.createInstance = withOwners(config.createInstance);
    config.createTextInstance = withOwners(config.createTextInstance);
    config.commitUpdate = withOwners(config.commitUpdate);
    config.commitTextUpdate = withOwners(config.commitTextUpdate);
  }
  return config;
}

/** Development only: whatever `run` throws carries the owner stack ({@link withOwnerStack}). */
function withOwners<Args extends unknown[], Result>(
  run: (...args: Args) => Result,
): (...args: Args) => Result {
  return (...args) => {
    try {
      return run(...args);
    } catch (error) {
      throw withOwnerStack(error);
    }
  };
}
