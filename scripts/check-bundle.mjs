import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const dist = join(root, "dist");
const budget = JSON.parse(
  readFileSync(join(root, "package.json"), "utf8"),
).bundleBudget;
if (!["entryKB", "initialKB", "chunkKB"].every((k) => budget?.[k] > 0)) {
  console.error(
    "package.json 的 bundleBudget 须包含正数 entryKB、initialKB、chunkKB",
  );
  process.exit(1);
}

if (!existsSync(join(dist, "index.html"))) {
  console.error("找不到 dist/index.html，请先运行 pnpm build");
  process.exit(1);
}

const html = readFileSync(join(dist, "index.html"), "utf8");
const entry = html.match(
  /<script type="module"[^>]*\ssrc="\/([^"]+\.js)"/,
)?.[1];
if (!entry) {
  console.error("dist/index.html 中没有入口脚本");
  process.exit(1);
}
const initial = new Set([
  entry,
  ...[
    ...html.matchAll(/<link rel="modulepreload"[^>]*\shref="\/([^"]+)"/g),
  ].map((m) => m[1]),
]);

const kb = (bytes) => bytes / 1000;
const chunks = readdirSync(join(dist, "assets"))
  .filter((name) => name.endsWith(".js"))
  .map((name) => {
    const file = `assets/${name}`;
    return { file, size: kb(statSync(join(dist, file)).size) };
  })
  .sort((a, b) => b.size - a.size);

const errors = [];
const entrySize = chunks.find((c) => c.file === entry)?.size ?? 0;
const initialSize = chunks
  .filter((c) => initial.has(c.file))
  .reduce((sum, c) => sum + c.size, 0);
if (entrySize > budget.entryKB)
  errors.push(
    `入口 ${entry} ${entrySize.toFixed(1)} kB，超过预算 ${budget.entryKB} kB`,
  );
if (initialSize > budget.initialKB)
  errors.push(
    `首屏脚本合计 ${initialSize.toFixed(1)} kB，超过预算 ${budget.initialKB} kB`,
  );
for (const c of chunks)
  if (c.size > budget.chunkKB)
    errors.push(
      `${c.file} ${c.size.toFixed(1)} kB，超过单个 chunk 预算 ${budget.chunkKB} kB`,
    );

for (const c of chunks)
  console.log(
    `${c.size.toFixed(1).padStart(8)} kB  ${initial.has(c.file) ? "首屏" : "按需"}  ${c.file}`,
  );
console.log(
  `入口 ${entrySize.toFixed(1)}/${budget.entryKB} kB，首屏合计 ${initialSize.toFixed(1)}/${budget.initialKB} kB，单个 chunk 上限 ${budget.chunkKB} kB`,
);

if (errors.length) {
  for (const e of errors) console.error(e);
  process.exit(1);
}
