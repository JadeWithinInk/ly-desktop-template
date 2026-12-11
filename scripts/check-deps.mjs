import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const read = (path) => readFileSync(join(root, path), "utf8");
const errors = [];

const pkg = JSON.parse(read("package.json"));
const exact = /^(npm:(@[^/]+\/)?[^@]+@)?\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/;
const tarball = /^https:\/\/\S+\.tgz$/;
const npmDeps = { ...pkg.dependencies, ...pkg.devDependencies };
for (const [name, spec] of Object.entries(npmDeps)) {
  if (!exact.test(spec) && !tarball.test(spec)) {
    errors.push(
      `package.json 的 ${name} 必须写精确版本或固定的发布包地址，当前为 ${spec}`,
    );
  }
}

const crates = new Map();
for (const block of read("src-tauri/Cargo.lock").split("[[package]]")) {
  const name = block.match(/^name = "([^"]+)"/m)?.[1];
  const version = block.match(/^version = "([^"]+)"/m)?.[1];
  if (name && version) crates.set(name, [...(crates.get(name) ?? []), version]);
}
const minor = (version) => version.split(".").slice(0, 2).join(".");
const npmVersion = (spec) => spec.replace(/^npm:.*@/, "");
const pairs = [["@tauri-apps/api", "tauri"]];
for (const name of Object.keys(npmDeps)) {
  const plugin = name.match(/^@tauri-apps\/plugin-(.+)$/)?.[1];
  if (plugin) pairs.push([name, `tauri-plugin-${plugin}`]);
}
for (const [npmName, crateName] of pairs) {
  const spec = npmDeps[npmName];
  const versions = crates.get(crateName);
  if (!spec || !versions) {
    errors.push(`缺少成对的依赖：npm 包 ${npmName} 与 crate ${crateName}`);
    continue;
  }
  if (!versions.every((v) => minor(v) === minor(npmVersion(spec)))) {
    errors.push(
      `${npmName} ${npmVersion(spec)} 与 Cargo.lock 中的 ${crateName} ${versions.join("、")} 主次版本不一致，二者须同步升级`,
    );
  }
}

const pnpm = pkg.packageManager?.match(/^pnpm@(\d+\.\d+\.\d+)$/)?.[1];
if (!pnpm) errors.push("package.json 的 packageManager 须为 pnpm@x.y.z");
const workflows = join(root, ".github", "workflows");
for (const file of readdirSync(workflows).filter((f) => /\.ya?ml$/.test(f))) {
  const text = readFileSync(join(workflows, file), "utf8");
  for (const [, version] of text.matchAll(/\bpnpm@(\d+\.\d+\.\d+)/g)) {
    if (version !== pnpm) {
      errors.push(
        `.github/workflows/${file} 安装 pnpm@${version}，与 packageManager 的 ${pnpm} 不一致`,
      );
    }
  }
}

const maxDays = 92;
const today = new Date().toISOString().slice(0, 10);
const ignores =
  read("deny.toml").match(
    /^\[advisories\][\s\S]*?^ignore = \[([\s\S]*?)^\]/m,
  )?.[1] ?? "";
for (const line of ignores.split("\n").map((l) => l.trim())) {
  if (!line || line.startsWith("#")) continue;
  const id = line.match(/id = "([^"]+)"/)?.[1] ?? line;
  const expiry = line.match(/expiry = "(\d{4}-\d{2}-\d{2})"/)?.[1];
  if (!line.startsWith("{") || !/reason = "[^"]+"/.test(line) || !expiry) {
    errors.push(`deny.toml 的忽略条目 ${id} 须写成单行 { id, expiry, reason }`);
  } else if ((Date.parse(expiry) - Date.parse(today)) / 86400000 > maxDays) {
    errors.push(
      `deny.toml 的忽略条目 ${id}：expiry 距今不得超过 ${maxDays} 天`,
    );
  }
}

if (errors.length) {
  for (const error of errors) console.error(error);
  process.exit(1);
}
console.log("依赖版本约定检查通过");
