// @vitest-environment node
import { spawnSync } from "node:child_process";
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

const repoRoot = fileURLToPath(new URL("..", import.meta.url));
const copied = [
  "package.json",
  "index.html",
  "src-tauri/Cargo.toml",
  "src-tauri/Cargo.lock",
  "src-tauri/tauri.conf.json",
  "src-tauri/icons/icon.png",
  "public/app-icon.png",
  "scripts/init-product.mjs",
  "scripts/sync-template.mjs",
  "scripts/lib/product-identity.mjs",
];
const identityArgs = [
  "--name",
  "质量检查",
  "--package",
  "qa-inspector",
  "--identifier",
  "com.example.inspector",
  "--project-extension",
  "qaproj",
];

let dir: string;
let env: NodeJS.ProcessEnv;
let template: string;
let product: string;

function exec(cwd: string, command: string, args: string[]) {
  const child = spawnSync(command, args, {
    cwd,
    env,
    encoding: "utf8",
    windowsHide: true,
  });
  if (child.error) throw child.error;
  return child;
}

function git(cwd: string, ...args: string[]) {
  const child = exec(cwd, "git", args);
  if (child.status !== 0)
    throw new Error(`git ${args.join(" ")}: ${child.stderr}`);
  return child.stdout.trim();
}

const script = (cwd: string, name: string, ...args: string[]) =>
  exec(cwd, process.execPath, [path.join(cwd, "scripts", name), ...args]);
const sync = (...args: string[]) =>
  script(product, "sync-template.mjs", "--remote-url", template, ...args);

const read = (root: string, file: string) =>
  readFileSync(path.join(root, file), "utf8");
function write(root: string, file: string, text: string) {
  mkdirSync(path.dirname(path.join(root, file)), { recursive: true });
  writeFileSync(path.join(root, file), text);
}
function edit(root: string, file: string, change: (text: string) => string) {
  write(root, file, change(read(root, file)));
}
function commit(root: string, message: string) {
  git(root, "add", "-A");
  git(root, "commit", "-q", "-m", message);
  return git(root, "rev-parse", "HEAD");
}

function createTemplate() {
  for (const file of copied) {
    mkdirSync(path.dirname(path.join(template, file)), { recursive: true });
    copyFileSync(path.join(repoRoot, file), path.join(template, file));
  }
  write(template, "src/framework.ts", "export const version = 1;\n");
  write(template, "src/example.ts", "export const example = 1;\n");
  write(template, "pnpm-lock.yaml", "lockfileVersion: '9.0'\nresolved: 1\n");
  git(template, "init", "-q", "-b", "main");
  return commit(template, "模板初始");
}

function copyProduct(prepare?: (root: string) => void) {
  mkdirSync(product);
  for (const file of git(template, "ls-files").split("\n")) {
    mkdirSync(path.dirname(path.join(product, file)), { recursive: true });
    copyFileSync(path.join(template, file), path.join(product, file));
  }
  prepare?.(product);
  git(product, "init", "-q", "-b", "main");
  commit(product, "Initial commit");
}

function deriveProduct(
  prepare?: (root: string) => void,
  args: string[] = identityArgs,
) {
  copyProduct(prepare);
  const init = script(product, "init-product.mjs", ...args);
  expect(init.stderr).toBe("");
  commit(product, "初始化产品");
}

const lineage = () => JSON.parse(read(product, "template.json"));
const productConf = () =>
  JSON.parse(read(product, "src-tauri/tauri.conf.json"));
const templateScheme = "com.liangyur.lydesktoptemplate";

beforeEach(() => {
  dir = mkdtempSync(path.join(tmpdir(), "ly-sync-test-"));
  const config = path.join(dir, "gitconfig");
  writeFileSync(
    config,
    "[user]\n\tname = Test\n\temail = test@example.com\n[core]\n\tautocrlf = false\n[commit]\n\tgpgsign = false\n",
  );
  env = Object.fromEntries(
    Object.entries(process.env).filter(([key]) => !key.startsWith("GIT_")),
  );
  Object.assign(env, {
    GIT_CONFIG_GLOBAL: config,
    GIT_CONFIG_NOSYSTEM: "1",
    GIT_TERMINAL_PROMPT: "0",
  });
  template = path.join(dir, "template");
  product = path.join(dir, "product");
});

afterEach(() => {
  rmSync(dir, { recursive: true, force: true });
});

describe("模板同步", { timeout: 120_000 }, () => {
  it("初始化记录血缘，重复执行时配置一致", () => {
    createTemplate();
    deriveProduct();
    const record = lineage();
    expect(record.identity).toEqual({
      name: "质量检查",
      package: "qa-inspector",
      identifier: "com.example.inspector",
      projectExtension: "qaproj",
      urlScheme: "com.example.inspector",
      icon: "template",
    });
    expect(record.derivedFrom.tree).toBe(
      git(template, "rev-parse", "HEAD^{tree}"),
    );
    expect(record.syncedTo).toBeNull();
    const conf = JSON.parse(read(product, "src-tauri/tauri.conf.json"));
    expect(conf.productName).toBe("质量检查");
    expect(conf.bundle.fileAssociations[0].ext).toEqual(["qaproj"]);
    expect(conf.plugins["deep-link"].desktop.schemes).toEqual([
      "com.example.inspector",
    ]);
    expect(conf.plugins.updater).toEqual({ pubkey: "" });
    expect(read(product, "src-tauri/Cargo.toml")).toMatch(
      /^name = "qa-inspector"$/m,
    );
    expect(
      script(product, "init-product.mjs", ...identityArgs).stdout,
    ).toContain("配置与目标一致");
  });

  it("首次接入后合并模板增量，回正身份文件并保留产品删除", () => {
    const first = createTemplate();
    deriveProduct();
    rmSync(path.join(product, "src/example.ts"));
    write(product, "src/product.ts", "export const product = true;\n");
    commit(product, "产品删除示例");

    edit(template, "src/framework.ts", () => "export const version = 2;\n");
    edit(template, "src/example.ts", () => "export const example = 2;\n");
    edit(template, "index.html", (t) =>
      t.replace(/<title>[^<]*<\/title>/, "<title>Ly Desktop 2</title>"),
    );
    edit(template, "src-tauri/Cargo.toml", (t) =>
      t.replace(/^version = "0\.1\.0"/m, 'version = "0.2.0"'),
    );
    edit(template, "src-tauri/tauri.conf.json", (t) =>
      t.replace('"width": 1216', '"width": 1280'),
    );
    edit(template, "package.json", (t) =>
      t.replace('"scripts": {', '"scripts": {\n    "hello": "echo hello",'),
    );
    const second = commit(template, "模板改进");

    const preview = sync("--dry-run");
    expect(preview.status).toBe(0);
    expect(preview.stdout).toContain(`合并基点：${first.slice(0, 8)}`);
    expect(preview.stdout).toContain("模板改进");
    expect(preview.stdout).toMatch(
      /src\/example\.ts\s+—— 产品已删除，保留删除/,
    );
    expect(git(product, "branch", "--show-current")).toBe("main");
    expect(git(product, "rev-list", "--count", "HEAD")).toBe("3");

    const result = sync();
    expect(result.stderr).toBe("");
    expect(result.status).toBe(0);
    expect(result.stdout).toMatch(
      /身份文件冲突已按产品身份解决：\n\s+index\.html/,
    );
    expect(git(product, "branch", "--show-current")).toBe(
      `sync/template-${second.slice(0, 8)}`,
    );
    expect(git(product, "status", "--porcelain")).toBe("");
    expect(git(product, "merge-base", "HEAD", second)).toBe(second);
    expect(read(product, "src/framework.ts")).toContain("version = 2");
    expect(existsSync(path.join(product, "src/example.ts"))).toBe(false);
    expect(read(product, "src/product.ts")).toContain("product");
    expect(read(product, "index.html")).toContain("<title>质量检查</title>");
    const cargo = read(product, "src-tauri/Cargo.toml");
    expect(cargo).toMatch(/^name = "qa-inspector"$/m);
    expect(cargo).toMatch(/^version = "0\.2\.0"$/m);
    const conf = JSON.parse(read(product, "src-tauri/tauri.conf.json"));
    expect(conf.productName).toBe("质量检查");
    expect(conf.identifier).toBe("com.example.inspector");
    expect(conf.app.windows[0]).toMatchObject({
      title: "质量检查",
      width: 1280,
    });
    const pkg = JSON.parse(read(product, "package.json"));
    expect(pkg.name).toBe("qa-inspector");
    expect(pkg.scripts.hello).toBe("echo hello");
    expect(lineage()).toMatchObject({
      derivedFrom: { commit: first },
      syncedTo: second,
    });

    git(product, "switch", "-q", "main");
    git(
      product,
      "merge",
      "-q",
      "--ff-only",
      `sync/template-${second.slice(0, 8)}`,
    );
    expect(sync().stdout).toContain("无需同步");

    edit(template, "src/framework.ts", () => "export const version = 3;\n");
    edit(template, "src/example.ts", () => "export const example = 3;\n");
    const third = commit(template, "模板再次改进");
    const again = sync("--dry-run");
    expect(again.stdout).toContain(`合并基点：${second.slice(0, 8)}`);
    expect(again.stdout).not.toContain("首次接入");
    expect(again.stdout).toContain("模板再次改进");
    expect(again.stdout).not.toContain("模板改进\n");

    const incremental = sync();
    expect(incremental.status).toBe(0);
    expect(read(product, "src/framework.ts")).toContain("version = 3");
    expect(existsSync(path.join(product, "src/example.ts"))).toBe(false);
    expect(lineage().syncedTo).toBe(third);
    expect(git(product, "status", "--porcelain")).toBe("");
  });

  it("文件树无法对应时列出候选，按 --base 接入无血缘记录的产品", () => {
    const first = createTemplate();
    deriveProduct((root) =>
      edit(
        root,
        "src/framework.ts",
        () => "export const version = 1; // 产品\n",
      ),
    );
    rmSync(path.join(product, "template.json"));
    commit(product, "旧产品没有血缘记录");
    edit(template, "src/example.ts", () => "export const example = 2;\n");
    commit(template, "模板改进");

    const guess = sync();
    expect(guess.status).toBe(1);
    expect(guess.stdout).toContain(first.slice(0, 7));
    expect(guess.stderr).toContain("--base");

    const preview = sync("--dry-run", "--base", first);
    expect(preview.status).toBe(0);
    expect(preview.stdout).toContain("首次接入");
    expect(preview.stdout).toContain("质量检查 / qa-inspector");
    expect(preview.stdout).toContain(
      "com.example.inspector / .qaproj / com.example.inspector://",
    );

    const result = sync("--base", first);
    expect(result.status).toBe(0);
    expect(read(product, "src/framework.ts")).toContain("// 产品");
    expect(read(product, "src/example.ts")).toContain("example = 2");
    expect(lineage()).toMatchObject({
      derivedFrom: { commit: first, tree: null },
      identity: {
        package: "qa-inspector",
        urlScheme: "com.example.inspector",
        icon: "template",
      },
    });
  });

  it("协议链接 scheme 默认取应用标识，可用 --url-scheme 指定", () => {
    createTemplate();
    deriveProduct();
    expect(productConf().plugins["deep-link"].desktop.schemes).toEqual([
      "com.example.inspector",
    ]);
    expect(lineage().identity.urlScheme).toBe("com.example.inspector");
    rmSync(product, { recursive: true, force: true });

    const custom = [...identityArgs, "--url-scheme", "qa-inspector"];
    deriveProduct(undefined, custom);
    expect(productConf().plugins["deep-link"].desktop.schemes).toEqual([
      "qa-inspector",
    ]);
    expect(lineage().identity.urlScheme).toBe("qa-inspector");
    expect(productConf().identifier).toBe("com.example.inspector");
    expect(script(product, "init-product.mjs", ...custom).stdout).toContain(
      "配置与目标一致",
    );
  });

  it("拒绝不合法的协议链接 scheme 且不改动文件", () => {
    createTemplate();
    copyProduct();
    const invalid = [
      "Http",
      "http",
      "mailto",
      templateScheme,
      "1abc",
      "a",
      "qa_inspector",
      "ms-settings",
      "microsoft-edge",
    ];
    for (const urlScheme of invalid) {
      const result = script(
        product,
        "init-product.mjs",
        ...identityArgs,
        "--url-scheme",
        urlScheme,
      );
      expect(result.status, urlScheme).toBe(1);
      expect(result.stderr, urlScheme).toContain("协议链接 scheme");
      expect(git(product, "status", "--porcelain"), urlScheme).toBe("");
      expect(existsSync(path.join(product, "template.json"))).toBe(false);
    }
  });

  it("产品删除 plugins.deep-link 后，初始化与同步都保持删除", () => {
    const first = createTemplate();
    deriveProduct((root) =>
      edit(root, "src-tauri/tauri.conf.json", (t) => {
        const conf = JSON.parse(t);
        delete conf.plugins["deep-link"];
        return JSON.stringify(conf, null, 2) + "\n";
      }),
    );
    expect(productConf().plugins).toEqual({ updater: { pubkey: "" } });
    expect(lineage().identity.urlScheme).toBe("com.example.inspector");
    expect(
      script(product, "init-product.mjs", ...identityArgs).stdout,
    ).toContain("配置与目标一致");

    edit(template, "src-tauri/tauri.conf.json", (t) =>
      t.replace('"width": 1216', '"width": 1280'),
    );
    commit(template, "模板改动窗口");
    const result = sync("--base", first);
    expect(result.stderr).toBe("");
    expect(result.status).toBe(0);
    expect(productConf().plugins["deep-link"]).toBeUndefined();
    expect(productConf().app.windows[0].width).toBe(1280);
    expect(lineage().identity.urlScheme).toBe("com.example.inspector");
  });

  it("同步时模板带回模板 scheme 会被回正为产品 scheme", () => {
    createTemplate();
    deriveProduct(undefined, [...identityArgs, "--url-scheme", "qa-inspector"]);
    edit(template, "src-tauri/tauri.conf.json", (t) => {
      const conf = JSON.parse(t);
      conf.plugins["deep-link"].desktop.schemes = [
        templateScheme,
        "com.liangyur.other",
      ];
      conf.app.windows[0].width = 1280;
      return JSON.stringify(conf, null, 2) + "\n";
    });
    commit(template, "模板调整协议链接");

    const result = sync();
    expect(result.stderr).toBe("");
    expect(result.status).toBe(0);
    expect(git(product, "status", "--porcelain")).toBe("");
    expect(productConf().plugins["deep-link"].desktop.schemes).toEqual([
      "qa-inspector",
    ]);
    expect(productConf().app.windows[0].width).toBe(1280);
    expect(lineage().identity.urlScheme).toBe("qa-inspector");
  });

  it("旧的 template.json 缺少 urlScheme 时，同步后按应用标识补齐", () => {
    createTemplate();
    deriveProduct();
    edit(product, "template.json", (t) => {
      const record = JSON.parse(t);
      delete record.identity.urlScheme;
      return JSON.stringify(record, null, 2) + "\n";
    });
    commit(product, "旧版血缘记录");
    expect(lineage().identity.urlScheme).toBeUndefined();
    edit(template, "src/framework.ts", () => "export const version = 2;\n");
    commit(template, "模板改进");

    const preview = sync("--dry-run");
    expect(preview.status).toBe(0);
    expect(preview.stdout).toContain("com.example.inspector://");

    const result = sync();
    expect(result.stderr).toBe("");
    expect(result.status).toBe(0);
    expect(lineage().identity.urlScheme).toBe("com.example.inspector");
    expect(productConf().plugins["deep-link"].desktop.schemes).toEqual([
      "com.example.inspector",
    ]);
  });

  it("产品改过的产品区文件保留产品版本，未改动的接受模板更新", () => {
    createTemplate();
    const entry = "src-tauri/src/product/mod.rs";
    const commands = "src/product/commands.ts";
    write(template, entry, "mod example;\n\npub fn setup() {}\n");
    write(template, commands, "export type ProductCommands = { a: 1 };\n");
    write(template, "src/product/example.ts", "export const a = 1;\n");
    write(template, "src/product/untouched.ts", "export const b = 1;\n");
    commit(template, "模板产品区");
    deriveProduct();
    edit(product, entry, (t) => t + "pub fn mine() {}\n");
    edit(product, commands, () => "export type ProductCommands = { p: 1 };\n");
    rmSync(path.join(product, "src/product/example.ts"));
    commit(product, "产品改写产品区");
    edit(template, entry, (t) =>
      t.replace("mod example;", "mod example;\nmod extra;"),
    );
    edit(template, commands, () => "export type ProductCommands = { t: 1 };\n");
    edit(template, "src/product/example.ts", () => "export const a = 2;\n");
    edit(template, "src/product/untouched.ts", () => "export const b = 2;\n");
    write(template, "src/product/added.ts", "export const c = 1;\n");
    commit(template, "模板改动产品区");

    const preview = sync("--dry-run");
    expect(preview.stdout).toMatch(
      /src-tauri\/src\/product\/mod\.rs\s+—— 产品区，保留产品版本/,
    );
    expect(preview.stdout).toMatch(
      /src\/product\/example\.ts\s+—— 产品已删除，保留删除/,
    );

    const result = sync();
    expect(result.stderr).toBe("");
    expect(result.status).toBe(0);
    expect(result.stdout).toMatch(
      /产品改过的产品区文件，保留产品版本：\n(\s+\S+\n){2}/,
    );
    expect(result.stdout).toMatch(
      /模板新增的产品区文件，按需保留或删除：\n\s+src\/product\/added\.ts/,
    );
    expect(git(product, "status", "--porcelain")).toBe("");
    expect(read(product, entry)).toBe(
      "mod example;\n\npub fn setup() {}\npub fn mine() {}\n",
    );
    expect(read(product, commands)).toContain("{ p: 1 }");
    expect(existsSync(path.join(product, "src/product/example.ts"))).toBe(
      false,
    );
    expect(read(product, "src/product/untouched.ts")).toContain("b = 2");
    expect(read(product, "src/product/added.ts")).toContain("c = 1");
  });

  it("许可证与更新日志属于产品，不带入模板的改动与新增", () => {
    createTemplate();
    write(template, "LICENSE", "template license 1\n");
    write(template, "CHANGELOG.md", "# 更新日志\n\n## 0.1.0\n");
    write(template, "src/framework.ts", "export const version = 1;\n");
    commit(template, "模板带许可证");
    deriveProduct();
    write(product, "LICENSE", "product license\n");
    rmSync(path.join(product, "CHANGELOG.md"));
    commit(product, "产品自己的许可证，删除模板更新日志");
    edit(template, "LICENSE", () => "template license 2\n");
    edit(template, "CHANGELOG.md", (t) => t + "\n## 0.2.0\n");
    edit(template, "src/framework.ts", () => "export const version = 2;\n");
    commit(template, "模板改动许可证与更新日志");

    const result = sync();
    expect(result.stderr).toBe("");
    expect(result.status).toBe(0);
    expect(read(product, "LICENSE")).toBe("product license\n");
    expect(existsSync(path.join(product, "CHANGELOG.md"))).toBe(false);
    expect(read(product, "src/framework.ts")).toContain("version = 2");
    expect(git(product, "status", "--porcelain")).toBe("");
  });

  it("产品没有许可证与更新日志时，不加入模板新增的这两个文件", () => {
    createTemplate();
    deriveProduct();
    write(template, "LICENSE", "template license\n");
    write(template, "CHANGELOG.md", "# 更新日志\n");
    write(template, "src/framework.ts", "export const version = 2;\n");
    commit(template, "模板新增许可证与更新日志");

    const result = sync();
    expect(result.status).toBe(0);
    expect(result.stdout).toMatch(/不带入模板的改动：\n\s+\S+\n\s+\S+\n/);
    expect(existsSync(path.join(product, "LICENSE"))).toBe(false);
    expect(existsSync(path.join(product, "CHANGELOG.md"))).toBe(false);
    expect(read(product, "src/framework.ts")).toContain("version = 2");
    expect(git(product, "status", "--porcelain")).toBe("");
  });

  it("产品改写的许可证与模板冲突时保留产品版本", () => {
    createTemplate();
    write(template, "LICENSE", "template license 1\n");
    commit(template, "模板许可证");
    deriveProduct();
    write(product, "LICENSE", "product license\n");
    commit(product, "产品许可证");
    edit(template, "LICENSE", () => "template license 2\n");
    commit(template, "模板改许可证");

    const result = sync();
    expect(result.status).toBe(0);
    expect(read(product, "LICENSE")).toBe("product license\n");
  });

  it("锁文件与普通冲突留待人工处理，不提交合并", () => {
    createTemplate();
    deriveProduct();
    edit(product, "src/framework.ts", () => "export const version = 10;\n");
    edit(product, "pnpm-lock.yaml", (t) => t + "product: 1\n");
    commit(product, "产品改动");
    edit(template, "src/framework.ts", () => "export const version = 2;\n");
    edit(template, "pnpm-lock.yaml", (t) => t + "template: 1\n");
    commit(template, "模板改动");

    const result = sync();
    expect(result.status).toBe(2);
    expect(result.stdout).toContain("src/framework.ts（双方修改）");
    expect(result.stdout).toContain("pnpm install");
    expect(read(product, "pnpm-lock.yaml")).toContain("template: 1");
    expect(read(product, "pnpm-lock.yaml")).not.toContain("product: 1");
    expect(read(product, "src/framework.ts")).toContain("<<<<<<<");
    expect(git(product, "rev-parse", "-q", "--verify", "MERGE_HEAD")).not.toBe(
      "",
    );
    expect(git(product, "diff", "--cached", "--name-only")).toContain(
      "template.json",
    );
  });

  it("拒绝在脏工作区、detached HEAD 与合并进行中运行", () => {
    createTemplate();
    deriveProduct();
    write(product, "src/scratch.ts", "draft\n");
    const dirty = sync();
    expect(dirty.status).toBe(1);
    expect(dirty.stderr).toContain("工作区有未提交的改动");
    rmSync(path.join(product, "src/scratch.ts"));

    git(product, "switch", "-q", "--detach");
    const detached = sync();
    expect(detached.status).toBe(1);
    expect(detached.stderr).toContain("detached HEAD");
    git(product, "switch", "-q", "main");

    git(product, "switch", "-q", "-c", "other");
    edit(product, "src/framework.ts", () => "export const version = 5;\n");
    commit(product, "分支改动");
    git(product, "switch", "-q", "main");
    edit(product, "src/framework.ts", () => "export const version = 6;\n");
    commit(product, "主线改动");
    exec(product, "git", ["merge", "other"]);
    const merging = sync();
    expect(merging.status).toBe(1);
    expect(merging.stderr).toContain("MERGE_HEAD");
    expect(git(product, "branch", "--list", "sync/*")).toBe("");
  });
});
