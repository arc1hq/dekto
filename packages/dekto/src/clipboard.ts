/** Explicit clipboard service for the sole startup window; independent of native Edit commands. */
export const Clipboard = {
  /** Reads remain unavailable until a bounded native reader is approved. */
  async getString(): Promise<string> {
    const host = globalThis.__dekto;
    const root = host.startup.roots[0];
    if (host.startup.roots.length !== 1 || root === undefined)
      throw Object.defineProperty(
        new Error("Clipboard requires one native root"),
        "code",
        {
          value: "invalid_root",
          enumerable: true,
          writable: true,
          configurable: true,
        },
      );
    return host.clipboard({ root, op: "get_string" });
  },
  /** Submits at most 1 MiB of UTF-8 text; success does not guarantee persistence. */
  async setString(text: string): Promise<void> {
    const host = globalThis.__dekto;
    const root = host.startup.roots[0];
    if (host.startup.roots.length !== 1 || root === undefined)
      throw Object.defineProperty(
        new Error("Clipboard requires one native root"),
        "code",
        {
          value: "invalid_root",
          enumerable: true,
          writable: true,
          configurable: true,
        },
      );
    return host.clipboard({ root, op: "set_string", text });
  },
};
