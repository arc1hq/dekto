import type { ServiceHost } from "./host.js";
import type { RealmRecords } from "./realm.test-helper.js";

/**
 * A fake of the engine's quit listener (host interface 10), the prelude's part included, for
 * tests of `useQuitRequest` and of an app that uses it. Dev-only: nothing in the package
 * entry reaches this file.
 */

/** One `__dekto.quitRequests` call. */
export interface QuitDeclaration {
  /** Whether the bundle set a listener; false when it took it away. */
  readonly listening: boolean;
  /**
   * The batches committed before it. A React commit runs in one task and ends in its batch,
   * so two calls of one commit that changes a host node name the same number.
   */
  readonly batches: number;
}

/** What one question ended in: the answer native gets, with the error that made it false. */
export interface QuitAnswer {
  readonly quit: boolean;
  readonly error?: unknown;
}

export interface QuitHost {
  /** The member, for a realm's `services`. */
  readonly services: (
    records: RealmRecords,
  ) => Required<Pick<ServiceHost, "quitRequests">>;
  /** Every call the bundle made, in order. */
  readonly declarations: readonly QuitDeclaration[];
  /** Whether the bundle has a listener; without one native quits without a question. */
  listening(): boolean;
  /**
   * Asks the bundle as the prelude does (`askToQuit` in crates/dekto-js/src/host.js): only
   * `true` quits, and a throw or a rejection keeps the app open. Throws when the bundle has
   * no listener, since native asks nothing then.
   */
  ask(): Promise<QuitAnswer>;
}

/** A fake quit listener slot, empty until the bundle fills it. */
export function quitHost(): QuitHost {
  const declarations: QuitDeclaration[] = [];
  let listener: (() => unknown) | null = null;
  return {
    services: ({ batches }) => ({
      quitRequests(next) {
        listener = next;
        declarations.push({
          listening: next !== null,
          batches: batches.length,
        });
      },
    }),
    declarations,
    listening: () => listener !== null,
    async ask() {
      if (listener === null) throw new Error("The bundle has no quit listener");
      try {
        return { quit: (await listener()) === true };
      } catch (error) {
        return { quit: false, error };
      }
    },
  };
}
