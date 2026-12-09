import { createRealm, type Realm } from "./realm.test-helper.js";

/**
 * Pieces of the small apps tests compile with `compile`, and the driver for apps that
 * expose `globalThis.api.mount` and `api.set`. Dev-only: nothing in the package entry
 * reaches this file.
 */

/**
 * Source of `class Boundary`, an error boundary that renders `fallback` (a JS
 * expression) once a child throws. The test source must have `Component`, `h` and
 * whatever `fallback` names in scope.
 */
export function boundarySource(fallback = 'h(Text, null, "fallback")'): string {
  return `class Boundary extends Component {
  state = { failed: false };
  static getDerivedStateFromError() { return { failed: true } }
  render() { return this.state.failed ? ${fallback} : this.props.children }
}`;
}

/**
 * Source of `class Boundary`, an error boundary that shows the thrown error as the
 * Text "fallback <error>". The test source must have `Component`, `h` and `Text` in
 * scope.
 */
export const REPORTING_BOUNDARY_SOURCE = `class Boundary extends Component {
  state = { failed: null };
  static getDerivedStateFromError(error) { return { failed: String(error) } }
  render() {
    return this.state.failed === null ? this.props.children : h(Text, null, "fallback " + this.state.failed);
  }
}`;

/** The API of a test app that mounts with one value and re-renders with the next. */
interface MountSetApi {
  mount(first: unknown): void;
  set(next: unknown): void;
}

/**
 * Runs `bundle` in a fresh realm, mounts it with `first`, then sets each of `next` in
 * turn, draining after every call.
 */
export function mountAndSet<Value>(
  bundle: string,
  first: Value,
  ...next: Value[]
): Realm {
  return mountAndSetIn(createRealm(bundle), first, ...next);
}

/** {@link mountAndSet} in `realm`, which the caller built with options of its own. */
export function mountAndSetIn<Value>(
  realm: Realm,
  first: Value,
  ...next: Value[]
): Realm {
  const api = realm.globals.api as MountSetApi;
  api.mount(first);
  realm.drain();
  for (const value of next) {
    api.set(value);
    realm.drain();
  }
  return realm;
}

/** The message of what the realm reported; its errors come from another realm. */
export function reportedMessage(reported: unknown): string {
  return typeof reported === "object" && reported !== null
    ? String(Reflect.get(reported, "message"))
    : String(reported);
}
