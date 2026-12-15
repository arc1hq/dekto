// Writes dist/chat.js, the production bundle `pnpm chat` runs.
import { fileURLToPath } from "node:url";
import { bundle } from "../../scripts/bundle.mjs";

await bundle({
  entry: fileURLToPath(new URL("src/index.tsx", import.meta.url)),
  outfile: fileURLToPath(new URL("dist/chat.js", import.meta.url)),
  production: true,
});
