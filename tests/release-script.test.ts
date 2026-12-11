// @vitest-environment node
import { spawnSync } from "node:child_process";
import {
  createHash,
  generateKeyPairSync,
  randomBytes,
  sign,
  type KeyObject,
} from "node:crypto";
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
import {
  APP_NOTES_ITEMS,
  APP_NOTES_LENGTH,
  changelogSection,
  collectChanges,
  compareVersions,
  fetchPullTitles,
  gitRunner,
  groupChanges,
  parseGroups,
  parsePublicKey,
  pickChannel,
  previousTag,
  releaseNotes,
  renderAppNotes,
  rollbackManifest,
  updateChangelog,
  updaterConfig,
  verifySignature,
} from "../scripts/lib/release.mjs";

const repoRoot = fileURLToPath(new URL("..", import.meta.url));

type Pair = { id: Buffer; privateKey: KeyObject; publicKey: string };

function keypair(): Pair {
  const { publicKey, privateKey } = generateKeyPairSync("ed25519");
  const id = randomBytes(8);
  const x = Buffer.from(publicKey.export({ format: "jwk" }).x!, "base64url");
  const raw = Buffer.concat([Buffer.from("Ed"), id, x]);
  const text =
    "untrusted comment: minisign public key\n" + raw.toString("base64") + "\n";
  return { id, privateKey, publicKey: Buffer.from(text).toString("base64") };
}

function signFile(data: Buffer, pair: Pair, trusted: string) {
  const digest = createHash("blake2b512").update(data).digest();
  const sig = sign(null, digest, pair.privateKey);
  const global = sign(
    null,
    Buffer.concat([sig, Buffer.from(trusted)]),
    pair.privateKey,
  );
  const text = [
    "untrusted comment: signature from tauri secret key",
    Buffer.concat([Buffer.from("ED"), pair.id, sig]).toString("base64"),
    "trusted comment: " + trusted,
    global.toString("base64"),
    "",
  ].join("\n");
  return Buffer.from(text).toString("base64");
}

const cleanEnv = () =>
  Object.fromEntries(
    Object.entries(process.env).filter(
      ([key]) => !/^(GITHUB_|GH_TOKEN|RELEASE_NOTES|TAURI_|UPDATER_)/.test(key),
    ),
  );

let dir: string;
let git: (...args: string[]) => string;

function initRepo(at: string) {
  mkdirSync(at, { recursive: true });
  const env = {
    ...cleanEnv(),
    GIT_AUTHOR_NAME: "测试",
    GIT_AUTHOR_EMAIL: "test@example.invalid",
    GIT_COMMITTER_NAME: "测试",
    GIT_COMMITTER_EMAIL: "test@example.invalid",
  };
  const run = (...args: string[]) => {
    const child = spawnSync(
      "git",
      ["-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false", ...args],
      { cwd: at, env, encoding: "utf8", windowsHide: true },
    );
    if (child.status !== 0)
      throw new Error("git " + args.join(" ") + "：" + child.stderr);
    return child.stdout;
  };
  run("init", "-q", "-b", "main");
  return run;
}

let counter = 0;
function commit(run: (...args: string[]) => string, message: string) {
  writeFileSync(path.join(dir, "file-" + ++counter + ".txt"), message);
  run("add", "-A");
  run("commit", "-q", "-m", message);
}

function pull(
  run: (...args: string[]) => string,
  number: number,
  title: string,
) {
  run("checkout", "-q", "-b", "pr-" + number);
  commit(run, "分支内提交 " + number);
  run("checkout", "-q", "main");
  run(
    "merge",
    "-q",
    "--no-ff",
    "-m",
    "Merge pull request #" + number + " from owner/pr-" + number,
    "-m",
    title,
    "pr-" + number,
  );
}

beforeEach(() => {
  dir = mkdtempSync(path.join(tmpdir(), "release-script-"));
});
afterEach(() => {
  rmSync(dir, { recursive: true, force: true });
});

describe("版本比较", () => {
  it("按语义化版本排序，预发布低于同号正式版", () => {
    const sorted = [
      "1.0.0",
      "1.10.0",
      "1.2.0",
      "1.2.0-beta.2",
      "1.2.0-beta.10",
      "1.2.0-alpha",
      "1.2.0-beta",
    ].sort(compareVersions);
    expect(sorted).toEqual([
      "1.0.0",
      "1.2.0-alpha",
      "1.2.0-beta",
      "1.2.0-beta.2",
      "1.2.0-beta.10",
      "1.2.0",
      "1.10.0",
    ]);
    expect(() => compareVersions("v1.0.0", "1.0.0")).toThrow(/语义化版本/);
  });
});

describe("更新配置", () => {
  const key = keypair().publicKey;
  const config = (value: object) =>
    updaterConfig(JSON.stringify({ enabled: true, publicKey: key, ...value }));

  it("旧格式的 endpoint 视为正式通道，新格式可配置测试通道", () => {
    expect(config({ endpoint: "https://a/latest.json" }).endpoints).toEqual({
      stable: "https://a/latest.json",
    });
    expect(
      config({
        endpoints: {
          stable: "https://a/latest.json",
          beta: "https://a/b.json",
        },
      }).endpoints,
    ).toEqual({ stable: "https://a/latest.json", beta: "https://a/b.json" });
  });

  it("拒绝未启用、缺少正式通道、非 HTTPS 和前后矛盾的配置", () => {
    expect(() =>
      updaterConfig(JSON.stringify({ enabled: false, publicKey: key })),
    ).toThrow(/未启用/);
    expect(() => config({ endpoints: { beta: "https://a/b.json" } })).toThrow(
      /正式通道/,
    );
    expect(() => config({ endpoint: "http://a/latest.json" })).toThrow(/HTTPS/);
    expect(() =>
      config({
        endpoint: "https://a/latest.json",
        endpoints: { stable: "https://b/latest.json" },
      }),
    ).toThrow(/不一致/);
    expect(() =>
      updaterConfig(
        JSON.stringify({ enabled: true, endpoint: "https://a/latest.json" }),
      ),
    ).toThrow(/publicKey/);
  });
});

describe("更新签名", () => {
  it("接受同一对密钥的签名，拒绝被改动的安装包和其他密钥", () => {
    const pair = keypair();
    const data = Buffer.from("安装包内容");
    const signature = signFile(data, pair, "timestamp:1\tfile:app.exe");
    const key = parsePublicKey(pair.publicKey, "公钥");
    expect(verifySignature(data, signature, key, "app.exe")).toBe(
      "timestamp:1\tfile:app.exe",
    );
    expect(() =>
      verifySignature(Buffer.from("被改动"), signature, key, "app.exe"),
    ).toThrow(/不符/);
    const other = parsePublicKey(keypair().publicKey, "其他公钥");
    expect(() => verifySignature(data, signature, other, "app.exe")).toThrow(
      /不是同一对/,
    );
  });
});

describe("更新日志", { timeout: 60_000 }, () => {
  it("按 tag 区间收集合入的 PR 与直接提交，正式版跨过测试版 tag", () => {
    const run = initRepo(dir);
    git = gitRunner(dir);
    commit(run, "初始提交");
    pull(run, 1, "实现模板");
    run("tag", "-a", "v1.0.0", "-m", "首个版本");
    pull(run, 2, "[破坏性] 设置文件结构调整");
    commit(run, "修复导入路径 (#3)");
    run("tag", "v1.1.0-beta.1");
    pull(run, 4, "增加更新通道");
    run("checkout", "-q", "-b", "side");
    commit(run, "侧分支提交");
    run("checkout", "-q", "main");
    run("merge", "-q", "--no-ff", "-m", "Merge branch 'side'", "side");

    expect(previousTag(git, "1.1.0", "HEAD")).toBe("v1.0.0");
    expect(previousTag(git, "1.1.0-beta.2", "HEAD")).toBe("v1.1.0-beta.1");
    expect(previousTag(git, "1.0.0", "HEAD")).toBeNull();

    const entries = collectChanges(git, "v1.0.0", "HEAD");
    expect(entries.map(({ pr, title }) => ({ pr, title }))).toEqual([
      { pr: 2, title: "[破坏性] 设置文件结构调整" },
      { pr: 3, title: "修复导入路径" },
      { pr: 4, title: "增加更新通道" },
    ]);
    expect(groupChanges(entries)).toEqual([
      { label: "破坏性变更", items: ["设置文件结构调整 (#2)"] },
      { label: "修复", items: ["修复导入路径 (#3)"] },
      { label: "变更", items: ["增加更新通道 (#4)"] },
    ]);
    expect(collectChanges(git, null, "v1.0.0").map((e) => e.title)).toEqual([
      "初始提交",
      "实现模板",
    ]);
  });

  it("Release 正文附变更与对比链接，应用内说明可被 tag 说明覆盖", () => {
    const groups = [
      { label: "修复", items: ["修复导入路径 (#3)"] },
      { label: "变更", items: ["增加更新通道 (#4)", "直接提交 (abc1234)"] },
    ];
    const generated = releaseNotes({
      summary: "",
      groups,
      repo: "o/r",
      from: "v1.0.0",
      tag: "v1.1.0",
      fallback: "应用 1.1.0",
    });
    expect(generated.body).toContain("### 修复\n\n- 修复导入路径 (#3)");
    expect(generated.body).toContain(
      "https://github.com/o/r/compare/v1.0.0...v1.1.0",
    );
    expect(generated.app).toBe(
      "修复：\n- 修复导入路径\n\n变更：\n- 增加更新通道\n- 直接提交",
    );
    const overridden = releaseNotes({
      summary: "修复项目导入失败",
      groups,
      repo: "o/r",
      from: null,
      tag: "v1.1.0",
      fallback: "应用 1.1.0",
    });
    expect(overridden.app).toBe("修复项目导入失败");
    expect(overridden.body.startsWith("修复项目导入失败\n\n## 变更")).toBe(
      true,
    );
    expect(overridden.body).not.toContain("compare");
    expect(
      releaseNotes({
        summary: "",
        groups: [],
        repo: "o/r",
        from: null,
        tag: "v1",
        fallback: "应用 1.0.0",
      }).app,
    ).toBe("应用 1.0.0");
  });

  it("应用内说明限制条数与长度", () => {
    const items = Array.from(
      { length: 30 },
      (_, i) => "变更 " + i + " (#" + i + ")",
    );
    const short = renderAppNotes([{ label: "变更", items }]);
    expect((short.match(/^- /gm) ?? []).length).toBe(APP_NOTES_ITEMS);
    expect(short).toMatch(/另有 20 项/);
    const long = renderAppNotes([
      {
        label: "变更",
        items: items.slice(0, 8).map((i) => i + "很长".repeat(60)),
      },
    ]);
    expect(long.length).toBeLessThan(APP_NOTES_LENGTH + 40);
    expect(long).toMatch(/另有 \d+ 项/);
  });

  it("CHANGELOG.md 新版本插在最前，同一版本重写，可读回分组", () => {
    const first = updateChangelog(
      "",
      "1.0.0",
      "2026-01-01",
      "### 变更\n\n- 甲",
    );
    expect(first.startsWith("# 更新日志")).toBe(true);
    const second = updateChangelog(
      first,
      "1.1.0",
      "2026-02-01",
      "### 修复\n\n- 乙 $1",
    );
    expect(second.indexOf("## 1.1.0")).toBeLessThan(second.indexOf("## 1.0.0"));
    const rewritten = updateChangelog(
      second,
      "1.1.0",
      "2026-02-02",
      "### 变更\n\n- 丙",
    );
    expect(rewritten.match(/## 1\.1\.0/g)).toHaveLength(1);
    expect(rewritten).toContain("## 1.1.0 - 2026-02-02");
    expect(rewritten).toContain("## 1.0.0 - 2026-01-01\n\n### 变更\n\n- 甲");
    expect(changelogSection(second, "1.1.0")).toBe("### 修复\n\n- 乙 $1");
    expect(changelogSection(second, "1.1")).toBeNull();
    expect(parseGroups(changelogSection(rewritten, "1.0.0")!)).toEqual([
      { label: "变更", items: ["甲"] },
    ]);
  });
});

const manifest = (version: string) => ({
  version,
  notes: "说明 " + version,
  pub_date: "2026-01-01T00:00:00Z",
  platforms: {
    "windows-x86_64": {
      signature: "sig-" + version,
      url: "https://a/" + version,
    },
  },
});

describe("测试通道与回退清单", () => {
  it("测试通道取较新的版本，正式版高于测试版时也进入测试通道", () => {
    expect(pickChannel(null, manifest("1.1.0-beta.1"))).toMatchObject({
      changed: true,
      manifest: { version: "1.1.0-beta.1" },
    });
    expect(
      pickChannel(manifest("1.1.0-beta.1"), manifest("1.1.0")),
    ).toMatchObject({ changed: true, manifest: { version: "1.1.0" } });
    expect(
      pickChannel(manifest("1.2.0-beta.1"), manifest("1.1.1")),
    ).toMatchObject({ changed: false, manifest: { version: "1.2.0-beta.1" } });
    expect(pickChannel(manifest("1.1.0"), manifest("1.1.0")).changed).toBe(
      false,
    );
    expect(() => pickChannel(null, { version: "1.0.0" })).toThrow(
      /有效的更新清单/,
    );
  });

  it("回退清单沿用好版本的签名，只允许撤回更高的版本", () => {
    const result = rollbackManifest(
      manifest("1.2.0"),
      ["1.3.0", " 1.3.1", "1.3.0"],
      "",
    );
    expect(result).toEqual({
      ...manifest("1.2.0"),
      rollback_from: ["1.3.0", "1.3.1"],
    });
    expect(
      rollbackManifest(
        { ...manifest("1.2.0"), rollback_from: ["9.9.9"] },
        ["1.3.0"],
        "回退说明",
      ),
    ).toMatchObject({ notes: "回退说明", rollback_from: ["1.3.0"] });
    expect(() => rollbackManifest(manifest("1.2.0"), ["1.2.0"], "")).toThrow(
      /不高于/,
    );
    expect(() => rollbackManifest(manifest("1.2.0"), ["v1.3.0"], "")).toThrow(
      /语义化版本/,
    );
    expect(() => rollbackManifest(manifest("1.2.0"), [], "")).toThrow(/--from/);
  });
});

describe("发版脚本命令", { timeout: 60_000 }, () => {
  const cli = (...args: string[]) =>
    spawnSync(process.execPath, ["scripts/release.mjs", ...args], {
      cwd: dir,
      env: cleanEnv(),
      encoding: "utf8",
      windowsHide: true,
    });

  function fixture(pair: Pair, version: string) {
    for (const file of ["scripts/release.mjs", "scripts/lib/release.mjs"]) {
      mkdirSync(path.dirname(path.join(dir, file)), { recursive: true });
      copyFileSync(path.join(repoRoot, file), path.join(dir, file));
    }
    mkdirSync(path.join(dir, "src-tauri"), { recursive: true });
    writeFileSync(
      path.join(dir, "src-tauri/tauri.conf.json"),
      JSON.stringify({ productName: "演示应用", version }),
    );
    writeFileSync(
      path.join(dir, "src-tauri/Cargo.toml"),
      '[package]\nname = "demo-app"\nversion = "' + version + '"\n',
    );
    writeFileSync(
      path.join(dir, "src-tauri/diagnostics.json"),
      JSON.stringify({ enabled: false }),
    );
    writeFileSync(
      path.join(dir, "src-tauri/updater.json"),
      JSON.stringify({
        enabled: true,
        publicKey: pair.publicKey,
        endpoints: {
          stable: "https://github.com/o/r/releases/latest/download/latest.json",
        },
      }),
    );
    writeFileSync(path.join(dir, ".gitignore"), "src-tauri/target/\nout/\n");
  }

  function bundle(pair: Pair, version: string, content = "安装包 " + version) {
    const nsis = path.join(dir, "src-tauri/target/release/bundle/nsis");
    mkdirSync(nsis, { recursive: true });
    const installer = path.join(nsis, "演示应用_" + version + "_x64-setup.exe");
    writeFileSync(installer, content);
    writeFileSync(
      installer + ".sig",
      signFile(
        Buffer.from(content),
        pair,
        "timestamp:1\tfile:" + path.basename(installer),
      ),
    );
    return installer;
  }

  it("生成 latest.json、Release 正文，测试通道与回退清单", () => {
    const pair = keypair();
    fixture(pair, "1.1.0");
    const run = initRepo(dir);
    commit(run, "初始提交");
    run("tag", "v1.0.0");
    pull(run, 7, "增加更新通道");
    pull(run, 8, "修复项目导入");
    run("tag", "-a", "v1.1.0", "-m", "本版修复项目导入");
    bundle(pair, "1.1.0");

    const built = cli(
      "manifest",
      "--tag",
      "v1.1.0",
      "--output",
      "out",
      "--repo",
      "o/r",
    );
    expect(built.stderr).toBe("");
    expect(built.status).toBe(0);
    const latest = JSON.parse(
      readFileSync(path.join(dir, "out/latest.json"), "utf8"),
    );
    expect(latest).toMatchObject({
      version: "1.1.0",
      notes: "本版修复项目导入",
      platforms: {
        "windows-x86_64": {
          url: "https://github.com/o/r/releases/download/v1.1.0/demo-app_1.1.0_x64-setup.exe",
        },
      },
    });
    expect(existsSync(path.join(dir, "out/demo-app_1.1.0_x64-setup.exe"))).toBe(
      true,
    );
    const body = readFileSync(path.join(dir, "out/notes.md"), "utf8");
    expect(body).toContain("本版修复项目导入\n\n## 变更");
    expect(body).toContain("- 修复项目导入 (#8)");
    expect(body).toContain("https://github.com/o/r/compare/v1.0.0...v1.1.0");

    const channel = cli(
      "channel",
      "--manifest",
      "out/latest.json",
      "--current",
      "out/missing-beta.json",
      "--output",
      "out/beta.json",
    );
    expect(channel.status).toBe(0);
    expect(
      JSON.parse(readFileSync(path.join(dir, "out/beta.json"), "utf8")).version,
    ).toBe("1.1.0");
    writeFileSync(
      path.join(dir, "out/newer-beta.json"),
      JSON.stringify(manifest("1.2.0-beta.1")),
    );
    cli(
      "channel",
      "--manifest",
      "out/latest.json",
      "--current",
      "out/newer-beta.json",
      "--output",
      "out/beta.json",
    );
    expect(
      JSON.parse(readFileSync(path.join(dir, "out/beta.json"), "utf8")).version,
    ).toBe("1.2.0-beta.1");

    const rollback = cli(
      "rollback",
      "--manifest",
      "out/latest.json",
      "--from",
      "1.2.0,1.2.1",
      "--output",
      "out/rollback.json",
    );
    expect(rollback.status).toBe(0);
    expect(
      JSON.parse(readFileSync(path.join(dir, "out/rollback.json"), "utf8")),
    ).toEqual({
      ...latest,
      rollback_from: ["1.2.0", "1.2.1"],
    });
  });

  it("安装包被改动或 tag 与版本不符时拒绝生成清单", () => {
    const pair = keypair();
    fixture(pair, "1.1.0");
    const run = initRepo(dir);
    commit(run, "初始提交");
    const installer = bundle(pair, "1.1.0");
    writeFileSync(installer, "被替换的安装包");
    const tampered = cli(
      "manifest",
      "--tag",
      "v1.1.0",
      "--output",
      "out",
      "--repo",
      "o/r",
    );
    expect(tampered.status).toBe(1);
    expect(tampered.stderr).toMatch(/不符/);
    const wrongTag = cli(
      "manifest",
      "--tag",
      "v1.0.9",
      "--output",
      "out",
      "--repo",
      "o/r",
    );
    expect(wrongTag.stderr).toMatch(/不一致/);
  });

  it("changelog 写入 CHANGELOG.md，manifest 优先使用其中的内容；无 tag 的演练以 HEAD 为终点", () => {
    const pair = keypair();
    fixture(pair, "2.0.0");
    const run = initRepo(dir);
    commit(run, "初始提交");
    run("tag", "v1.0.0");
    pull(run, 9, "[破坏性] 调整设置格式");

    expect(cli("changelog", "2.0.0", "--repo", "o/r").status).toBe(0);
    const changelog = readFileSync(path.join(dir, "CHANGELOG.md"), "utf8");
    expect(changelog).toMatch(
      /## 2\.0\.0 - \d{4}-\d{2}-\d{2}\n\n### 破坏性变更\n\n- 调整设置格式 \(#9\)/,
    );
    writeFileSync(
      path.join(dir, "CHANGELOG.md"),
      changelog.replace(
        "- 调整设置格式 (#9)",
        "- 设置文件改为新格式，旧版本无法读取 (#9)",
      ),
    );

    bundle(pair, "2.0.0");
    const built = cli(
      "manifest",
      "--tag",
      "v2.0.0",
      "--output",
      "out",
      "--repo",
      "o/r",
    );
    expect(built.status).toBe(0);
    const latest = JSON.parse(
      readFileSync(path.join(dir, "out/latest.json"), "utf8"),
    );
    expect(latest.notes).toBe(
      "破坏性变更：\n- 设置文件改为新格式，旧版本无法读取",
    );
    expect(readFileSync(path.join(dir, "out/notes.md"), "utf8")).toContain(
      "compare/v1.0.0...v2.0.0",
    );
  });

  it("changelog 可用 --since 指定起点，起点不存在时失败", () => {
    const pair = keypair();
    fixture(pair, "1.0.0");
    const run = initRepo(dir);
    commit(run, "初始提交");
    commit(run, "docs: 设计讨论");
    run("tag", "base");
    pull(run, 3, "新增能力");

    expect(
      cli("changelog", "1.0.0", "--since", "不存在", "--repo", "o/r").status,
    ).toBe(1);
    expect(existsSync(path.join(dir, "CHANGELOG.md"))).toBe(false);

    const result = cli(
      "changelog",
      "1.0.0",
      "--since",
      "base",
      "--repo",
      "o/r",
    );
    expect(result.status).toBe(0);
    expect(result.stdout).toContain("base → HEAD，1 项");
    const changelog = readFileSync(path.join(dir, "CHANGELOG.md"), "utf8");
    expect(changelog).toContain("- 新增能力 (#3)");
    expect(changelog).not.toContain("设计讨论");
  });

  it("演练用临时公钥启用更新配置；正式检查要求签名私钥", () => {
    const pair = keypair();
    fixture(pair, "1.0.0");
    initRepo(dir);
    writeFileSync(
      path.join(dir, "src-tauri/updater.json"),
      JSON.stringify({
        enabled: false,
        publicKey: "",
        endpoints: { stable: "", beta: "" },
      }),
    );
    const missing = cli("preflight", "--tag", "v1.0.0");
    expect(missing.stderr).toMatch(/TAURI_SIGNING_PRIVATE_KEY/);

    writeFileSync(path.join(dir, "rehearsal.key.pub"), pair.publicKey);
    expect(
      cli("rehearse", "--public-key-file", "rehearsal.key.pub", "--repo", "o/r")
        .status,
    ).toBe(0);
    expect(
      JSON.parse(
        readFileSync(path.join(dir, "src-tauri/updater.json"), "utf8"),
      ),
    ).toEqual({
      enabled: true,
      publicKey: pair.publicKey,
      endpoints: {
        stable: "https://github.com/o/r/releases/latest/download/latest.json",
        beta: "https://github.com/o/r/releases/download/updater-beta/beta.json",
      },
    });
    const ok = spawnSync(
      process.execPath,
      ["scripts/release.mjs", "preflight", "--tag", "v1.0.0", "--repo", "o/r"],
      {
        cwd: dir,
        env: { ...cleanEnv(), TAURI_SIGNING_PRIVATE_KEY: "私钥" },
        encoding: "utf8",
        windowsHide: true,
      },
    );
    expect(ok.status).toBe(0);
    expect(ok.stdout).not.toMatch(/::warning/);
    expect(cli("preflight", "--tag", "v1.0.1").stderr).toMatch(/须为 v1\.0\.0/);
  });
});

describe("GitHub PR 标题", () => {
  it("按 PR 号读取标题，失败时抛出原因供调用方退回 git 历史", async () => {
    const requested: string[] = [];
    const titles = await fetchPullTitles("o/r", [3, 4, 3], {
      token: "t",
      fetch: (async (
        url: string,
        init: { headers: Record<string, string> },
      ) => {
        requested.push(url + " " + init.headers.authorization);
        return {
          ok: true,
          status: 200,
          json: async () => ({ title: " [破坏性] 标题 " + url.slice(-1) }),
        };
      }) as unknown as typeof fetch,
    });
    expect(requested).toEqual([
      "https://api.github.com/repos/o/r/pulls/3 Bearer t",
      "https://api.github.com/repos/o/r/pulls/4 Bearer t",
    ]);
    expect([...titles]).toEqual([
      [3, "[破坏性] 标题 3"],
      [4, "[破坏性] 标题 4"],
    ]);
    await expect(
      fetchPullTitles("o/r", [5], {
        fetch: (async () => ({
          ok: false,
          status: 403,
        })) as unknown as typeof fetch,
      }),
    ).rejects.toThrow(/HTTP 403/);
  });
});
