import type { BuildResult, Plugin } from "esbuild";
export function hostDefines(production: boolean): Record<string, string>;
export function bundle(options: {
  entry: string;
  outfile: string;
  production?: boolean;
  write?: boolean;
}): Promise<BuildResult>;

export function hostPlugins(): Plugin[];
export function patchReconciler(source: string): string;
export const RECONCILER_PATCH_BASE: string;
