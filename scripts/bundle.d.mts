import type { BuildResult, Plugin } from "esbuild";
export function hostDefines(production: boolean): Record<string, string>;
export function bundle(options: {
  entry: string;
  outfile: string;
  production?: boolean;
  write?: boolean;
}): Promise<BuildResult>;

export function hostPlugins(): Plugin[];
