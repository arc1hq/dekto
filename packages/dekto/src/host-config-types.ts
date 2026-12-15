import type {
  ChildNode,
  HostProps,
  link,
  ParentNode,
  RawNode,
  RootNode,
} from "./shadow-tree.js";
/** Supported 0.34.0 hooks, audited against both installed bundles. */
export interface SupportedHostConfig {
  rendererVersion: string;
  rendererPackageName: string;
  isPrimaryRenderer: boolean;
  supportsMutation: boolean;
  supportsPersistence: boolean;
  supportsHydration: boolean;
  supportsResources: boolean;
  supportsSingletons: boolean;
  supportsTestSelectors: boolean;
  warnsIfNotActing: boolean;
  supportsMicrotasks: boolean;
  getRootHostContext: () => string;
  getChildHostContext: (_context: string, type: string) => string;
  getPublicInstance: (
    instance: import("./shadow-tree.js").ElementNode,
  ) =>
    | import("./focus-props.js").ViewHandle
    | import("./components.js").ScrollViewHandle;
  createInstance: (
    type: string,
    props: HostProps,
    _root: RootNode,
    context: string,
  ) => import("./shadow-tree.js").ElementNode;
  createTextInstance: (
    text: string,
    _root: RootNode,
    context: string,
  ) => RawNode;
  appendInitialChild: typeof link;
  finalizeInitialChildren: () => boolean;
  shouldSetTextContent: () => boolean;
  prepareForCommit: () => null;
  resetAfterCommit: () => void;
  appendChild: (
    parent: ParentNode,
    child: ChildNode,
    before?: ChildNode | null,
  ) => void;
  appendChildToContainer: (
    parent: ParentNode,
    child: ChildNode,
    before?: ChildNode | null,
  ) => void;
  insertBefore: (
    parent: ParentNode,
    child: ChildNode,
    before?: ChildNode | null,
  ) => void;
  insertInContainerBefore: (
    parent: ParentNode,
    child: ChildNode,
    before?: ChildNode | null,
  ) => void;
  removeChild: (_parent: ParentNode, child: ChildNode) => void;
  removeChildFromContainer: (_parent: ParentNode, child: ChildNode) => void;
  clearContainer: (container: ParentNode) => void;
  commitUpdate: (
    instance: import("./shadow-tree.js").ElementNode,
    _type: string,
    _old: HostProps,
    props: HostProps,
  ) => void;
  commitTextUpdate: (instance: RawNode, _old: string, text: string) => void;
  hideInstance: (instance: ChildNode) => void;
  hideTextInstance: (instance: ChildNode) => void;
  unhideInstance: (instance: ChildNode) => void;
  unhideTextInstance: (instance: ChildNode) => void;
  detachDeletedInstance: () => void;
  commitMount: () => void;
  resetTextContent: () => void;
  preparePortalMount: () => void;
  prepareScopeUpdate: () => void;
  getInstanceFromScope: () => null;
  scheduleTimeout: typeof setTimeout;
  cancelTimeout: typeof clearTimeout;
  noTimeout: number;
  scheduleMicrotask: typeof queueMicrotask;
  setCurrentUpdatePriority: (value: number) => void;
  getCurrentUpdatePriority: () => number;
  resolveUpdatePriority: () => number;
  shouldAttemptEagerTransition: () => boolean;
  trackSchedulerEvent: () => void;
  resolveEventType: () => null;
  resolveEventTimeStamp: () => number;
  maySuspendCommit: () => boolean;
  maySuspendCommitOnUpdate: () => boolean;
  maySuspendCommitInSyncRender: () => boolean;
  preloadInstance: () => boolean;
  startSuspendingCommit: () => void;
  suspendInstance: () => void;
  suspendOnActiveViewTransition: () => void;
  waitForCommitToBeReady: () => null;
  getSuspendedCommitReason: () => null;
  NotPendingTransition: null;
  HostTransitionContext: import("react").Context<null>;
  resetFormInstance: () => void;
  bindToConsole: (_method: string, args: unknown[]) => () => void;
}
