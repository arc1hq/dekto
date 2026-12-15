import { type DektoError, isDektoError } from "./index.js";

/** What an app's `catch` does with the error. */
export function explain(error: unknown): string {
  // @ts-expect-error: before the guard nothing is known of it.
  error.code;
  if (!isDektoError(error)) return String(error);
  const known: DektoError = error;
  // @ts-expect-error: the codes are a closed set, so a misspelt one does not compile.
  if (error.code === "conect") return "never";
  // @ts-expect-error: native writes the code.
  error.code = "connect";
  switch (known.code) {
    case "connect":
      return "Nobody answers.";
    case "storage_full":
      return "The storage is full.";
    case "module_failed":
      return known.reason ?? known.message;
    default:
      return known.message;
  }
}
