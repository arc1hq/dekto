/** URL services for the sole startup window; unavailable until the native adapter ships. */
export const Linking = {
  /** Requests OS submission; a successful result would not guarantee page loading. */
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
  /** Queries policy/handler availability; currently rejects unavailable. */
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
