import { spawnSync } from "node:child_process";
import {
  existsSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { parseArgs } from "node:util";
import {
  ICON_FILES,
  IDENTITY_FILES,
  LINEAGE_FILE,
  LOCK_FILES,
  TEMPLATE_REPOSITORY,
  cargoPackageName,
  fail,
  formatLineage,
  lineageRecord,
  readIdentity,
  transformIdentityFile,
  validateIdentity,
  withDefaults,
} from "./lib/product-identity.mjs";

const usage = `用法：pnpm sync-template [选项]

  --ref <分支或 tag>     要合并的模板版本，默认 main
  --remote-url <地址>    template remote 的地址，默认取 ${LINEAGE_FILE} 或模板官方仓库
  --base <提交>          首次接入时派生所对应的模板提交
  --suggest-base         只列出首次接入的候选基点
  --branch <名称>        同步分支名，默认 sync/template-<短提交>
  --dry-run              只报告，不切换分支、不合并`;

const REMOTE = "template";
const MANUAL = 2;
const iconPaths = ICON_FILES.map(([file]) => file);
const PRODUCT_AREA = ["src/product/", "src-tauri/src/product/"];
const inProductArea = (file) =>
  PRODUCT_AREA.some((dir) => file.startsWith(dir));
const PRODUCT_OWNED = ["LICENSE", "CHANGELOG.md"];

function run(cwd, args) {
  const child = spawnSync("git", args, {
    cwd,
    encoding: "utf8",
    windowsHide: true,
    maxBuffer: 256 * 1024 * 1024,
  });
  if (child.error) fail("无法运行 git：" + child.error.message);
  return child;
}

function createGit(cwd) {
  const git = (...args) => {
    const child = run(cwd, args);
    if (child.status !== 0)
      fail(`git ${args[0]} 失败：${(child.stderr || child.stdout).trim()}`);
    return child.stdout;
  };
  git.ok = (...args) => run(cwd, args).status === 0;
  git.try = (...args) => run(cwd, args);
  git.line = (...args) => git(...args).trim();
  git.lines = (...args) =>
    git(...args)
      .split("\n")
      .filter(Boolean);
  return git;
}

const short = (sha) => sha.slice(0, 8);

function preflight(git, root, dryRun) {
  if (!git.ok("symbolic-ref", "-q", "HEAD"))
    fail("当前处于 detached HEAD，请先切换到产品分支。");
  if (!git.ok("rev-parse", "-q", "--verify", "HEAD"))
    fail("当前分支还没有提交。");
  for (const head of [
    "MERGE_HEAD",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
    "REBASE_HEAD",
  ]) {
    if (git.ok("rev-parse", "-q", "--verify", head))
      fail(`有未完成的操作（${head}），请先完成或中止后再同步。`);
  }
  for (const dir of ["rebase-merge", "rebase-apply"]) {
    if (
      existsSync(path.resolve(root, git.line("rev-parse", "--git-path", dir)))
    )
      fail("有未完成的 rebase，请先完成或中止后再同步。");
  }
  if (existsSync(path.join(root, ".ly-product-init")))
    fail("请先核对上次初始化留下的 .ly-product-init/original 备份。");
  const dirty = git.lines("status", "--porcelain", "-uall");
  if (dirty.length && !dryRun)
    fail(
      "工作区有未提交的改动，请先提交或清理：\n" +
        dirty.slice(0, 20).join("\n") +
        (dirty.length > 20 ? `\n……共 ${dirty.length} 项` : ""),
    );
  if (dirty.length)
    console.log("提示：工作区有未提交的改动，报告只按已提交的内容计算。\n");
}

function readLineage(root) {
  const file = path.join(root, LINEAGE_FILE);
  if (!existsSync(file)) return null;
  try {
    return JSON.parse(readFileSync(file, "utf8"));
  } catch (error) {
    return fail(`${LINEAGE_FILE} 无法解析：${error.message}`);
  }
}

function ensureRemote(git, lineage, override) {
  const current = git.try("remote", "get-url", REMOTE);
  if (current.status === 0) {
    if (override && override !== current.stdout.trim())
      git("remote", "set-url", REMOTE, override);
  } else {
    git(
      "remote",
      "add",
      REMOTE,
      override ?? lineage?.repository ?? TEMPLATE_REPOSITORY,
    );
  }
  return git.line("remote", "get-url", REMOTE);
}

function fetchTarget(git, ref) {
  git("fetch", "--no-tags", REMOTE, ref);
  return git.line("rev-parse", "FETCH_HEAD^{commit}");
}

function resolveCommit(git, spec, target) {
  const sha = git.try("rev-parse", "-q", "--verify", spec + "^{commit}");
  if (sha.status !== 0)
    fail(`找不到模板提交 ${spec}，请确认它属于已获取的模板历史。`);
  const commit = sha.stdout.trim();
  if (!git.ok("merge-base", "--is-ancestor", commit, target))
    fail(`${spec} 不在所选模板版本的历史中。`);
  return commit;
}

function productRoots(git) {
  return git.lines("rev-list", "--max-parents=0", "HEAD");
}

function matchByTree(git, target, lineage) {
  const trees = [
    lineage?.derivedFrom?.tree,
    ...productRoots(git)
      .reverse()
      .map((c) => git.line("rev-parse", c + "^{tree}")),
  ].filter(Boolean);
  const history = git
    .lines("log", "--format=%H %T", target)
    .map((l) => l.split(" "));
  for (const tree of trees) {
    const hit = history.find(([, t]) => t === tree);
    if (hit) return hit[0];
  }
  return null;
}

function suggestBases(git, target, limit = 5) {
  const roots = productRoots(git);
  const origin = roots[roots.length - 1];
  const scored = git
    .lines("rev-list", "--max-count=300", target)
    .map((commit) => {
      const stat = git.line("diff", "--shortstat", commit, origin);
      const number = (re) => Number(re.exec(stat)?.[1] ?? 0);
      return {
        commit,
        files: number(/(\d+) files? changed/),
        lines: number(/(\d+) insertions?/) + number(/(\d+) deletions?/),
      };
    })
    .sort((a, b) => a.lines - b.lines || a.files - b.files);
  return scored.slice(0, limit).map((s) => ({
    ...s,
    title: git.line(
      "log",
      "-1",
      "--date=short",
      "--format=%h %ad %s",
      s.commit,
    ),
  }));
}

function printSuggestions(git, target) {
  const roots = productRoots(git);
  console.log(
    `与产品首个提交 ${short(roots[roots.length - 1])} 差异最小的模板提交：`,
  );
  for (const s of suggestBases(git, target))
    console.log(`  ${s.title}（${s.files} 个文件，${s.lines} 行差异）`);
}

function resolveBase(git, target, lineage, values) {
  const merged = git.try("merge-base", "HEAD", target);
  if (merged.status === 0)
    return { base: merged.stdout.trim(), onboarding: false };
  if (values.base)
    return { base: resolveCommit(git, values.base, target), onboarding: true };
  if (lineage?.derivedFrom?.commit)
    return {
      base: resolveCommit(git, lineage.derivedFrom.commit, target),
      onboarding: true,
    };
  const exact = matchByTree(git, target, lineage);
  if (exact) {
    console.log(`按文件树自动识别派生基点：模板 ${short(exact)}`);
    return { base: exact, onboarding: true };
  }
  printSuggestions(git, target);
  return fail(
    "产品与模板尚无共同历史，请用 --base <提交> 指定派生时对应的模板提交。",
  );
}

function productIdentity(git, lineage, base) {
  let identity = lineage?.identity;
  let icon = identity?.icon;
  if (!identity) {
    identity = readIdentity((file) => git("show", "HEAD:" + file));
    const blob = (rev, file) =>
      git.try("rev-parse", "-q", "--verify", `${rev}:${file}`).stdout.trim();
    icon = iconPaths.some((file) => blob("HEAD", file) !== blob(base, file))
      ? "custom"
      : "template";
  }
  try {
    identity = withDefaults(identity);
    validateIdentity(identity);
  } catch (error) {
    fail(
      `无法确定产品身份（${error.message}）。请先运行 init-product 初始化产品。`,
    );
  }
  return { identity, icon };
}

function nameStatus(git, from, to, filter) {
  return git
    .lines(
      "diff",
      "--name-status",
      "--no-renames",
      ...(filter ? ["--diff-filter=" + filter] : []),
      from,
      to,
    )
    .map((line) => {
      const [status, file] = line.split("\t");
      return { status, file };
    });
}

function report(git, { base, target, ref, onboarding, identity }) {
  console.log(`模板版本：${ref} → ${short(target)}`);
  console.log(
    `合并基点：${short(base)}${onboarding ? "（首次接入，将先建立共同历史）" : ""}`,
  );
  console.log(
    `产品身份：${identity.name} / ${identity.package} / ${identity.identifier} / .${identity.projectExtension} / ${identity.urlScheme}://`,
  );
  const commits = git.lines(
    "log",
    "--oneline",
    "--no-merges",
    `${base}..${target}`,
  );
  console.log(`\n模板此后的提交（${commits.length}）：`);
  for (const line of commits) console.log("  " + line);
  const template = nameStatus(git, base, target);
  const product = new Map(
    nameStatus(git, base, "HEAD").map((e) => [e.file, e.status]),
  );
  console.log(`\n模板改动的文件（${template.length}）：`);
  for (const { status, file } of template) console.log(`  ${status} ${file}`);
  const overlap = template.filter((e) => product.has(e.file));
  console.log(`\n产品也改过的文件（${overlap.length}）：`);
  for (const { status, file } of overlap) {
    const mine = product.get(file);
    let note = "可能需要人工合并";
    if (IDENTITY_FILES.includes(file)) note = "身份文件，自动回正";
    else if (iconPaths.includes(file)) note = "图标，已自定义时保留产品版本";
    else if (LOCK_FILES.includes(file))
      note = "锁文件，冲突时取模板版本后重新生成";
    else if (mine === "D" && status === "M") note = "产品已删除，保留删除";
    else if (PRODUCT_OWNED.includes(file)) note = "产品自有文件，保留产品版本";
    else if (inProductArea(file)) note = "产品区，保留产品版本";
    else if (status === "D") note = "模板已删除";
    console.log(`  模板 ${status} / 产品 ${mine}  ${file}  —— ${note}`);
  }
  return commits.length;
}

function unmergedEntries(git) {
  const entries = new Map();
  for (const record of git("ls-files", "-u", "-z")
    .split("\0")
    .filter(Boolean)) {
    const [meta, file] = record.split("\t");
    const stage = meta.split(" ")[2];
    if (!entries.has(file)) entries.set(file, {});
    entries.get(file)[stage] = true;
  }
  return entries;
}

function resolveConflicts(git, root, { identity, icon, mergeBase }) {
  const revision = { 1: mergeBase, 2: "HEAD", 3: "MERGE_HEAD" };
  const write = (file, text) => writeFileSync(path.join(root, file), text);
  const normalized = (file, stage) => {
    const text = git("show", `:${stage}:${file}`);
    const cargoName =
      file === "src-tauri/Cargo.lock"
        ? cargoPackageName(
            git("show", `${revision[stage]}:src-tauri/Cargo.toml`),
          )
        : undefined;
    return transformIdentityFile(file, text, identity, cargoName);
  };
  const result = {
    resolved: [],
    keptDeleted: [],
    regenerate: [],
    keptIcons: [],
    keptProduct: [],
    keptOwned: [],
    remaining: [],
  };
  const temp = mkdtempSync(path.join(tmpdir(), "ly-template-sync-"));
  try {
    for (const [file, stages] of unmergedEntries(git)) {
      if (stages[1] && stages[3] && !stages[2]) {
        git("rm", "-q", "-f", "--", file);
        result.keptDeleted.push(file);
        continue;
      }
      if ((inProductArea(file) || PRODUCT_OWNED.includes(file)) && stages[2]) {
        git("checkout", "--ours", "--", file);
        git("add", "--", file);
        (PRODUCT_OWNED.includes(file)
          ? result.keptOwned
          : result.keptProduct
        ).push(file);
        continue;
      }
      if (
        IDENTITY_FILES.includes(file) &&
        stages[1] &&
        stages[2] &&
        stages[3]
      ) {
        let merged;
        try {
          const parts = [2, 1, 3].map((stage, i) => {
            const part = path.join(temp, String(i));
            writeFileSync(part, normalized(file, stage));
            return part;
          });
          merged = git.try(
            "merge-file",
            "-p",
            "-L",
            "产品",
            "-L",
            "合并基点",
            "-L",
            "模板",
            ...parts,
          );
        } catch {
          merged = null;
        }
        if (merged?.status === 0) {
          write(file, merged.stdout);
          git("add", "--", file);
          result.resolved.push(file);
          continue;
        }
        const conflicts = merged?.status > 0 && merged.status < 128;
        if (conflicts && !LOCK_FILES.includes(file)) write(file, merged.stdout);
      }
      if (LOCK_FILES.includes(file) && stages[2] && stages[3]) {
        let text;
        try {
          text =
            file === "src-tauri/Cargo.lock"
              ? normalized(file, 3)
              : git("show", `:3:${file}`);
        } catch {
          text = git("show", `:3:${file}`);
        }
        write(file, text);
        git("add", "--", file);
        result.regenerate.push(file);
        continue;
      }
      if (iconPaths.includes(file) && stages[2] && icon === "custom") {
        git("checkout", "--ours", "--", file);
        git("add", "--", file);
        result.keptIcons.push(file);
        continue;
      }
      const kind = !stages[3]
        ? "模板已删除"
        : !stages[2]
          ? "产品已删除"
          : !stages[1]
            ? "双方新增"
            : "双方修改";
      result.remaining.push(`${file}（${kind}）`);
    }
  } finally {
    rmSync(temp, { recursive: true, force: true });
  }
  return result;
}

// 许可证与更新日志属于产品自己，模板对它们的改动一律不带入，模板新增时也不加入。
function keepProductOwned(git, mergeBase, result) {
  const blob = (spec) =>
    git.try("rev-parse", "-q", "--verify", spec).stdout.trim();
  for (const file of git
    .lines("diff", "--name-only", "--no-renames", mergeBase, "MERGE_HEAD")
    .filter((f) => PRODUCT_OWNED.includes(f))) {
    const mine = blob(`HEAD:${file}`);
    const current = blob(`:0:${file}`);
    if (current === mine) continue;
    if (mine) git("checkout", "HEAD", "--", file);
    else git("rm", "-q", "-f", "--", file);
    result.keptOwned.push(file);
  }
}

// 产品改过的产品区文件以产品为准，模板对它们的修改只作参考，即使文本能自动合并。
function keepProductArea(git, mergeBase, result) {
  const changed = (rev) =>
    git
      .lines("diff", "--name-only", "--no-renames", mergeBase, rev)
      .filter(inProductArea);
  const mine = new Set(changed("HEAD"));
  const blob = (spec) =>
    git.try("rev-parse", "-q", "--verify", spec).stdout.trim();
  for (const file of changed("MERGE_HEAD")) {
    if (!mine.has(file) || blob(`:0:${file}`) === blob(`HEAD:${file}`))
      continue;
    if (blob(`HEAD:${file}`)) {
      git("checkout", "HEAD", "--", file);
      result.keptProduct.push(file);
    } else {
      git("rm", "-q", "-f", "--", file);
      result.keptDeleted.push(file);
    }
  }
  const added = nameStatus(git, mergeBase, "MERGE_HEAD", "A")
    .map((e) => e.file)
    .filter((file) => inProductArea(file) && !mine.has(file));
  return added;
}

function realignIdentity(git, root, identity) {
  const unmerged = unmergedEntries(git);
  if (unmerged.has("src-tauri/Cargo.toml")) return [];
  const indexed = (file) => git.try("show", ":0:" + file);
  const cargoName = cargoPackageName(git("show", ":0:src-tauri/Cargo.toml"));
  const corrected = [];
  for (const file of IDENTITY_FILES) {
    if (unmerged.has(file)) continue;
    const before = indexed(file);
    if (before.status !== 0) continue;
    let after;
    try {
      after = transformIdentityFile(file, before.stdout, identity, cargoName);
    } catch (error) {
      console.log(`无法自动回正 ${file}：${error.message}`);
      continue;
    }
    if (after !== before.stdout) {
      writeFileSync(path.join(root, file), after);
      git("add", "--", file);
      corrected.push(file);
    }
  }
  return corrected;
}

function list(title, files) {
  if (!files.length) return;
  console.log(title);
  for (const file of files) console.log("  " + file);
}

function sync(values) {
  const top = run(process.cwd(), ["rev-parse", "--show-toplevel"]);
  if (top.status !== 0) fail("当前目录不在 Git 仓库中。");
  const root = path.resolve(top.stdout.trim());
  const git = createGit(root);
  const dryRun = Boolean(values["dry-run"]);
  preflight(git, root, dryRun || values["suggest-base"]);

  const lineage = readLineage(root);
  const url = ensureRemote(git, lineage, values["remote-url"]);
  const ref = values.ref;
  console.log(`获取模板 ${url} ${ref} ……`);
  const target = fetchTarget(git, ref);

  if (values["suggest-base"]) {
    const exact = matchByTree(git, target, lineage);
    if (exact) console.log(`文件树完全一致的模板提交：${short(exact)}`);
    printSuggestions(git, target);
    return;
  }
  if (git.ok("merge-base", "--is-ancestor", target, "HEAD")) {
    console.log(`已包含模板 ${ref}（${short(target)}），无需同步。`);
    return;
  }
  const { base, onboarding } = resolveBase(git, target, lineage, values);
  const { identity, icon } = productIdentity(git, lineage, base);
  report(git, { base, target, ref, onboarding, identity });
  if (dryRun) {
    console.log("\n预览完成，未做任何改动。");
    return;
  }

  const original = git.line("symbolic-ref", "--short", "HEAD");
  const branch = values.branch ?? `sync/template-${short(target)}`;
  if (!git.ok("check-ref-format", "--branch", branch))
    fail("分支名不合法：" + branch);
  if (git.ok("rev-parse", "-q", "--verify", "refs/heads/" + branch))
    fail(`分支 ${branch} 已存在，请删除或用 --branch 指定其他名称。`);
  git("switch", "-q", "-c", branch);
  console.log(`\n已切换到同步分支 ${branch}（原分支 ${original}）。`);
  if (onboarding) {
    git(
      "merge",
      "-q",
      "-s",
      "ours",
      "--allow-unrelated-histories",
      "--no-edit",
      "-m",
      `接入模板历史：以模板 ${short(base)} 为合并基点`,
      base,
    );
    console.log(`已以模板 ${short(base)} 建立共同历史，产品文件未改动。`);
  }
  const merge = git.try(
    "merge",
    "--no-ff",
    "--no-commit",
    "-m",
    `同步模板 ${ref}（${short(target)}）`,
    target,
  );
  if (!git.ok("rev-parse", "-q", "--verify", "MERGE_HEAD"))
    fail(
      "合并未能开始：" +
        (merge.stderr || merge.stdout).trim() +
        `\n可执行 git switch ${original} 后用 git branch -D ${branch} 丢弃同步分支。`,
    );

  const mergeBase = git.line("merge-base", "HEAD", "MERGE_HEAD");
  const result = resolveConflicts(git, root, { identity, icon, mergeBase });
  const addedToProduct = keepProductArea(git, mergeBase, result);
  keepProductOwned(git, mergeBase, result);
  const corrected = realignIdentity(git, root, identity);
  const record = lineageRecord(lineage, identity, icon, {
    repository: url,
    syncedTo: target,
    ...(onboarding
      ? {
          derivedFrom: {
            commit: base,
            tree: lineage?.derivedFrom?.tree ?? null,
          },
        }
      : {}),
  });
  writeFileSync(path.join(root, LINEAGE_FILE), formatLineage(record));
  git("add", "--", LINEAGE_FILE);

  console.log("");
  list("身份文件冲突已按产品身份解决：", result.resolved);
  list("身份文件已回正：", corrected);
  list("产品已删除、模板仍有修改的文件，保留删除：", result.keptDeleted);
  list("保留产品自定义图标：", result.keptIcons);
  list("产品改过的产品区文件，保留产品版本：", result.keptProduct);
  if (result.keptProduct.length)
    console.log(
      `  模板对它们的改动可用 git diff ${short(mergeBase)} ${short(target)} -- <文件> 查看，按需移植`,
    );
  list("许可证与更新日志属于产品，不带入模板的改动：", result.keptOwned);
  list("模板新增的产品区文件，按需保留或删除：", addedToProduct);
  list("锁文件冲突，已暂取模板版本，需要重新生成：", result.regenerate);

  if (!result.remaining.length && !result.regenerate.length) {
    git("commit", "-q", "--no-edit");
    console.log(`\n同步完成，已在 ${branch} 提交合并。`);
    console.log(
      "请运行 pnpm install --frozen-lockfile 与验证命令，审核后合并回产品分支或发起 PR。",
    );
    return;
  }
  list("\n仍需人工处理的冲突：", result.remaining);
  console.log("\n合并尚未提交。处理步骤：");
  const steps = [];
  if (result.remaining.length)
    steps.push("编辑上述文件解决冲突，然后 git add <文件>");
  if (result.regenerate.includes("pnpm-lock.yaml"))
    steps.push(
      "pnpm install 重新生成 pnpm-lock.yaml，然后 git add pnpm-lock.yaml",
    );
  if (result.regenerate.includes("src-tauri/Cargo.lock"))
    steps.push(
      "cargo update -w --manifest-path src-tauri/Cargo.toml 补齐产品依赖，然后 git add src-tauri/Cargo.lock",
    );
  steps.push("git commit --no-edit 完成合并");
  steps.forEach((step, i) => console.log(`  ${i + 1}. ${step}`));
  console.log(
    `放弃本次同步：git merge --abort && git switch ${original} && git branch -D ${branch}`,
  );
  process.exitCode = MANUAL;
}

try {
  const { values } = parseArgs({
    options: {
      ref: { type: "string", default: "main" },
      "remote-url": { type: "string" },
      base: { type: "string" },
      branch: { type: "string" },
      "suggest-base": { type: "boolean" },
      "dry-run": { type: "boolean" },
      help: { type: "boolean" },
    },
  });
  if (values.help) console.log(usage);
  else sync(values);
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
