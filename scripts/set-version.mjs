import { readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { isDeepStrictEqual, parseArgs } from "node:util";

const root = fileURLToPath(new URL("../", import.meta.url));
const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    check: { type: "boolean" },
    "dry-run": { type: "boolean" },
    help: { type: "boolean" },
  },
});
const usage = [
  "node scripts/set-version.mjs <版本号> [--dry-run]",
  "node scripts/set-version.mjs --check [<版本号或 v 开头的 tag>]",
].join("\n");
const fail = (message) => {
  throw new Error(message);
};
const semver =
  /^(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)(?:-(?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*)(?:\.(?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*))*)?$/;

const read = (relative) => readFileSync(path.join(root, relative), "utf8");
const tomlBlocks = (text) => text.split(/(?=^\[)/m);
const tomlValue = (block, key) =>
  new RegExp("^" + key + '\\s*=\\s*"([^"]*)"', "m").exec(block)?.[1];

function cargoPackage(text) {
  const blocks = tomlBlocks(text).filter(
    (b) => b.split(/\r?\n/, 1)[0] === "[package]",
  );
  if (
    blocks.length !== 1 ||
    !tomlValue(blocks[0], "name") ||
    !tomlValue(blocks[0], "version")
  )
    fail("无法在 Cargo.toml 中定位 [package] 的 name 与 version。");
  return blocks[0];
}

function lockPackage(text, name) {
  const blocks = tomlBlocks(text).filter(
    (b) =>
      b.split(/\r?\n/, 1)[0] === "[[package]]" &&
      tomlValue(b, "name") === name &&
      !/^source\s*=/m.test(b),
  );
  if (blocks.length !== 1) fail("无法在 Cargo.lock 中唯一定位本地包：" + name);
  return blocks[0];
}

function setJsonVersion(text, version, relative) {
  const expected = { ...JSON.parse(text), version };
  for (const match of text.matchAll(/("version"\s*:\s*)"[^"]*"/g)) {
    const candidate =
      text.slice(0, match.index) +
      match[1] +
      JSON.stringify(version) +
      text.slice(match.index + match[0].length);
    if (isDeepStrictEqual(JSON.parse(candidate), expected)) return candidate;
  }
  fail("无法定位顶层 version：" + relative);
}

function setTomlVersion(text, block, version) {
  const updated = block.replace(
    /^(version\s*=\s*)"[^"]*"/m,
    (_, prefix) => prefix + JSON.stringify(version),
  );
  return tomlBlocks(text)
    .map((b) => (b === block ? updated : b))
    .join("");
}

const files = [
  {
    relative: "package.json",
    get: (text) => JSON.parse(text).version,
    set: (text, version) => setJsonVersion(text, version, "package.json"),
  },
  {
    relative: "src-tauri/tauri.conf.json",
    get: (text) => JSON.parse(text).version,
    set: (text, version) =>
      setJsonVersion(text, version, "src-tauri/tauri.conf.json"),
  },
  {
    relative: "src-tauri/Cargo.toml",
    get: (text) => tomlValue(cargoPackage(text), "version"),
    set: (text, version) => setTomlVersion(text, cargoPackage(text), version),
  },
  {
    relative: "src-tauri/Cargo.lock",
    get: (text) => tomlValue(lockPackage(text, cargoName()), "version"),
    set: (text, version) =>
      setTomlVersion(text, lockPackage(text, cargoName()), version),
  },
];

function cargoName() {
  return tomlValue(cargoPackage(read("src-tauri/Cargo.toml")), "name");
}

function current() {
  return files.map((file) => ({
    relative: file.relative,
    version: file.get(read(file.relative)),
  }));
}

function check(expected) {
  const found = current();
  for (const { relative, version } of found)
    console.log(relative.padEnd(28) + version);
  const versions = new Set(found.map((f) => f.version));
  if (versions.size !== 1)
    fail("各处版本号不一致，请运行 pnpm set-version <版本号> 统一。");
  const [version] = versions;
  if (expected !== undefined && version !== expected)
    fail(
      "版本号 " +
        version +
        " 与期望的 " +
        expected +
        " 不一致，请先运行 pnpm set-version " +
        expected +
        " 并提交。",
    );
  return version;
}

function normalize(input) {
  const version = input.startsWith("v") ? input.slice(1) : input;
  if (!semver.test(version))
    fail("版本号须为语义化版本，例如 1.2.3 或 1.2.3-beta.1：" + input);
  return version;
}

try {
  if (values.help) {
    console.log(usage);
  } else if (values.check) {
    if (positionals.length > 1) fail(usage);
    const version = check(
      positionals[0] === undefined ? undefined : normalize(positionals[0]),
    );
    console.log("版本号一致：" + version);
  } else {
    if (positionals.length !== 1) fail(usage);
    if (positionals[0].startsWith("v"))
      fail("请直接给出版本号，不带 v 前缀：" + positionals[0]);
    const version = normalize(positionals[0]);
    const changes = files
      .map((file) => {
        const before = read(file.relative);
        const after = file.set(before, version);
        if (file.get(after) !== version)
          fail("写入后校验失败：" + file.relative);
        return { relative: file.relative, before, after };
      })
      .filter((c) => c.before !== c.after);
    if (!changes.length) {
      check(version);
      console.log("版本号已是 " + version + "。");
    } else if (values["dry-run"]) {
      for (const { relative } of changes) console.log(relative);
      console.log("预览完成。");
    } else {
      for (const { relative, after } of changes)
        writeFileSync(path.join(root, relative), after);
      check(version);
      console.log("已更新为 " + version + "。");
    }
  }
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
