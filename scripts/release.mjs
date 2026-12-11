import { execFileSync } from "node:child_process";
import { createHash, createPublicKey, verify } from "node:crypto";
import {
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

const root = fileURLToPath(new URL("../", import.meta.url));
const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    tag: { type: "string" },
    repo: { type: "string" },
    output: { type: "string" },
    help: { type: "boolean" },
  },
});
const usage = [
  "node scripts/release.mjs preflight [--tag <tag>] [--repo <owner/repo>]",
  "node scripts/release.mjs config --output <文件>",
  "node scripts/release.mjs manifest --tag <tag> --output <目录> [--repo <owner/repo>]",
].join("\n");
const guide = "见 docs/releasing.md。";
const fail = (message) => {
  throw new Error(message);
};
const read = (relative) => readFileSync(path.join(root, relative), "utf8");
const repository = () =>
  values.repo ||
  process.env.GITHUB_REPOSITORY ||
  fail("请用 --repo 指定 GitHub 仓库（owner/repo）。");

function minisign(base64, what) {
  const lines = Buffer.from(base64.trim(), "base64")
    .toString("utf8")
    .split(/\r?\n/);
  if (!lines[0]?.startsWith("untrusted comment:")) fail(what + "格式无效。");
  return lines;
}

function parsePublicKey(base64, source) {
  const raw = Buffer.from(minisign(base64, source + " ")[1] ?? "", "base64");
  if (raw.length !== 42 || raw.subarray(0, 2).toString() !== "Ed")
    fail(source + " 不是 Tauri 更新公钥，应填写 .pub 文件的完整内容。" + guide);
  const id = Buffer.from(raw.subarray(2, 10));
  return {
    id,
    label: Buffer.from(id).reverse().toString("hex").toUpperCase(),
    key: createPublicKey({
      key: {
        kty: "OKP",
        crv: "Ed25519",
        x: raw.subarray(10).toString("base64url"),
      },
      format: "jwk",
    }),
  };
}

function updaterConfig() {
  const config = JSON.parse(read("src-tauri/updater.json"));
  if (config.enabled !== true)
    fail(
      "src-tauri/updater.json 未启用在线更新，发出的版本将无法自动更新。" +
        guide,
    );
  let endpoint;
  try {
    endpoint = new URL(config.endpoint);
  } catch {
    fail("src-tauri/updater.json 的 endpoint 不是有效地址。" + guide);
  }
  if (endpoint.protocol !== "https:")
    fail("src-tauri/updater.json 的 endpoint 必须使用 HTTPS。");
  if (typeof config.publicKey !== "string" || !config.publicKey.trim())
    fail("src-tauri/updater.json 的 publicKey 为空。" + guide);
  return {
    endpoint: config.endpoint,
    publicKey: config.publicKey.trim(),
    key: parsePublicKey(
      config.publicKey,
      "src-tauri/updater.json 的 publicKey",
    ),
  };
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

function verifySignature(file, signature, publicKey) {
  const [, sigLine, trustedLine, globalLine] = minisign(signature, "更新签名");
  const sig = Buffer.from(sigLine ?? "", "base64"),
    global = Buffer.from(globalLine ?? "", "base64");
  const prefix = "trusted comment: ";
  if (
    sig.length !== 74 ||
    global.length !== 64 ||
    !trustedLine?.startsWith(prefix)
  )
    fail("更新签名格式无效：" + file);
  if (!sig.subarray(2, 10).equals(publicKey.id)) {
    const id = Buffer.from(sig.subarray(2, 10))
      .reverse()
      .toString("hex")
      .toUpperCase();
    fail(
      "更新签名使用的私钥（" +
        id +
        "）与校验公钥（" +
        publicKey.label +
        "）不是同一对，已安装的版本会拒绝这个更新包。",
    );
  }
  const algorithm = sig.subarray(0, 2).toString();
  const data = readFileSync(file);
  const message =
    algorithm === "ED"
      ? createHash("blake2b512").update(data).digest()
      : algorithm === "Ed"
        ? data
        : fail("不支持的更新签名算法：" + algorithm);
  if (!verify(null, message, publicKey.key, sig.subarray(10)))
    fail("安装包内容与更新签名不符：" + file);
  const trusted = trustedLine.slice(prefix.length);
  if (
    !verify(
      null,
      Buffer.concat([sig.subarray(10), Buffer.from(trusted)]),
      publicKey.key,
      global,
    )
  )
    fail("更新签名的可信注释校验失败：" + file);
  return trusted;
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

function tagMessage(tag) {
  const git = (format) =>
    execFileSync(
      "git",
      ["for-each-ref", "--format=" + format, "refs/tags/" + tag],
      { cwd: root, encoding: "utf8", windowsHide: true },
    ).trim();
  try {
    return git("%(objecttype)") === "tag"
      ? git("%(contents:subject)%0a%0a%(contents:body)")
      : "";
  } catch {
    return "";
  }
}

function preflight() {
  const { version } = JSON.parse(read("src-tauri/tauri.conf.json"));
  if (values.tag !== undefined && values.tag !== "v" + version)
    fail("tag " + values.tag + " 须为 v" + version + "。");
  console.log("诊断回传：" + (diagnosticsConfig() ?? "未启用"));
  if (!process.env.TAURI_SIGNING_PRIVATE_KEY?.trim())
    fail(
      "未配置仓库 secret TAURI_SIGNING_PRIVATE_KEY，无法为更新包签名，已停止发版。" +
        guide,
    );
  const { endpoint, key } = updaterConfig();
  console.log("更新源：" + endpoint);
  console.log("更新公钥：" + key.label);
  const repo = values.repo || process.env.GITHUB_REPOSITORY;
  const expected =
    repo &&
    "https://github.com/" + repo + "/releases/latest/download/latest.json";
  if (expected && endpoint !== expected)
    console.log(
      "::warning title=更新源::updater.json 的 endpoint 不是本仓库 Release 的 latest.json（" +
        expected +
        "），请确认已另行托管清单。",
    );
}

function config() {
  const output = values.output || fail(usage);
  const { publicKey } = updaterConfig();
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
  writeFileSync(output, JSON.stringify(override, null, 2) + "\n");
  console.log(
    "构建配置：" +
      output +
      (thumbprint ? "（Authenticode " + thumbprint + "）" : "（未签名）"),
  );
}

function manifest() {
  const tag = values.tag || fail(usage),
    output = values.output || fail(usage);
  const { productName, version } = JSON.parse(
    read("src-tauri/tauri.conf.json"),
  );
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
  const current = updaterConfig().key;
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
  const trusted = verifySignature(installer, signature, key);
  const signed = /(?:^|\t)version:([^\t]*)/.exec(trusted)?.[1];
  if (signed !== undefined && signed !== version)
    fail(
      "更新签名绑定的版本 " + signed + " 与应用版本 " + version + " 不一致。",
    );

  const asset = cargoName() + "_" + version + "_x64-setup.exe";
  const url =
    "https://github.com/" +
    repository() +
    "/releases/download/" +
    encodeURIComponent(tag) +
    "/" +
    asset;
  const notes =
    process.env.RELEASE_NOTES?.trim() ||
    tagMessage(tag) ||
    productName + " " + version;
  const latest = {
    version,
    notes,
    pub_date: new Date().toISOString().replace(/\.\d{3}Z$/, "Z"),
    platforms: { "windows-x86_64": { signature, url } },
  };
  mkdirSync(output, { recursive: true });
  copyFileSync(installer, path.join(output, asset));
  writeFileSync(path.join(output, asset + ".sig"), signature);
  writeFileSync(
    path.join(output, "latest.json"),
    JSON.stringify(latest, null, 2) + "\n",
  );
  writeFileSync(path.join(output, "notes.md"), notes + "\n");
  console.log("安装包：" + asset);
  console.log("签名：" + trusted);
  console.log("下载地址：" + url);
}

try {
  const commands = { preflight, config, manifest };
  if (values.help) console.log(usage);
  else if (positionals.length !== 1 || !Object.hasOwn(commands, positionals[0]))
    fail(usage);
  else commands[positionals[0]]();
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
