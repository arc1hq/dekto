/** URL services for the sole startup window; macOS only, other platforms reject `unavailable`. See docs/host-apis.md. */
export const Linking = {
  /** Resolves once the OS accepts the URL (rejects `open_failed` on refusal); it does not guarantee page loading. */
  async openURL(url: string): Promise<void> {
    const host = globalThis.__tansy;
    const root = host.startup.roots[0];
    if (host.startup.roots.length !== 1 || root === undefined)
      throw Object.defineProperty(
        new Error("Linking requires one native root"),
        "code",
        {
          value: "invalid_root",
          enumerable: true,
          writable: true,
          configurable: true,
        },
      );
    return host.linking({ root, op: "open_url", url });
  },
  /** Resolves whether native policy permits the URL and an OS handler is discoverable; opens nothing. */
  async canOpenURL(url: string): Promise<boolean> {
    const host = globalThis.__tansy;
    const root = host.startup.roots[0];
    if (host.startup.roots.length !== 1 || root === undefined)
      throw Object.defineProperty(
        new Error("Linking requires one native root"),
        "code",
        {
          value: "invalid_root",
          enumerable: true,
          writable: true,
          configurable: true,
        },
      );
    return host.linking({ root, op: "can_open_url", url });
  },
};
