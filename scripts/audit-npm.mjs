import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const ignoreFile = "pnpm-audit-ignore.json";
const levels = ["info", "low", "moderate", "high", "critical"];
const failLevel = "moderate";
const maxDays = 92;
const today = new Date().toISOString().slice(0, 10);
const errors = [];

const { ignore = [] } = JSON.parse(
  readFileSync(join(root, ignoreFile), "utf8"),
);
const active = new Map();
for (const entry of ignore) {
  const label = `${ignoreFile} 中的 ${entry.id ?? "(缺少 id)"}`;
  if (!/^GHSA(-[0-9a-z]{4}){3}$/.test(entry.id ?? "")) {
    errors.push(`${label}：id 须为 GHSA-xxxx-xxxx-xxxx`);
    continue;
  }
  if (!entry.reason?.trim()) errors.push(`${label}：缺少 reason`);
  const expiry = /^\d{4}-\d{2}-\d{2}$/.test(entry.expiry ?? "")
    ? entry.expiry
    : null;
  if (!expiry || Number.isNaN(Date.parse(expiry))) {
    errors.push(`${label}：expiry 须为 YYYY-MM-DD`);
  } else if (expiry < today) {
    errors.push(`${label}：已于 ${expiry} 到期，复查后续期或移除`);
  } else if ((Date.parse(expiry) - Date.parse(today)) / 86400000 > maxDays) {
    errors.push(`${label}：expiry 距今不得超过 ${maxDays} 天`);
  } else {
    active.set(entry.id, entry);
  }
}

const run = spawnSync("pnpm audit --json", {
  cwd: root,
  encoding: "utf8",
  shell: true,
  maxBuffer: 64 * 1024 * 1024,
});
let report;
try {
  report = JSON.parse(run.stdout);
} catch {
  process.stderr.write(run.stderr ?? "");
  process.stderr.write(run.stdout ?? "");
  console.error("pnpm audit 没有返回可解析的报告，可能是网络或注册表故障");
  process.exit(1);
}
if (!report.advisories) {
  console.error(JSON.stringify(report, null, 2));
  console.error("pnpm audit 返回了错误");
  process.exit(1);
}

const seen = new Set();
const failing = [];
for (const advisory of Object.values(report.advisories)) {
  const id = advisory.github_advisory_id;
  const versions = [...new Set(advisory.findings.map((f) => f.version))];
  const line = `[${advisory.severity}] ${id} ${advisory.module_name} ${versions.join("、")}：${advisory.title}（修复版本 ${advisory.patched_versions}）${advisory.url}`;
  seen.add(id);
  if (active.has(id)) {
    console.log(`已忽略 ${line}`);
  } else if (levels.indexOf(advisory.severity) >= levels.indexOf(failLevel)) {
    failing.push(line);
  } else {
    console.log(`低于 ${failLevel}，仅提示 ${line}`);
  }
}
for (const id of active.keys()) {
  if (!seen.has(id))
    console.warn(`${ignoreFile} 中的 ${id} 已不再出现，应移除`);
}
for (const line of failing) console.error(line);
for (const error of errors) console.error(error);
if (failing.length || errors.length) process.exit(1);
console.log("npm 依赖审计通过");
