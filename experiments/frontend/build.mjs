import { build } from "esbuild";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { gzipSync, brotliCompressSync } from "node:zlib";

const candidates = { vanilla: "src/vanilla.ts", preact: "src/preact.tsx", lit: "src/lit.ts" };
await mkdir("dist", { recursive: true });
const sizes = bytes => ({ raw: bytes.length, gzip: gzipSync(bytes, { level: 9 }).length, brotli: brotliCompressSync(bytes).length });
const evidence = { css: sizes(await readFile("src/style.css")), candidates: {} };

for (const [name, entry] of Object.entries(candidates)) {
  const outfile = `dist/${name}.js`;
  const result = await build({
    entryPoints: [entry], outfile, bundle: true, minify: true, metafile: true,
    platform: "browser", format: "iife", target: "es2022", charset: "utf8",
    legalComments: "eof", sourcemap: false, splitting: false,
    define: { "process.env.NODE_ENV": '"production"' },
  });
  const output = result.metafile.outputs[outfile];
  if (output.imports.length) throw new Error(`${name}: output requires another module`);
  const runtime = {};
  for (const [input, meta] of Object.entries(output.inputs)) {
    if (!input.startsWith("node_modules/") || !meta.bytesInOutput) continue;
    const parts = input.slice("node_modules/".length).split("/");
    const pkg = parts[0].startsWith("@") ? parts.slice(0, 2).join("/") : parts[0];
    runtime[pkg] = (runtime[pkg] || 0) + meta.bytesInOutput;
  }
  evidence.candidates[name] = {
    js: sizes(await readFile(outfile)),
    runtimePackages: runtime,
    sourceNonblankLines: (await readFile(entry, "utf8")).split(/\r?\n/).filter(line => line.trim()).length,
  };
}
await writeFile("dist/style.css", await readFile("src/style.css"));
await writeFile("dist/build-evidence.json", JSON.stringify(evidence, null, 2) + "\n");
console.log(JSON.stringify(evidence, null, 2));
