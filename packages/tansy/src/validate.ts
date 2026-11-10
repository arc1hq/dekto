import type { Batch } from "./protocol.js";
import { batchSchema } from "./protocol.schema.js";
/** Checks decoded plain data against the same schema that defines Batch. Version agreement is an apply/startup check. */
export function isBatch(value: unknown): value is Batch {
  return batchSchema.safeParse(value).success;
}
