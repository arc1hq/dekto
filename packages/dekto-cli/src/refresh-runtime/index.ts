import type { Registry } from "./contract.js";
import { createRegistry } from "./registry.js";

declare global {
  var __dektoHot: Registry | undefined;
}

// Not a new one for a full script in an engine that has one: it knows the running modules.
globalThis.__dektoHot ??= createRegistry();
