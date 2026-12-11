import { spawnSync } from "node:child_process";
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { ICON_FILES, IDENTITY_FILES, LINEAGE_FILE, cargoPackageName, fail, formatLineage, lineageRecord, transformIdentityFile, validateIdentity, withDefaults } from "./lib/product-identity.mjs";

const root = fileURLToPath(new URL("../", import.meta.url));
const { values } = parseArgs({ options: {
  name: { type: "string" }, package: { type: "string" }, identifier: { type: "string" },
  "project-extension": { type: "string" }, "url-scheme": { type: "string" }, icon: { type: "string" }, "dry-run": { type: "boolean" }, help: { type: "boolean" },
} });
const usage = "node scripts/init-product.mjs --name <产品名> --package <包名> --identifier <反向域名> --project-extension <项目包扩展名> [--url-scheme <协议链接 scheme，默认取应用标识>] [--icon <方形 PNG>] [--dry-run]";

function checkFile(relative, allowMissing = false) {
  let absolute = root;
  for (const part of relative.split("/")) {
    absolute = path.join(absolute, part);
    if (allowMissing && !existsSync(absolute)) return absolute;
    if (lstatSync(absolute).isSymbolicLink()) fail("目标文件或目录是链接：" + relative);
  }
  return absolute;
}

function headTree() {
  const child = spawnSync("git", ["rev-parse", "--verify", "-q", "HEAD^{tree}"], { cwd:root, encoding:"utf8", windowsHide:true });
  return child.status === 0 ? child.stdout.trim() : null;
}

function plan() {
  const identity = withDefaults({ name: values.name, package: values.package, identifier: values.identifier, projectExtension: values["project-extension"], urlScheme: values["url-scheme"] });
  validateIdentity(identity);

  const changes = [];
  const edit = (relative, transform) => {
    const filename = checkFile(relative), before = readFileSync(filename);
    const after = Buffer.from(transform(before));
    if (!before.equals(after)) changes.push({ relative, filename, before, after });
  };
  const cargoName = cargoPackageName(readFileSync(checkFile("src-tauri/Cargo.toml"), "utf8"));
  for (const relative of IDENTITY_FILES) {
    edit(relative, b => transformIdentityFile(relative, b.toString(), identity, cargoName));
  }

  if (values.icon) {
    const input = path.resolve(values.icon);
    if (path.extname(input).toLowerCase() !== ".png") fail("图标输入须为方形 PNG。");
    const png = readFileSync(input);
    if (png.length < 24 || !png.subarray(0,8).equals(Buffer.from("89504e470d0a1a0a", "hex")) ||
        png.readUInt32BE(16) !== png.readUInt32BE(20)) fail("图标输入须为方形 PNG。");
    const dir = mkdtempSync(path.join(tmpdir(), "ly-template-icon-"));
    try {
      const require = createRequire(import.meta.url);
      const cli = path.join(path.dirname(require.resolve("@tauri-apps/cli/package.json")), "tauri.js");
      const child = spawnSync(process.execPath, [cli,"icon",input,"--output",dir], { cwd:root, encoding:"utf8", windowsHide:true });
      if (child.error || child.status !== 0) fail("生成图标失败：" + (child.error?.message || child.stderr));
      for (const [file, generated] of ICON_FILES) {
        edit(file, () => readFileSync(path.join(dir, generated)));
      }
    } finally { rmSync(dir,{ recursive:true, force:true }); }
  }

  const lineageFile = checkFile(LINEAGE_FILE, true);
  const before = existsSync(lineageFile) ? readFileSync(lineageFile) : null;
  const existing = before && JSON.parse(before);
  const icon = values.icon || existing?.identity?.icon === "custom" ? "custom" : "template";
  const record = lineageRecord(existing, identity, icon);
  if (!existing?.derivedFrom?.tree && !existing?.derivedFrom?.commit) record.derivedFrom = { commit: null, tree: headTree() };
  const after = Buffer.from(formatLineage(record));
  if (!before?.equals(after)) changes.push({ relative: LINEAGE_FILE, filename: lineageFile, before, after });
  return changes;
}

function apply(changes) {
  const backup = path.join(root,".ly-product-init");
  mkdirSync(backup);
  const applied = [];
  let keepBackup = false;
  const unchanged = change => change.before === null ? !existsSync(change.filename) : readFileSync(checkFile(change.relative)).equals(change.before);
  try {
    for (const [index, change] of changes.entries()) {
      if (change.before !== null) {
        const saved = path.join(backup,"original",change.relative);
        mkdirSync(path.dirname(saved), { recursive:true });
        writeFileSync(saved,change.before, { flag:"wx" });
      }
      writeFileSync(path.join(backup,"new-" + index),change.after, { flag:"wx" });
    }
    for (const [index, change] of changes.entries()) {
      if (!unchanged(change)) fail("文件在初始化期间被修改：" + change.relative);
      renameSync(path.join(backup,"new-" + index), change.filename);
      applied.push(change);
    }
  } catch (error) {
    for (const change of applied.reverse()) {
      try {
        if (!readFileSync(checkFile(change.relative)).equals(change.after)) fail("文件已再次修改");
        if (change.before === null) rmSync(change.filename);
        else renameSync(path.join(backup,"original",change.relative),change.filename);
      } catch {
        keepBackup = true;
      }
    }
    if (keepBackup) console.error("有文件无法自动回滚，原文保存在 " + backup);
    throw error;
  } finally {
    if (!keepBackup) rmSync(backup,{ recursive:true, force:true });
  }
}

try {
  if (values.help) {
    console.log(usage);
  } else {
    if (existsSync(path.join(root, ".ly-product-init"))) fail("请先核对上次初始化留下的 .ly-product-init/original 备份。");
    const changes = plan();
    if (changes.length) {
      for (const { relative } of changes) console.log(relative);
      if (values["dry-run"]) console.log("预览完成。");
      else {
        apply(changes);
        console.log("产品初始化完成。");
        console.log("提示：LICENSE 仍是模板的版权声明，请替换为产品自己的许可证与版权人；CHANGELOG.md 记录的是模板的版本，请删除后在首次发版时用 pnpm changelog 重新生成。见 docs/initialization.md。");
      }
    } else console.log("配置与目标一致。");
  }
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
