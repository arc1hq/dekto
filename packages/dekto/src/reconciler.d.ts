/** Local signatures verified against 0.34.0's bundles, not DefinitelyTyped. */
declare module "react-reconciler" {
  import type { ReactNode } from "react";

  interface FiberRoot {
    readonly _opaqueRoot?: never;
  }
  interface Reconciler {
    createContainer(
      container: unknown,
      tag: number,
      hydration: null,
      strict: boolean,
      concurrent: null,
      prefix: string,
      uncaught: (error: unknown, info: unknown) => void,
      caught: (error: unknown, info: unknown) => void,
      recoverable: (error: unknown, info: unknown) => void,
      indicator: null,
    ): FiberRoot;
    updateContainer(
      element: ReactNode,
      root: FiberRoot,
      parent: null,
      callback: null,
    ): void;
    flushSyncFromReconciler<T>(callback: () => T): T;
    createPortal(
      children: ReactNode,
      container: unknown,
      implementation: null,
      key?: string | null,
    ): ReactNode;
    flushPassiveEffects(): boolean;
    /** Calls the build's `__REACT_DEVTOOLS_GLOBAL_HOOK__`; false when it has none. */
    injectIntoDevTools(): boolean;
  }
  export default function reconciler(
    config: import("./host-config-types.js").SupportedHostConfig,
  ): Reconciler;
}
declare module "react-reconciler/constants.js" {
  export const ConcurrentRoot: number;
  export const DiscreteEventPriority: number;
  export const ContinuousEventPriority: number;
  export const DefaultEventPriority: number;
  export const NoEventPriority: number;
}
