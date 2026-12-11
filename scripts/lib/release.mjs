import { execFileSync } from "node:child_process";
import { createHash, createPublicKey, verify } from "node:crypto";

export const guide = "见 docs/releasing.md。";
export const BETA_TAG = "updater-beta";
export const PLATFORM = "windows-x86_64";
export const fail = (message) => {
  throw new Error(message);
};

const SEMVER =
  /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-((?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*)(?:\.(?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*))*))?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$/;

export function parseVersion(text) {
  const match = SEMVER.exec(String(text ?? ""));
  if (!match) return null;
  return {
    core: match.slice(1, 4).map(Number),
    pre: match[4] ? match[4].split(".") : [],
  };
}

function version(text, what) {
  return parseVersion(text) ?? fail(what + "不是语义化版本：" + text);
}

export function compareVersions(a, b) {
  const x = version(a, "版本号"),
    y = version(b, "版本号");
  for (let i = 0; i < 3; i++)
    if (x.core[i] !== y.core[i]) return Math.sign(x.core[i] - y.core[i]);
  if (!x.pre.length || !y.pre.length) return y.pre.length - x.pre.length;
  for (let i = 0; i < Math.max(x.pre.length, y.pre.length); i++) {
    const p = x.pre[i],
      q = y.pre[i];
    if (p === undefined) return -1;
    if (q === undefined) return 1;
    if (p === q) continue;
    const pn = /^\d+$/.test(p),
      qn = /^\d+$/.test(q);
    if (pn && qn) return Math.sign(Number(p) - Number(q));
    if (pn !== qn) return pn ? -1 : 1;
    return p < q ? -1 : 1;
  }
  return 0;
}

export const isPrerelease = (text) => version(text, "版本号").pre.length > 0;

function minisign(base64, what) {
  const lines = Buffer.from(String(base64).trim(), "base64")
    .toString("utf8")
    .split(/\r?\n/);
  if (!lines[0]?.startsWith("untrusted comment:")) fail(what + "格式无效。");
  return lines;
}

export function parsePublicKey(base64, source) {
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

export function verifySignature(data, signature, publicKey, file) {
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

export const githubEndpoints = (repo) => ({
  stable:
    "https://github.com/" + repo + "/releases/latest/download/latest.json",
  beta:
    "https://github.com/" +
    repo +
    "/releases/download/" +
    BETA_TAG +
    "/beta.json",
});

function httpsUrl(value, what) {
  let url;
  try {
    url = new URL(value);
  } catch {
    fail(what + " 不是有效地址。" + guide);
  }
  if (url.protocol !== "https:") fail(what + " 必须使用 HTTPS。");
  return value;
}

export function updaterConfig(text) {
  const file = "src-tauri/updater.json";
  const config = JSON.parse(text);
  if (config.enabled !== true)
    fail(file + " 未启用在线更新，发出的版本将无法自动更新。" + guide);
  const legacy = config.endpoint?.trim() || "";
  const listed = config.endpoints ?? {};
  if (typeof listed !== "object" || Array.isArray(listed))
    fail(file + " 的 endpoints 应为对象。" + guide);
  const stable = listed.stable?.trim() || legacy;
  if (legacy && listed.stable?.trim() && legacy !== listed.stable.trim())
    fail(
      file +
        " 同时填写了 endpoint 与 endpoints.stable 且不一致，请只保留一处。",
    );
  if (!stable) fail(file + " 未填写正式通道地址 endpoints.stable。" + guide);
  const endpoints = { stable: httpsUrl(stable, file + " 的 endpoints.stable") };
  if (listed.beta?.trim())
    endpoints.beta = httpsUrl(listed.beta.trim(), file + " 的 endpoints.beta");
  if (typeof config.publicKey !== "string" || !config.publicKey.trim())
    fail(file + " 的 publicKey 为空。" + guide);
  return {
    endpoints,
    publicKey: config.publicKey.trim(),
    key: parsePublicKey(config.publicKey, file + " 的 publicKey"),
  };
}

export function rehearsalConfig(publicKey, repo) {
  return {
    enabled: true,
    publicKey: publicKey.trim(),
    endpoints: githubEndpoints(repo),
  };
}

export function buildManifest({ version: v, notes, signature, url, pubDate }) {
  version(v, "应用版本");
  return {
    version: v,
    notes,
    pub_date: pubDate.toISOString().replace(/\.\d{3}Z$/, "Z"),
    platforms: { [PLATFORM]: { signature, url } },
  };
}

export function checkManifest(manifest, what) {
  const platform = manifest?.platforms?.[PLATFORM];
  if (
    !parseVersion(manifest?.version) ||
    typeof platform?.signature !== "string" ||
    typeof platform?.url !== "string"
  )
    fail(what + " 不是有效的更新清单（缺少 version 或 " + PLATFORM + "）。");
  return manifest;
}

export function pickChannel(current, next) {
  checkManifest(next, "新版本清单");
  if (!current) return { manifest: next, changed: true };
  checkManifest(current, "测试通道现有清单");
  return compareVersions(next.version, current.version) > 0
    ? { manifest: next, changed: true }
    : { manifest: current, changed: false };
}

export function rollbackManifest(good, from, notes) {
  checkManifest(good, "回退目标清单");
  const versions = [...new Set(from.map((v) => v.trim()).filter(Boolean))];
  if (!versions.length) fail("请用 --from 列出要撤回的版本。");
  for (const bad of versions) {
    version(bad, "要撤回的版本");
    if (compareVersions(bad, good.version) <= 0)
      fail(
        "要撤回的版本 " +
          bad +
          " 不高于回退目标 " +
          good.version +
          "，无需回退。",
      );
  }
  const rest = { ...good };
  delete rest.rollback_from;
  return {
    ...rest,
    ...(notes?.trim() ? { notes: notes.trim() } : {}),
    rollback_from: versions,
  };
}

export function gitRunner(cwd) {
  return (...args) =>
    execFileSync("git", args, {
      cwd,
      encoding: "utf8",
      windowsHide: true,
      stdio: ["ignore", "pipe", "pipe"],
    });
}

export function refExists(git, ref) {
  try {
    git("rev-parse", "--verify", "--quiet", ref + "^{commit}");
    return true;
  } catch {
    return false;
  }
}

export function tagMessage(git, tag) {
  const read = (format) =>
    git("for-each-ref", "--format=" + format, "refs/tags/" + tag).trim();
  try {
    return read("%(objecttype)") === "tag"
      ? read("%(contents:subject)%0a%0a%(contents:body)")
          .replace(/-----BEGIN [A-Z ]*SIGNATURE-----[\s\S]*$/, "")
          .trim()
      : "";
  } catch {
    return "";
  }
}

export function previousTag(git, current, to) {
  const stable = !isPrerelease(current);
  return (
    git("tag", "--merged", to, "--list", "v*")
      .split(/\r?\n/)
      .map((tag) => tag.trim())
      .filter((tag) => parseVersion(tag.slice(1)))
      .filter((tag) => compareVersions(tag.slice(1), current) < 0)
      .filter((tag) => !stable || !isPrerelease(tag.slice(1)))
      .sort((a, b) => compareVersions(b.slice(1), a.slice(1)))[0] ?? null
  );
}

const PULL_MERGE = /^Merge pull request #(\d+) from \S+/;
const SQUASHED = /\s*\(#(\d+)\)$/;

export function collectChanges(git, from, to) {
  const out = git(
    "log",
    "--first-parent",
    "--format=%H%x1f%P%x1f%s%x1f%b%x1e",
    from ? from + ".." + to : to,
  );
  const entries = [];
  for (const record of out.split("\x1e")) {
    const [sha, parents, subject, body] = record
      .replace(/^\s+/, "")
      .split("\x1f");
    if (!sha) continue;
    const merge = parents.trim().split(/\s+/).length > 1;
    const pull = PULL_MERGE.exec(subject);
    if (merge && !pull) continue;
    if (pull) {
      const title = body
        ?.split(/\r?\n/)
        .find((line) => line.trim())
        ?.trim();
      entries.push({
        sha,
        pr: Number(pull[1]),
        title: title || subject.replace(/^Merge pull request #\d+ from /, ""),
      });
    } else {
      const squashed = SQUASHED.exec(subject);
      entries.push({
        sha,
        pr: squashed ? Number(squashed[1]) : null,
        title: subject.replace(SQUASHED, "").trim(),
      });
    }
  }
  return entries.reverse();
}

export async function fetchPullTitles(repo, numbers, { token, fetch: get }) {
  const titles = new Map();
  for (const number of new Set(numbers)) {
    const response = await get(
      "https://api.github.com/repos/" + repo + "/pulls/" + number,
      {
        headers: {
          accept: "application/vnd.github+json",
          "x-github-api-version": "2022-11-28",
          ...(token ? { authorization: "Bearer " + token } : {}),
        },
      },
    );
    if (!response.ok)
      fail("读取 PR #" + number + " 失败：HTTP " + response.status);
    const { title } = await response.json();
    if (typeof title === "string" && title.trim())
      titles.set(number, title.trim());
  }
  return titles;
}

export const BREAKING = "破坏性变更";
export const FIXES = "修复";
export const CHANGES = "变更";

export function groupChanges(entries) {
  const groups = [BREAKING, FIXES, CHANGES].map((label) => ({
    label,
    items: [],
  }));
  for (const { title, pr, sha } of entries) {
    const ref = pr ? " (#" + pr + ")" : " (" + sha.slice(0, 7) + ")";
    const breaking = /^\[破坏性\]\s*/.exec(title);
    const text = breaking ? title.slice(breaking[0].length) : title;
    const group = breaking ? 0 : /^(修复|修正|fix\b)/i.test(text) ? 1 : 2;
    groups[group].items.push(text + ref);
  }
  return groups.filter((g) => g.items.length);
}

export function renderGroups(groups) {
  if (!groups.length) return "### " + CHANGES + "\n\n- 无合入的变更。";
  return groups
    .map(
      (g) =>
        "### " + g.label + "\n\n" + g.items.map((i) => "- " + i).join("\n"),
    )
    .join("\n\n");
}

export function parseGroups(markdown) {
  const groups = [];
  let current = null;
  for (const line of markdown.split(/\r?\n/)) {
    const heading = /^###\s+(.+?)\s*$/.exec(line);
    const item = /^\s*[-*]\s+(.+?)\s*$/.exec(line);
    if (heading) groups.push((current = { label: heading[1], items: [] }));
    else if (item) {
      if (!current) groups.push((current = { label: CHANGES, items: [] }));
      current.items.push(item[1]);
    }
  }
  return groups.filter((g) => g.items.length);
}

export const APP_NOTES_ITEMS = 10;
export const APP_NOTES_LENGTH = 800;

export function renderAppNotes(groups) {
  const lines = [];
  let shown = 0,
    total = 0;
  for (const g of groups) {
    total += g.items.length;
    const items = g.items
      .slice(0, Math.max(0, APP_NOTES_ITEMS - shown))
      .map((i) => "- " + i.replace(/\s*\((?:#\d+|[0-9a-f]{7,40})\)$/, ""));
    if (!items.length) continue;
    shown += items.length;
    lines.push((lines.length ? "\n" : "") + g.label + "：", ...items);
  }
  let text = lines.join("\n");
  if (text.length > APP_NOTES_LENGTH) {
    const cut = text.lastIndexOf("\n", APP_NOTES_LENGTH);
    const kept = text.slice(0, cut > 0 ? cut : APP_NOTES_LENGTH);
    shown = (kept.match(/^- /gm) ?? []).length;
    text = kept;
  }
  if (shown < total)
    text += "\n……另有 " + (total - shown) + " 项，详见发布说明。";
  return text;
}

export const CHANGELOG_HEADER =
  "# 更新日志\n\n由 `pnpm changelog <版本号>` 按合入的 PR 生成，发版前可手工编辑；发版流水线优先使用这里对应版本的内容。\n";

const sectionPattern = (v) =>
  new RegExp(
    "^## " +
      v.replace(/[.+]/g, "\\$&") +
      "(?:\\s.*)?$[\\s\\S]*?(?=^## |(?![\\s\\S]))",
    "m",
  );

export function changelogSection(text, v) {
  const match = sectionPattern(v).exec(text ?? "");
  return match ? match[0].replace(/^.*\r?\n/, "").trim() : null;
}

export function updateChangelog(text, v, date, body) {
  const section = "## " + v + " - " + date + "\n\n" + body.trim() + "\n";
  const current = text?.trim() ? text : CHANGELOG_HEADER;
  const pattern = sectionPattern(v);
  if (pattern.test(current))
    return current.replace(pattern, () => section + "\n").replace(/\n+$/, "\n");
  const first = current.search(/^## /m);
  return first < 0
    ? current.replace(/\n*$/, "\n\n") + section
    : current.slice(0, first) + section + "\n" + current.slice(first);
}

export function releaseNotes({ summary, groups, repo, from, tag, fallback }) {
  const changes = renderGroups(groups);
  const compare =
    repo && from
      ? "\n\n**完整变更**：https://github.com/" +
        repo +
        "/compare/" +
        from +
        "..." +
        tag
      : "";
  return {
    body:
      (summary ? summary + "\n\n" : "") +
      "## 变更\n\n" +
      changes +
      compare +
      "\n",
    app: summary || renderAppNotes(groups) || fallback,
  };
}
