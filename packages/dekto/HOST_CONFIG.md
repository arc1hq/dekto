# Reconciler 0.34.0 host-config audit

Audited the installed development, production and profiling bundles. All three read the same 165 properties, each once as `$$$config.name`, with no `in` check, spread or key enumeration. This table is exhaustive. Family hooks listed as undefined are deliberately disabled by the corresponding support flag and left out of the config, which the reconciler reads as undefined; they are never called in mutation mode. View transition and fragment-ref entry points throw a developer error because this reconciler has no global support flag for those opt-in APIs. `suspendOnActiveViewTransition` is an unconditional suspension coordination probe and therefore a no-op even without view transitions.

| Property                                         | Implementation or disablement                                                                  |
| ------------------------------------------------ | ---------------------------------------------------------------------------------------------- |
| `HostTransitionContext`                          | Implemented: HostTransitionContext: createContext(null),                                       |
| `NotPendingTransition`                           | Implemented: NotPendingTransition: null,                                                       |
| `acquireResource`                                | Disabled: undefined; guarded family or unused compatibility property                           |
| `acquireSingletonInstance`                       | Disabled: undefined; guarded family or unused compatibility property                           |
| `addViewTransitionFinishedListener`              | Disabled: throws on unsupported view transition / fragment-ref API                             |
| `appendChild`                                    | Implemented: appendChild: emitter.place,                                                       |
| `appendChildToContainer`                         | Implemented: appendChildToContainer: emitter.place,                                            |
| `appendChildToContainerChildSet`                 | Disabled: undefined; guarded family or unused compatibility property                           |
| `appendInitialChild`                             | Implemented: appendInitialChild: link,                                                         |
| `applyViewTransitionName`                        | Disabled: throws on unsupported view transition / fragment-ref API                             |
| `beforeActiveInstanceBlur`                       | Disabled: undefined; guarded family or unused compatibility property                           |
| `bindToConsole`                                  | Implemented: bindToConsole: (_method: string, args: unknown[]) => () =>                        |
| `canHydrateActivityInstance`                     | Disabled: undefined; guarded family or unused compatibility property                           |
| `canHydrateFormStateMarker`                      | Disabled: undefined; guarded family or unused compatibility property                           |
| `canHydrateInstance`                             | Disabled: undefined; guarded family or unused compatibility property                           |
| `canHydrateSuspenseInstance`                     | Disabled: undefined; guarded family or unused compatibility property                           |
| `canHydrateTextInstance`                         | Disabled: undefined; guarded family or unused compatibility property                           |
| `cancelRootViewTransitionName`                   | Disabled: throws on unsupported view transition / fragment-ref API                             |
| `cancelTimeout`                                  | Implemented: cancelTimeout: clearTimeout,                                                      |
| `cancelViewTransitionName`                       | Disabled: throws on unsupported view transition / fragment-ref API                             |
| `clearActivityBoundary`                          | Disabled: undefined; guarded family or unused compatibility property                           |
| `clearActivityBoundaryFromContainer`             | Disabled: undefined; guarded family or unused compatibility property                           |
| `clearContainer`                                 | Implemented: clearContainer: (container: Node) => {                                            |
| `clearSuspenseBoundary`                          | Disabled: undefined; guarded family or unused compatibility property                           |
| `clearSuspenseBoundaryFromContainer`             | Disabled: undefined; guarded family or unused compatibility property                           |
| `cloneHiddenInstance`                            | Disabled: undefined; guarded family or unused compatibility property                           |
| `cloneHiddenTextInstance`                        | Disabled: undefined; guarded family or unused compatibility property                           |
| `cloneInstance`                                  | Disabled: undefined; guarded family or unused compatibility property                           |
| `cloneMutableInstance`                           | Disabled: undefined; guarded family or unused compatibility property                           |
| `cloneMutableTextInstance`                       | Disabled: undefined; guarded family or unused compatibility property                           |
| `cloneRootViewTransitionContainer`               | Disabled: throws on unsupported view transition / fragment-ref API                             |
| `commitHydratedActivityInstance`                 | Disabled: undefined; guarded family or unused compatibility property                           |
| `commitHydratedContainer`                        | Disabled: undefined; guarded family or unused compatibility property                           |
| `commitHydratedInstance`                         | Disabled: undefined; guarded family or unused compatibility property                           |
| `commitHydratedSuspenseInstance`                 | Disabled: undefined; guarded family or unused compatibility property                           |
| `commitMount`                                    | Implemented: commitMount: doNothing,                                                           |
| `commitNewChildToFragmentInstance`               | Disabled: throws on unsupported view transition / fragment-ref API                             |
| `commitTextUpdate`                               | Implemented: commitTextUpdate: emitter.updateText (via host-config.ts adapter)                 |
| `commitUpdate`                                   | Implemented: commitUpdate: emitter.update,                                                     |
| `createContainerChildSet`                        | Disabled: undefined; guarded family or unused compatibility property                           |
| `createFragmentInstance`                         | Disabled: throws on unsupported view transition / fragment-ref API                             |
| `createHoistableInstance`                        | Disabled: undefined; guarded family or unused compatibility property                           |
| `createInstance`                                 | Implemented: createInstance: (                                                                 |
| `createTextInstance`                             | Implemented: createTextInstance: (text, root: RootNode, context) => makeRaw(text)              |
| `createViewTransitionInstance`                   | Disabled: throws on unsupported view transition / fragment-ref API                             |
| `deleteChildFromFragmentInstance`                | Disabled: throws on unsupported view transition / fragment-ref API                             |
| `describeHydratableInstanceForDevWarnings`       | Disabled: undefined; guarded family or unused compatibility property                           |
| `detachDeletedInstance`                          | Implemented: detachDeletedInstance: doNothing,                                                 |
| `diffHydratedPropsForDevWarnings`                | Disabled: undefined; guarded family or unused compatibility property                           |
| `diffHydratedTextForDevWarnings`                 | Disabled: undefined; guarded family or unused compatibility property                           |
| `extraDevToolsConfig`                            | Disabled: undefined; guarded family or unused compatibility property                           |
| `finalizeContainerChildren`                      | Disabled: undefined; guarded family or unused compatibility property                           |
| `finalizeHydratedChildren`                       | Disabled: undefined; guarded family or unused compatibility property                           |
| `finalizeInitialChildren`                        | Implemented: finalizeInitialChildren: returnFalse,                                             |
| `findFiberRoot`                                  | Disabled: undefined; guarded family or unused compatibility property                           |
| `flushHydrationEvents`                           | Disabled: undefined; guarded family or unused compatibility property                           |
| `getBoundingRect`                                | Disabled: undefined; guarded family or unused compatibility property                           |
| `getChildHostContext`                            | Implemented: getChildHostContext: (_context: string, type: string) =>                          |
| `getCurrentGestureOffset`                        | Disabled: undefined; guarded family or unused compatibility property                           |
| `getCurrentUpdatePriority`                       | Implemented: getCurrentUpdatePriority: () => priority.current,                                 |
| `getFirstHydratableChild`                        | Disabled: undefined; guarded family or unused compatibility property                           |
| `getFirstHydratableChildWithinActivityInstance`  | Disabled: undefined; guarded family or unused compatibility property                           |
| `getFirstHydratableChildWithinContainer`         | Disabled: undefined; guarded family or unused compatibility property                           |
| `getFirstHydratableChildWithinSingleton`         | Disabled: undefined; guarded family or unused compatibility property                           |
| `getFirstHydratableChildWithinSuspenseInstance`  | Disabled: undefined; guarded family or unused compatibility property                           |
| `getHoistableRoot`                               | Disabled: undefined; guarded family or unused compatibility property                           |
| `getInstanceFromNode`                            | Disabled: undefined; guarded family or unused compatibility property                           |
| `getInstanceFromScope`                           | Implemented: getInstanceFromScope: () => null,                                                 |
| `getNextHydratableInstanceAfterActivityInstance` | Disabled: undefined; guarded family or unused compatibility property                           |
| `getNextHydratableInstanceAfterSuspenseInstance` | Disabled: undefined; guarded family or unused compatibility property                           |
| `getNextHydratableSibling`                       | Disabled: undefined; guarded family or unused compatibility property                           |
| `getNextHydratableSiblingAfterSingleton`         | Disabled: undefined; guarded family or unused compatibility property                           |
| `getPublicInstance`                              | Implemented: getPublicInstance: emitter.handleOf,                                              |
| `getResource`                                    | Disabled: undefined; guarded family or unused compatibility property                           |
| `getRootHostContext`                             | Implemented: getRootHostContext: () => "Root",                                                 |
| `getSuspendedCommitReason`                       | Implemented: getSuspendedCommitReason: () => null,                                             |
| `getSuspenseInstanceFallbackErrorDetails`        | Disabled: undefined; guarded family or unused compatibility property                           |
| `getTextContent`                                 | Disabled: undefined; guarded family or unused compatibility property                           |
| `hasInstanceAffectedParent`                      | Disabled: throws on unsupported view transition / fragment-ref API                             |
| `hasInstanceChanged`                             | Disabled: throws on unsupported view transition / fragment-ref API                             |
| `hideDehydratedBoundary`                         | Disabled: undefined; guarded family or unused compatibility property                           |
| `hideInstance`                                   | Implemented: hideInstance: (instance: ChildNode) => emitter.visibility(instance, true),        |
| `hideTextInstance`                               | Implemented: hideTextInstance: (instance: ChildNode) => emitter.visibility(instance, true),    |
| `hydrateActivityInstance`                        | Disabled: undefined; guarded family or unused compatibility property                           |
| `hydrateHoistable`                               | Disabled: undefined; guarded family or unused compatibility property                           |
| `hydrateInstance`                                | Disabled: undefined; guarded family or unused compatibility property                           |
| `hydrateSuspenseInstance`                        | Disabled: undefined; guarded family or unused compatibility property                           |
| `hydrateTextInstance`                            | Disabled: undefined; guarded family or unused compatibility property                           |
| `insertBefore`                                   | Implemented: insertBefore: emitter.place,                                                      |
| `insertInContainerBefore`                        | Implemented: insertInContainerBefore: emitter.place,                                           |
| `isFormStateMarkerMatching`                      | Disabled: undefined; guarded family or unused compatibility property                           |
| `isHiddenSubtree`                                | Disabled: undefined; guarded family or unused compatibility property                           |
| `isHostHoistableType`                            | Disabled: undefined; guarded family or unused compatibility property                           |
| `isHostSingletonType`                            | Disabled: undefined; guarded family or unused compatibility property                           |
| `isPrimaryRenderer`                              | Implemented: isPrimaryRenderer: true,                                                          |
| `isSingletonScope`                               | Disabled: undefined; guarded family or unused compatibility property                           |
| `isSuspenseInstanceFallback`                     | Disabled: undefined; guarded family or unused compatibility property                           |
| `isSuspenseInstancePending`                      | Disabled: undefined; guarded family or unused compatibility property                           |
| `matchAccessibilityRole`                         | Disabled: undefined; guarded family or unused compatibility property                           |
| `mayResourceSuspendCommit`                       | Disabled: undefined; guarded family or unused compatibility property                           |
| `maySuspendCommit`                               | Implemented: maySuspendCommit: returnFalse,                                                    |
| `maySuspendCommitInSyncRender`                   | Implemented: maySuspendCommitInSyncRender: returnFalse,                                        |
| `maySuspendCommitOnUpdate`                       | Implemented: maySuspendCommitOnUpdate: returnFalse,                                            |
| `measureClonedInstance`                          | Disabled: throws on unsupported view transition / fragment-ref API                             |
| `measureInstance`                                | Disabled: throws on unsupported view transition / fragment-ref API                             |
| `mountHoistable`                                 | Disabled: undefined; guarded family or unused compatibility property                           |
| `noTimeout`                                      | Implemented: noTimeout: -1,                                                                    |
| `preloadInstance`                                | Implemented: preloadInstance: () => true,                                                      |
| `preloadResource`                                | Disabled: undefined; guarded family or unused compatibility property                           |
| `prepareForCommit`                               | Implemented: prepareForCommit: () => null,                                                     |
| `preparePortalMount`                             | Implemented: preparePortalMount: doNothing,                                                    |
| `prepareScopeUpdate`                             | Implemented: prepareScopeUpdate: doNothing,                                                    |
| `prepareToCommitHoistables`                      | Disabled: undefined; guarded family or unused compatibility property                           |
| `registerSuspenseInstanceRetry`                  | Disabled: undefined; guarded family or unused compatibility property                           |
| `releaseResource`                                | Disabled: undefined; guarded family or unused compatibility property                           |
| `releaseSingletonInstance`                       | Disabled: undefined; guarded family or unused compatibility property                           |
| `removeChild`                                    | Implemented: removeChild: emitter.remove,                                                      |
| `removeChildFromContainer`                       | Implemented: removeChildFromContainer: emitter.remove,                                         |
| `removeRootViewTransitionClone`                  | Disabled: throws on unsupported view transition / fragment-ref API                             |
| `rendererPackageName`                            | Implemented: rendererPackageName: "@dekto/core",                                               |
| `rendererVersion`                                | Implemented: rendererVersion: "0.0.2",                                                         |
| `replaceContainerChildren`                       | Disabled: undefined; guarded family or unused compatibility property                           |
| `requestPostPaintCallback`                       | Disabled: undefined; guarded family or unused compatibility property                           |
| `resetAfterCommit`                               | Implemented: resetAfterCommit: emitter.flush,                                                  |
| `resetFormInstance`                              | Implemented: resetFormInstance: doNothing,                                                     |
| `resetTextContent`                               | Implemented: resetTextContent: doNothing,                                                      |
| `resolveEventTimeStamp`                          | Implemented: resolveEventTimeStamp: () => -1.1,                                                |
| `resolveEventType`                               | Implemented: resolveEventType: () => null,                                                     |
| `resolveSingletonInstance`                       | Disabled: undefined; guarded family or unused compatibility property                           |
| `resolveUpdatePriority`                          | Implemented: resolveUpdatePriority: () => priority.current \|\| DefaultEventPriority,          |
| `restoreRootViewTransitionName`                  | Disabled: throws on unsupported view transition / fragment-ref API                             |
| `restoreViewTransitionName`                      | Disabled: throws on unsupported view transition / fragment-ref API                             |
| `scheduleMicrotask`                              | Implemented: scheduleMicrotask: queueMicrotask,                                                |
| `scheduleTimeout`                                | Implemented: scheduleTimeout: setTimeout,                                                      |
| `setCurrentUpdatePriority`                       | Implemented: setCurrentUpdatePriority: (value: number) => {                                    |
| `setFocusIfFocusable`                            | Disabled: undefined; guarded family or unused compatibility property                           |
| `setupIntersectionObserver`                      | Disabled: undefined; guarded family or unused compatibility property                           |
| `shouldAttemptEagerTransition`                   | Implemented: shouldAttemptEagerTransition: returnFalse,                                        |
| `shouldDeleteUnhydratedTailInstances`            | Disabled: undefined; guarded family or unused compatibility property                           |
| `shouldSetTextContent`                           | Implemented: shouldSetTextContent: returnFalse,                                                |
| `startGestureTransition`                         | Disabled: undefined; guarded family or unused compatibility property                           |
| `startSuspendingCommit`                          | Implemented: startSuspendingCommit: doNothing,                                                 |
| `startViewTransition`                            | Disabled: throws on unsupported view transition / fragment-ref API                             |
| `stopViewTransition`                             | Disabled: throws on unsupported view transition / fragment-ref API                             |
| `supportsHydration`                              | Implemented: supportsHydration: false,                                                         |
| `supportsMicrotasks`                             | Implemented: supportsMicrotasks: true,                                                         |
| `supportsMutation`                               | Implemented: supportsMutation: true,                                                           |
| `supportsPersistence`                            | Implemented: supportsPersistence: false,                                                       |
| `supportsResources`                              | Implemented: supportsResources: false,                                                         |
| `supportsSingletons`                             | Implemented: supportsSingletons: false,                                                        |
| `supportsTestSelectors`                          | Implemented: supportsTestSelectors: false,                                                     |
| `suspendInstance`                                | Implemented: suspendInstance: doNothing,                                                       |
| `suspendOnActiveViewTransition`                  | Implemented: suspendOnActiveViewTransition: doNothing,                                         |
| `suspendResource`                                | Disabled: undefined; guarded family or unused compatibility property                           |
| `trackSchedulerEvent`                            | Implemented: trackSchedulerEvent: doNothing,                                                   |
| `unhideDehydratedBoundary`                       | Disabled: undefined; guarded family or unused compatibility property                           |
| `unhideInstance`                                 | Implemented: unhideInstance: (instance: ChildNode) => emitter.visibility(instance, false),     |
| `unhideTextInstance`                             | Implemented: unhideTextInstance: (instance: ChildNode) => emitter.visibility(instance, false), |
| `unmountHoistable`                               | Disabled: undefined; guarded family or unused compatibility property                           |
| `updateFragmentInstanceFiber`                    | Disabled: throws on unsupported view transition / fragment-ref API                             |
| `validateHydratableInstance`                     | Disabled: undefined; guarded family or unused compatibility property                           |
| `validateHydratableTextInstance`                 | Disabled: undefined; guarded family or unused compatibility property                           |
| `waitForCommitToBeReady`                         | Implemented: waitForCommitToBeReady: () => null,                                               |
| `warnsIfNotActing`                               | Implemented: warnsIfNotActing: false,                                                          |
| `wasInstanceInViewport`                          | Disabled: throws on unsupported view transition / fragment-ref API                             |

`resetAfterCommit` follows `commitMutationEffectsOnFiber` in `flushMutationEffects`; React invokes it for deletion-only commits and root unmount too. Passive `detachDeletedInstance` runs after that flush and emits nothing. React placement reinserts existing instances without calling removeChild; place therefore explicitly detaches an already attached instance. React removal means deletion, and removes the outer host root only.

Protocol v4: hidden elements remain attached and receive a hidden-prop patch.
Raw text hides by emitting an empty string and reveals its latest stored string;
updates while hidden change only that stored string. No sibling reconciliation runs
in resetAfterCommit. Mutation hooks emit directly into the single commit batch.
getPublicInstance returns a handle with focus, blur and isFocused, never an internal node.
React calls it for host components only, when it attaches a ref. The handle holds the
element's ID and not its instance, so one the app keeps after unmount keeps no removed
element alive.

In both installed cjs/react-reconciler.development.js and production.js,
getHostSibling skips Placement (flag 2) nodes and composite subtrees being placed,
and skips portals. insertOrAppendPlacementNode[IntoContainer] uses that stable
host anchor. With hydration, singletons and persistence disabled, and hidden
nodes retained, it is attached to the same parent. The emitter checks that
invariant before emitting insert. Moves emit remove followed by insert/append.

commitMutationEffectsOnFiber calls commitTextUpdate before hideOrUnhideAllChildren uses
hideTextInstance/unhideTextInstance; unhide also receives memoizedProps. Stored
text therefore remains current. hideOrUnhideAllChildren visits outer host nodes
and skips already hidden nested Offscreen trees.

flushSyncFromReconciler forces discrete priority and flushes sync work in finally
in both bundles. batchedUpdates simply invokes fn(a); concurrent roots already
batch. Continuous/default handlers run directly with current priority set and
restored in finally. No synchronous flush runs for those classes.
