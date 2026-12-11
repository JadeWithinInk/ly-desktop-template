import {
  appendFileSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  writeFileSync,
} from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import {
  buildManifest,
  changelogSection,
  checkManifest,
  collectChanges,
  fail,
  fetchPullTitles,
  githubEndpoints,
  gitRunner,
  groupChanges,
  parseGroups,
  parsePublicKey,
  parseVersion,
  pickChannel,
  previousTag,
  refExists,
  rehearsalConfig,
  releaseNotes,
  renderGroups,
  rollbackManifest,
  tagMessage,
  updateChangelog,
  updaterConfig,
  verifySignature,
} from "./lib/release.mjs";

const root = fileURLToPath(new URL("../", import.meta.url));
const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    tag: { type: "string" },
    repo: { type: "string" },
    output: { type: "string" },
    manifest: { type: "string" },
    current: { type: "string" },
    from: { type: "string" },
    since: { type: "string" },
    notes: { type: "string" },
    "public-key-file": { type: "string" },
    github: { type: "boolean" },
    help: { type: "boolean" },
  },
});
const usage = [
  "node scripts/release.mjs preflight [--tag <tag>] [--repo <owner/repo>]",
  "node scripts/release.mjs rehearse --public-key-file <公钥文件> [--repo <owner/repo>]",
  "node scripts/release.mjs config --output <文件>",
  "node scripts/release.mjs manifest --tag <tag> --output <目录> [--repo <owner/repo>] [--github]",
  "node scripts/release.mjs channel --manifest <latest.json> --output <beta.json> [--current <文件或地址>]",
  "node scripts/release.mjs rollback --manifest <好版本的 latest.json> --from <坏版本,…> --output <文件> [--notes <说明>]",
  "node scripts/release.mjs changelog <版本号> [--since <提交或 tag>] [--github] [--repo <owner/repo>]",
].join("\n");
const read = (relative) => readFileSync(path.join(root, relative), "utf8");
const git = gitRunner(root);
const config = () => updaterConfig(read("src-tauri/updater.json"));
const readJson = (file) => JSON.parse(readFileSync(file, "utf8"));
const writeJson = (file, value) => {
  mkdirSync(path.dirname(path.resolve(file)), { recursive: true });
  writeFileSync(file, JSON.stringify(value, null, 2) + "\n");
};
const output = (name, value) => {
  if (process.env.GITHUB_OUTPUT)
    appendFileSync(process.env.GITHUB_OUTPUT, name + "=" + value + "\n");
};

function repository(required = true) {
  if (values.repo) return values.repo;
  if (process.env.GITHUB_REPOSITORY) return process.env.GITHUB_REPOSITORY;
  try {
    const url = git("remote", "get-url", "origin").trim();
    const match = /github\.com[:/]([^/]+\/[^/]+?)(?:\.git)?$/.exec(url);
    if (match) return match[1];
  } catch {
    // 没有 origin 时按调用方要求处理
  }
  return required ? fail("请用 --repo 指定 GitHub 仓库（owner/repo）。") : null;
}

function diagnosticsConfig() {
  const file = "src-tauri/diagnostics.json";
  const config = JSON.parse(read(file));
  const known = ["enabled", "endpoint", "product", "headers", "maxBytes"];
  const unknown = Object.keys(config).filter((k) => !known.includes(k));
  if (unknown.length) fail(file + " 含未知字段：" + unknown.join("、"));
  if (config.enabled !== true) return null;
  const guide = "见 docs/diagnostics.md。";
  let endpoint;
  try {
    endpoint = new URL(config.endpoint);
  } catch {
    fail(file + " 的 endpoint 不是有效地址。" + guide);
  }
  if (endpoint.protocol !== "https:")
    fail(file + " 的 endpoint 必须使用 HTTPS。");
  if (endpoint.username || endpoint.password)
    fail(file + " 的 endpoint 不能包含用户名或密码，请改用 headers。");
  if (!/^[A-Za-z0-9._-]{0,64}$/.test(config.product ?? ""))
    fail(file + " 的 product 只能含字母、数字、.、-、_，最长 64 个字符。");
  const reserved = [
    "host",
    "content-type",
    "content-length",
    "transfer-encoding",
    "connection",
    "expect",
    "user-agent",
    "idempotency-key",
  ];
  for (const [name, value] of Object.entries(config.headers ?? {})) {
    if (
      !/^[!#$%&'*+.^_`|~0-9A-Za-z-]+$/.test(name) ||
      typeof value !== "string"
    )
      fail(file + " 的请求头 " + name + " 无效。");
    if (reserved.includes(name.toLowerCase()))
      fail(file + " 的请求头 " + name + " 由应用设置，不能在配置中指定。");
  }
  const max = config.maxBytes ?? 32 * 1024 * 1024;
  if (!Number.isInteger(max) || max < 1024 * 1024 || max > 512 * 1024 * 1024)
    fail(file + " 的 maxBytes 应在 1 MiB 到 512 MiB 之间。");
  return endpoint.href;
}

function appVersion() {
  return JSON.parse(read("src-tauri/tauri.conf.json"));
}

function cargoName() {
  const block = read("src-tauri/Cargo.toml")
    .split(/(?=^\[)/m)
    .find((b) => b.startsWith("[package]"));
  return (
    /^name\s*=\s*"([^"]+)"/m.exec(block ?? "")?.[1] ??
    fail("无法读取 Cargo 包名。")
  );
}

async function changes(version, to) {
  if (values.since !== undefined && !refExists(git, values.since))
    fail("--since 指定的提交或 tag 不存在：" + values.since);
  const from = values.since ?? previousTag(git, version, to);
  const entries = collectChanges(git, from, to);
  if (values.github) {
    const repo = repository();
    try {
      const titles = await fetchPullTitles(
        repo,
        entries.filter((e) => e.pr).map((e) => e.pr),
        {
          token: process.env.GH_TOKEN || process.env.GITHUB_TOKEN,
          fetch: globalThis.fetch,
        },
      );
      for (const entry of entries)
        if (titles.has(entry.pr)) entry.title = titles.get(entry.pr);
    } catch (error) {
      console.log(
        "::warning title=更新日志::无法从 GitHub 读取 PR 标题，改用 git 历史：" +
          error.message,
      );
    }
  }
  console.log(
    "更新日志范围：" +
      (from ?? "仓库起点") +
      " → " +
      to +
      "，" +
      entries.length +
      " 项",
  );
  return { from, groups: groupChanges(entries) };
}

function preflight() {
  const { version, bundle } = appVersion();
  if (values.tag !== undefined && values.tag !== "v" + version)
    fail("tag " + values.tag + " 须为 v" + version + "。");
  console.log("诊断回传：" + (diagnosticsConfig() ?? "未启用"));
  if (!process.env.TAURI_SIGNING_PRIVATE_KEY?.trim())
    fail(
      "未配置仓库 secret TAURI_SIGNING_PRIVATE_KEY，无法为更新包签名，已停止发版。见 docs/releasing.md。",
    );
  const { endpoints, key } = config();
  console.log("正式通道：" + endpoints.stable);
  console.log("测试通道：" + (endpoints.beta ?? "未配置"));
  console.log("更新公钥：" + key.label);
  const repo = repository(false);
  if (repo) {
    const expected = githubEndpoints(repo);
    for (const channel of ["stable", "beta"])
      if (endpoints[channel] && endpoints[channel] !== expected[channel])
        console.log(
          "::warning title=更新源::updater.json 的 endpoints." +
            channel +
            " 不是本仓库 Release 上的清单（" +
            expected[channel] +
            "），请确认已另行托管清单。",
        );
  }
  if (bundle?.windows?.allowDowngrades === false)
    console.log(
      "::warning title=回退::tauri.conf.json 设置了 bundle.windows.allowDowngrades = false，回退清单将无法安装更低版本。",
    );
}

function rehearse() {
  const file = values["public-key-file"] || fail(usage);
  const updater = rehearsalConfig(readFileSync(file, "utf8"), repository());
  const { label } = parsePublicKey(updater.publicKey, file);
  writeJson(path.join(root, "src-tauri/updater.json"), updater);
  console.log(
    "演练：已用临时公钥 " +
      label +
      " 启用 src-tauri/updater.json（仅限本次构建，不要提交）。",
  );
}

function buildConfig() {
  const file = values.output || fail(usage);
  const { publicKey } = config();
  const override = {
    bundle: { createUpdaterArtifacts: true },
    plugins: { updater: { pubkey: publicKey } },
  };
  const thumbprint = process.env.WINDOWS_CERTIFICATE_THUMBPRINT?.trim();
  if (thumbprint) {
    override.bundle.windows = {
      certificateThumbprint: thumbprint,
      digestAlgorithm: "sha256",
      timestampUrl:
        process.env.WINDOWS_TIMESTAMP_URL?.trim() ||
        "http://timestamp.digicert.com",
      tsp: true,
    };
  }
  writeJson(file, override);
  console.log(
    "构建配置：" +
      file +
      (thumbprint ? "（Authenticode " + thumbprint + "）" : "（未签名）"),
  );
}

async function manifest() {
  const tag = values.tag || fail(usage),
    dir = values.output || fail(usage);
  const { productName, version } = appVersion();
  if (tag !== "v" + version)
    fail("tag " + tag + " 与应用版本 " + version + " 不一致。");
  const bundle = path.join(root, "src-tauri/target/release/bundle/nsis");
  const installers = existsSync(bundle)
    ? readdirSync(bundle).filter((f) =>
        f.endsWith("_" + version + "_x64-setup.exe"),
      )
    : [];
  if (installers.length !== 1)
    fail("未能在 " + bundle + " 唯一找到 " + version + " 的 NSIS 安装包。");
  const installer = path.join(bundle, installers[0]);
  if (!existsSync(installer + ".sig"))
    fail(
      "缺少更新签名 " +
        installer +
        ".sig，请确认构建启用了 createUpdaterArtifacts。",
    );
  const signature = readFileSync(installer + ".sig", "utf8").trim();
  const previous = process.env.UPDATER_PREVIOUS_PUBLIC_KEY?.trim();
  const current = config().key;
  const key = previous
    ? parsePublicKey(previous, "UPDATER_PREVIOUS_PUBLIC_KEY")
    : current;
  if (previous)
    console.log(
      "::warning title=更新密钥轮换::按 UPDATER_PREVIOUS_PUBLIC_KEY（" +
        key.label +
        "）校验更新签名，本版本内置新公钥 " +
        current.label +
        "。",
    );
  const trusted = verifySignature(
    readFileSync(installer),
    signature,
    key,
    installer,
  );
  const signed = /(?:^|\t)version:([^\t]*)/.exec(trusted)?.[1];
  if (signed !== undefined && signed !== version)
    fail(
      "更新签名绑定的版本 " + signed + " 与应用版本 " + version + " 不一致。",
    );

  const repo = repository();
  const asset = cargoName() + "_" + version + "_x64-setup.exe";
  const url =
    "https://github.com/" +
    repo +
    "/releases/download/" +
    encodeURIComponent(tag) +
    "/" +
    asset;
  const to = refExists(git, "refs/tags/" + tag) ? "refs/tags/" + tag : "HEAD";
  const summary = process.env.RELEASE_NOTES?.trim() || tagMessage(git, tag);
  const curated = changelogSection(
    existsSync(path.join(root, "CHANGELOG.md")) ? read("CHANGELOG.md") : "",
    version,
  );
  const { from, groups } = await changes(version, to);
  if (curated) console.log("使用 CHANGELOG.md 中 " + version + " 一节的内容。");
  const notes = releaseNotes({
    summary,
    groups: curated ? parseGroups(curated) : groups,
    repo,
    from,
    tag,
    fallback: productName + " " + version,
  });
  const latest = buildManifest({
    version,
    notes: notes.app,
    signature,
    url,
    pubDate: new Date(),
  });
  mkdirSync(dir, { recursive: true });
  copyFileSync(installer, path.join(dir, asset));
  writeFileSync(path.join(dir, asset + ".sig"), signature);
  writeJson(path.join(dir, "latest.json"), latest);
  writeFileSync(path.join(dir, "notes.md"), notes.body);
  console.log("安装包：" + asset);
  console.log("签名：" + trusted);
  console.log("下载地址：" + url);
  console.log("应用内说明：\n" + notes.app);
}

async function loadCurrent(source) {
  if (!/^https:\/\//.test(source))
    return existsSync(source) ? readJson(source) : null;
  const response = await fetch(source, { redirect: "follow" });
  if (response.status === 404) return null;
  if (!response.ok)
    fail("读取测试通道现有清单失败：HTTP " + response.status + " " + source);
  return response.json();
}

async function channel() {
  const next = readJson(values.manifest || fail(usage));
  const file = values.output || fail(usage);
  const source = values.current ?? config().endpoints.beta;
  if (!source) {
    console.log("updater.json 未配置测试通道，跳过。");
    output("changed", "false");
    return;
  }
  const current = await loadCurrent(source);
  const { manifest: picked, changed } = pickChannel(current, next);
  writeJson(file, picked);
  output("changed", String(changed));
  console.log(
    changed
      ? "测试通道更新为 " +
          picked.version +
          (current ? "（原为 " + current.version + "）" : "")
      : "测试通道保持 " + picked.version + "，不低于 " + next.version + "。",
  );
}

function rollback() {
  const good = checkManifest(
    readJson(values.manifest || fail(usage)),
    values.manifest,
  );
  const result = rollbackManifest(
    good,
    (values.from || fail(usage)).split(","),
    values.notes,
  );
  writeJson(values.output || fail(usage), result);
  console.log(
    "回退清单：" +
      result.rollback_from.join("、") +
      " → " +
      result.version +
      "，写入 " +
      values.output,
  );
}

async function changelog() {
  const version = positionals[1] || fail(usage);
  if (!parseVersion(version))
    fail("版本号须为语义化版本，不带 v 前缀：" + version);
  const { groups } = await changes(version, "HEAD");
  const file = path.join(root, "CHANGELOG.md");
  const before = existsSync(file) ? readFileSync(file, "utf8") : "";
  writeFileSync(
    file,
    updateChangelog(
      before,
      version,
      new Date().toISOString().slice(0, 10),
      renderGroups(groups),
    ),
  );
  console.log(
    "已写入 CHANGELOG.md 的 " +
      version +
      " 一节，请核对后随版本号修改一起提交。",
  );
}

try {
  const commands = {
    preflight,
    rehearse,
    config: buildConfig,
    manifest,
    channel,
    rollback,
    changelog,
  };
  const name = positionals[0];
  const arity = name === "changelog" ? 2 : 1;
  if (values.help) console.log(usage);
  else if (positionals.length !== arity || !Object.hasOwn(commands, name))
    fail(usage);
  else await commands[name]();
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
