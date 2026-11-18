function unsupported(): never {
  throw new Error("Tansy does not support view transitions or fragment refs");
}

/**
 * The view transition and fragment-ref entry points, which no support flag turns off,
 * so they fail explicitly. Every other reconciler hook Tansy does not implement is left
 * out of the config: its support flag disables it, and the reconciler reads each hook
 * once as `$$$config.name`, so an absent key is read as `undefined`. HOST_CONFIG.md
 * lists those hooks; host-config.test.ts checks the list against the reconciler.
 */
export const disabledHostConfig = {
  addViewTransitionFinishedListener: unsupported,
  applyViewTransitionName: unsupported,
  cancelRootViewTransitionName: unsupported,
  cancelViewTransitionName: unsupported,
  cloneRootViewTransitionContainer: unsupported,
  commitNewChildToFragmentInstance: unsupported,
  createFragmentInstance: unsupported,
  createViewTransitionInstance: unsupported,
  deleteChildFromFragmentInstance: unsupported,
  hasInstanceAffectedParent: unsupported,
  hasInstanceChanged: unsupported,
  measureClonedInstance: unsupported,
  measureInstance: unsupported,
  removeRootViewTransitionClone: unsupported,
  restoreRootViewTransitionName: unsupported,
  restoreViewTransitionName: unsupported,
  startViewTransition: unsupported,
  stopViewTransition: unsupported,
  updateFragmentInstanceFiber: unsupported,
  wasInstanceInViewport: unsupported,
};
