import { readFileSync, readdirSync } from "node:fs";
import { join, relative, sep } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const rustDir = join(root, "src-tauri", "src");
const macroFile = join(rustDir, "invoke.rs");
const sides = {
  framework: {
    label: "框架",
    entry: join(rustDir, "main.rs"),
    table: join(root, "src", "commands.ts"),
    type: "FrameworkCommands",
  },
  product: {
    label: "产品",
    entry: join(rustDir, "product", "mod.rs"),
    table: join(root, "src", "product", "commands.ts"),
    type: "ProductCommands",
  },
};
const productDir = join(rustDir, "product");
const injected = new Set([
  "State",
  "AppHandle",
  "Window",
  "WebviewWindow",
  "Webview",
  "Request",
  "CommandScope",
  "GlobalScope",
]);

class CheckError extends Error {}
const shown = (file) => relative(root, file).replaceAll("\\", "/");

// 把注释和字面量内容替换为空格，保持偏移不变，后续只需按括号配对解析。
function mask(text, rust) {
  const out = text.split("");
  const blank = (from, to) => {
    for (let k = from; k < to; k++) if (out[k] !== "\n") out[k] = " ";
  };
  let i = 0;
  while (i < text.length) {
    const ch = text[i];
    if (text.startsWith("//", i)) {
      const end = text.indexOf("\n", i);
      const stop = end < 0 ? text.length : end;
      blank(i, stop);
      i = stop;
    } else if (text.startsWith("/*", i)) {
      let depth = 1;
      let k = i + 2;
      while (k < text.length && depth) {
        if (rust && text.startsWith("/*", k)) {
          depth++;
          k += 2;
        } else if (text.startsWith("*/", k)) {
          depth--;
          k += 2;
        } else k++;
      }
      blank(i, k);
      i = k;
    } else if (
      rust &&
      /^b?r#*"/.test(text.slice(i, i + 40)) &&
      !/\w/.test(text[i - 1] ?? "")
    ) {
      const open = /^b?r(#*)"/.exec(text.slice(i, i + 40));
      const close = '"' + open[1];
      const end = text.indexOf(close, i + open[0].length);
      const stop = end < 0 ? text.length : end;
      blank(i + open[0].length, stop);
      i = stop + close.length;
    } else if (ch === '"' || (!rust && (ch === "'" || ch === "`"))) {
      let k = i + 1;
      while (k < text.length && text[k] !== ch) k += text[k] === "\\" ? 2 : 1;
      blank(i + 1, k);
      i = k + 1;
    } else if (rust && ch === "'") {
      const literal = /^'(?:\\.[^']*|[^'\\])'/u.exec(text.slice(i, i + 16));
      if (literal) blank(i + 1, i + literal[0].length - 1);
      i += literal ? literal[0].length : 1;
    } else i++;
  }
  return out.join("");
}

function closing(code, open, file) {
  let depth = 0;
  for (let i = open; i < code.length; i++) {
    if ("([{".includes(code[i])) depth++;
    else if (")]}".includes(code[i]) && --depth === 0) return i;
  }
  throw new CheckError(`${shown(file)}：括号未闭合`);
}

function split(code, separators) {
  const parts = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i < code.length; i++) {
    const ch = code[i];
    if (ch === ">" && "-=".includes(code[i - 1])) continue;
    if ("([{<".includes(ch)) depth++;
    else if (")]}>".includes(ch)) depth--;
    else if (!depth && separators.includes(ch)) {
      parts.push(code.slice(start, i));
      start = i + 1;
    }
  }
  parts.push(code.slice(start));
  return parts.map((part) => part.trim()).filter(Boolean);
}

function rustFiles(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return rustFiles(path);
    return entry.name.endsWith(".rs") ? [path] : [];
  });
}

const camel = (name) =>
  name
    .split("_")
    .filter(Boolean)
    .map((word, i) => (i ? word[0].toUpperCase() + word.slice(1) : word))
    .join("");

function rustCommands() {
  const registered = new Map();
  const defined = new Map();
  const problems = [];
  for (const file of rustFiles(rustDir)) {
    if (file === macroFile) continue;
    const source = readFileSync(file, "utf8");
    const code = mask(source, true);
    const side = file.startsWith(productDir + sep) ? "product" : "framework";
    for (const macro of code.matchAll(/\bgenerate_handler\s*!/g))
      problems.push(
        `${shown(file)}:${lineOf(code, macro.index)}：直接使用了 generate_handler!，请改用 commands! 在${sides.framework.label}或${sides.product.label}入口登记`,
      );
    for (const macro of code.matchAll(/\bcommands\s*!\s*[[({]/g)) {
      const open = macro.index + macro[0].length - 1;
      for (const path of split(
        code.slice(open + 1, closing(code, open, file)),
        ",",
      )) {
        const name = path.split("::").pop().trim();
        const at = { side, file };
        if (registered.has(name))
          problems.push(
            `${name}：重复登记（${[registered.get(name), at].map((r) => shown(r.file)).join("、")}）`,
          );
        else registered.set(name, at);
      }
    }
    for (const attribute of code.matchAll(/#\s*\[\s*tauri\s*::\s*command\b/g)) {
      const attributeEnd = closing(
        code,
        code.indexOf("[", attribute.index),
        file,
      );
      const options = source.slice(attribute.index, attributeEnd);
      if (/\brename\s*=/.test(options))
        problems.push(
          `${shown(file)}:${lineOf(code, attribute.index)}：不支持 #[tauri::command(rename = ...)]，命令按函数名分派，请直接修改函数名`,
        );
      let at = attributeEnd + 1;
      for (;;) {
        const next = /^\s*#\s*\[/.exec(code.slice(at));
        if (!next) break;
        at = closing(code, at + next[0].length - 1, file) + 1;
      }
      const fn = /^\s*(?:pub\s*(?:\([^)]*\)\s*)?)?(?:async\s+)?fn\s+(\w+)/.exec(
        code.slice(at),
      );
      if (!fn)
        throw new CheckError(
          `${shown(file)}：#[tauri::command] 后未找到函数定义`,
        );
      const open = code.indexOf("(", at + fn[0].length);
      const snake = /rename_all\s*=\s*"snake_case"/.test(options);
      const args = [];
      for (const param of split(
        code.slice(open + 1, closing(code, open, file)),
        ",",
      )) {
        const colon = param.search(/(?<!:):(?!:)/);
        if (colon < 0) continue;
        const name = param
          .slice(0, colon)
          .replace(/^mut\s+/, "")
          .trim();
        const type = param
          .slice(colon + 1)
          .replace(/&|'\w+|\bmut\b/g, " ")
          .split("<")[0]
          .split("::")
          .pop()
          .trim();
        if (!injected.has(type)) args.push(snake ? name : camel(name));
      }
      defined.set(fn[1], [...(defined.get(fn[1]) ?? []), { file, args }]);
    }
  }
  for (const { label, entry } of Object.values(sides))
    if (![...registered.values()].some((r) => r.file === entry))
      throw new CheckError(
        `${shown(entry)}：未找到${label}的 commands! 登记列表`,
      );
  return { registered, defined, problems };
}

function lineOf(code, offset) {
  return code.slice(0, offset).split("\n").length;
}

function members(code, file) {
  const result = new Map();
  for (const member of split(code, ";,")) {
    const key = /^(?:readonly\s+)?([A-Za-z_$][\w$]*)\s*\??\s*:/.exec(member);
    if (!key) throw new CheckError(`${shown(file)}：无法解析「${member}」`);
    result.set(key[1], member.slice(key[0].length).trim());
  }
  return result;
}

function inline(type, label, file) {
  if (!type?.startsWith("{") || closing(type, 0, file) !== type.length - 1)
    throw new CheckError(
      `${shown(file)}：${label} 需直接写成 { 字段: 类型 } 的对象类型`,
    );
  return members(type.slice(1, -1), file);
}

function tableCommands() {
  const table = new Map();
  const problems = [];
  for (const [side, { table: file, type }] of Object.entries(sides)) {
    const code = mask(readFileSync(file, "utf8"), false);
    const head = new RegExp(`\\bexport\\s+type\\s+${type}\\s*=\\s*\\{`).exec(
      code,
    );
    if (!head)
      throw new CheckError(`${shown(file)}：未找到 export type ${type}`);
    const open = head.index + head[0].length - 1;
    for (const [name, entry] of members(
      code.slice(open + 1, closing(code, open, file)),
      file,
    )) {
      const fields = inline(entry, name, file);
      if (table.has(name))
        problems.push(
          `${name}：命令表重复登记（${shown(table.get(name).file)}、${shown(file)}）`,
        );
      table.set(name, {
        side,
        file,
        args: fields.has("args")
          ? [...inline(fields.get("args"), `${name} 的 args`, file).keys()]
          : [],
      });
    }
  }
  return { table, problems };
}

function compare() {
  const rust = rustCommands();
  const { registered, defined } = rust;
  const { table, problems: tableProblems } = tableCommands();
  const braces = (names) =>
    names.length ? `{ ${names.join(", ")} }` : "无参数";
  const problems = [...rust.problems, ...tableProblems];
  for (const [name, { side }] of registered) {
    const expected = sides[side];
    const entry = table.get(name);
    const found = defined.get(name) ?? [];
    if (!found.length)
      problems.push(
        `${name}：已注册，但未找到 #[tauri::command] 定义（属性需写完整路径）`,
      );
    else if (found.length > 1)
      problems.push(
        `${name}：存在多处同名命令定义（${found.map((d) => shown(d.file)).join("、")}）`,
      );
    else if (!entry)
      problems.push(
        `${name}：已在${expected.label}入口登记，${shown(expected.table)} 的 ${expected.type} 缺少条目（Rust 参数：${braces(found[0].args)}）`,
      );
    else if (entry.side !== side)
      problems.push(
        `${name}：已在${expected.label}入口登记，命令表条目却在 ${shown(entry.file)}，应移到 ${shown(expected.table)} 的 ${expected.type}`,
      );
    else if ([...found[0].args].sort().join() !== [...entry.args].sort().join())
      problems.push(
        `${name}：参数不一致，Rust（${shown(found[0].file)}）为 ${braces(found[0].args)}，命令表为 ${braces(entry.args)}`,
      );
  }
  for (const [name, { file }] of table)
    if (!registered.has(name))
      problems.push(`${name}：${shown(file)} 中存在，但未在 commands! 中登记`);
  const count = (side) =>
    [...registered.values()].filter((r) => r.side === side).length;
  return {
    summary: `框架 ${count("framework")} 个、产品 ${count("product")} 个`,
    problems,
  };
}

try {
  const { summary, problems } = compare();
  if (problems.length) {
    console.error("命令表与 Rust 命令不一致：");
    for (const problem of problems) console.error(`  - ${problem}`);
    console.error("登记步骤见 docs/commands.md。");
    process.exitCode = 1;
  } else console.log(`命令表与 Rust 登记一致：${summary}。`);
} catch (error) {
  if (!(error instanceof CheckError)) throw error;
  console.error(error.message);
  process.exitCode = 1;
}
