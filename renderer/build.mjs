// Bundles the chat renderer into ../assets, which the Rust binary embeds.
// Run `npm install && npm run build` in this directory after changing sources.
import { build } from "esbuild";
import { cp, mkdir, readdir, readFile, rm, unlink, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const out = join(here, "..", "assets");

await rm(out, { recursive: true, force: true });
await mkdir(join(out, "vendor", "fonts"), { recursive: true });

await build({
  entryPoints: [join(here, "src", "app.js")],
  bundle: true,
  minify: true,
  format: "iife",
  target: ["safari16"],
  outfile: join(out, "renderer.js"),
  legalComments: "none",
});

await cp(join(here, "src", "index.html"), join(out, "index.html"));
const styleParts = [
  "theme.css",
  "layout.css",
  "orb.css",
  "messages.css",
  "markdown.css",
  "code.css",
  "extras.css",
];
const styles = await Promise.all(
  styleParts.map((file) =>
    readFile(join(here, "src", "styles", file), "utf8"),
  ),
);
await writeFile(join(out, "style.css"), styles.join(""));
await cp(
  join(here, "node_modules", "katex", "dist", "katex.min.css"),
  join(out, "vendor", "katex.min.css"),
);
await cp(
  join(here, "node_modules", "katex", "dist", "fonts"),
  join(out, "vendor", "fonts"),
  { recursive: true },
);

// WebKit supports woff2; drop the redundant ttf/woff fallbacks.
const fontDir = join(out, "vendor", "fonts");
for (const file of await readdir(fontDir)) {
  if (!file.endsWith(".woff2")) await unlink(join(fontDir, file));
}

console.log("renderer built into", out);
