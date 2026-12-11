// @vitest-environment node
import { spawnSync } from "node:child_process";
import {
  copyFileSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, beforeEach, expect, it } from "vitest";

const repoRoot = fileURLToPath(new URL("..", import.meta.url));
let dir: string;

const read = (file: string) => readFileSync(path.join(dir, file), "utf8");
const run = (...args: string[]) =>
  spawnSync(process.execPath, ["scripts/set-version.mjs", ...args], {
    cwd: dir,
    encoding: "utf8",
    windowsHide: true,
  });

beforeEach(() => {
  dir = mkdtempSync(path.join(tmpdir(), "set-version-"));
  mkdirSync(path.join(dir, "scripts"));
  mkdirSync(path.join(dir, "src-tauri"));
  copyFileSync(
    path.join(repoRoot, "scripts/set-version.mjs"),
    path.join(dir, "scripts/set-version.mjs"),
  );
  writeFileSync(
    path.join(dir, "package.json"),
    '{\n  "name": "demo",\n  "version": "1.0.0",\n  "dependencies": { "x": { "version": "9.9.9" } }\n}\n',
  );
  writeFileSync(
    path.join(dir, "src-tauri/tauri.conf.json"),
    '{\n  "productName": "演示",\n  "version": "1.0.0",\n  "plugins": { "version": "keep" }\n}\n',
  );
  writeFileSync(
    path.join(dir, "src-tauri/Cargo.toml"),
    '[package]\nname = "demo-app"\nversion = "1.0.0"\n\n[dependencies]\nserde = { version = "1.0.0" }\n',
  );
  writeFileSync(
    path.join(dir, "src-tauri/Cargo.lock"),
    [
      "version = 4",
      "",
      "[[package]]",
      'name = "demo-app"',
      'version = "1.0.0"',
      "",
      "[[package]]",
      'name = "serde"',
      'version = "1.0.0"',
      'source = "registry+https://github.com/rust-lang/crates.io-index"',
      "",
    ].join("\n"),
  );
});
afterEach(() => {
  rmSync(dir, { recursive: true, force: true });
});

it("一次改齐四处版本号，不碰依赖中的同名字段", () => {
  const result = run("1.3.0-beta.1");
  expect(result.stderr).toBe("");
  expect(JSON.parse(read("package.json"))).toEqual({
    name: "demo",
    version: "1.3.0-beta.1",
    dependencies: { x: { version: "9.9.9" } },
  });
  expect(JSON.parse(read("src-tauri/tauri.conf.json")).plugins.version).toBe(
    "keep",
  );
  expect(read("src-tauri/Cargo.toml")).toContain(
    'version = "1.3.0-beta.1"\n\n[dependencies]\nserde = { version = "1.0.0" }',
  );
  expect(read("src-tauri/Cargo.lock")).toMatch(
    /name = "demo-app"\nversion = "1\.3\.0-beta\.1"[\s\S]*name = "serde"\nversion = "1\.0\.0"/,
  );
  expect(run("--check", "v1.3.0-beta.1").status).toBe(0);
});

it("检查 tag 与版本号是否一致，并拒绝不规范的版本号", () => {
  expect(run("--check", "v1.0.0").status).toBe(0);
  expect(run("--check", "v1.0.1").stderr).toMatch(/不一致/);
  expect(run("v1.2.0").stderr).toMatch(/不带 v 前缀/);
  expect(run("1.2").stderr).toMatch(/语义化版本/);
  expect(run("1.2.0", "--dry-run").stdout).toMatch(/预览完成/);
  expect(read("package.json")).toContain('"version": "1.0.0"');
});

it("各处版本号不一致时检查失败", () => {
  writeFileSync(
    path.join(dir, "package.json"),
    '{ "name": "demo", "version": "1.0.1" }\n',
  );
  expect(run("--check").stderr).toMatch(/各处版本号不一致/);
});
