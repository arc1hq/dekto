/** What the registry uses of react-refresh 0.19.0, whose package has no types. */
declare module "react-refresh" {
  /** One component over all its versions; every version of it has the same one. */
  interface Family {
    current: unknown;
  }

  /** Signs `type` when it has a `key`, and gives `type` back. A component calls it bare. */
  export type Signature = <Type>(
    type?: Type,
    key?: string,
    forceReset?: boolean,
    getCustomHooks?: () => unknown[],
  ) => Type | undefined;

  /** Makes `target.__REACT_DEVTOOLS_GLOBAL_HOOK__` a hook that takes a renderer's refresh functions. */
  export function injectIntoGlobalHook(target: {
    __REACT_DEVTOOLS_GLOBAL_HOOK__?: object;
  }): void;
  export function createSignatureFunctionForTransform(): Signature;
  /** Does nothing if `type` is no function and no object, or has a family. */
  export function register(type: unknown, id: string): void;
  export function getFamilyByType(type: unknown): Family | undefined;
  export function getFamilyByID(id: string): Family | undefined;
  export function isLikelyComponentType(type: unknown): boolean;
  /**
   * Renders again, before it returns, what uses a type registered since the last call for a
   * family that had one. Does nothing if there is none.
   */
  export function performReactRefresh(): void;
}
