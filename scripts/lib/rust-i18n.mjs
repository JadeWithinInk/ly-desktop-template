import { existsSync, readFileSync, readdirSync } from "node:fs";
import { join, relative } from "node:path";

const marker = "i18n-exempt";
const cjk =
  /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}\u3000-\u303f\uff00-\uffef]/u;
const pluralCategories = new Set([
  "zero",
  "one",
  "two",
  "few",
  "many",
  "other",
]);
// 这些宏的参数不显示在界面上：日志、控制台输出与编码错误时的断言。
const exemptMacros = new Set([
  "trace",
  "debug",
  "info",
  "warn",
  "error",
  "event",
  "println",
  "eprintln",
  "print",
  "eprint",
  "panic",
  "unreachable",
  "unimplemented",
  "todo",
  "assert",
  "assert_eq",
  "assert_ne",
  "debug_assert",
  "debug_assert_eq",
  "debug_assert_ne",
]);

function rustFiles(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return rustFiles(path);
    return entry.name.endsWith(".rs") && !entry.name.endsWith("tests.rs")
      ? [path]
      : [];
  });
}

// 按词法近似切分 Rust 源码：注释、字符串（含原始字符串、字节串）、字符字面量与生命周期。
function tokenize(text) {
  const tokens = [];
  let i = 0;
  const push = (kind, from, to) =>
    tokens.push({ kind, from, to, text: text.slice(from, to) });
  while (i < text.length) {
    const ch = text[i];
    if (text.startsWith("//", i)) {
      const end = text.indexOf("\n", i);
      const stop = end < 0 ? text.length : end;
      push("comment", i, stop);
      i = stop;
    } else if (text.startsWith("/*", i)) {
      let depth = 1;
      let k = i + 2;
      while (k < text.length && depth) {
        if (text.startsWith("/*", k)) {
          depth++;
          k += 2;
        } else if (text.startsWith("*/", k)) {
          depth--;
          k += 2;
        } else k++;
      }
      push("comment", i, k);
      i = k;
    } else if (/[rb]/.test(ch) && /^(?:br|r)#*"/.test(text.slice(i, i + 40))) {
      if (/[\w]/.test(text[i - 1] ?? "")) {
        push("code", i, i + 1);
        i++;
        continue;
      }
      const head = text.slice(i).match(/^(?:br|r)(#*)"/);
      const close = `"${head[1]}`;
      const end = text.indexOf(close, i + head[0].length);
      const stop = end < 0 ? text.length : end + close.length;
      push("string", i, stop);
      i = stop;
    } else if (ch === '"' || (ch === "b" && text[i + 1] === '"')) {
      if (ch === "b" && /[\w]/.test(text[i - 1] ?? "")) {
        push("code", i, i + 1);
        i++;
        continue;
      }
      let k = ch === "b" ? i + 2 : i + 1;
      while (k < text.length && text[k] !== '"') k += text[k] === "\\" ? 2 : 1;
      push("string", i, k + 1);
      i = k + 1;
    } else if (ch === "'") {
      const char = text
        .slice(i)
        .match(/^'(?:\\(?:u\{[0-9a-fA-F]+\}|x..|.)|[^\\'])'/u);
      if (char) {
        push("string", i, i + char[0].length);
        i += char[0].length;
      } else {
        push("code", i, i + 1);
        i++;
      }
    } else {
      let k = i + 1;
      while (
        k < text.length &&
        !/["'/rb]/.test(text[k]) &&
        !(text[k] === "/" && /[/*]/.test(text[k + 1]))
      )
        k++;
      push("code", i, k);
      i = k;
    }
  }
  return tokens;
}

// 标出 #[cfg(test)] 修饰的模块所占的范围。
function testRanges(text, tokens) {
  const code = tokens
    .map((t) => (t.kind === "code" ? t.text : " ".repeat(t.text.length)))
    .join("");
  const ranges = [];
  for (const match of code.matchAll(
    /#\[cfg\(test\)\]\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+\s*\{/g,
  )) {
    let depth = 0;
    let k = match.index + match[0].length - 1;
    for (; k < code.length; k++) {
      if (code[k] === "{") depth++;
      else if (code[k] === "}" && --depth === 0) break;
    }
    ranges.push([match.index, k + 1]);
  }
  return ranges;
}

const unescape = (literal) =>
  literal
    .replace(/^b?r?#*"/, "")
    .replace(/"#*$/, "")
    .replace(/\\"/g, '"')
    .replace(/\\\\/g, "\\");

function scanFile(file, root) {
  const text = readFileSync(file, "utf8");
  const shown = relative(root, file).replaceAll("\\", "/");
  const tokens = tokenize(text);
  const tests = testRanges(text, tokens);
  const code = tokens
    .map((t) => (t.kind === "code" ? t.text : t.text.replace(/[^\n]/g, " ")))
    .join("");
  const inTests = (offset) => tests.some(([a, b]) => offset >= a && offset < b);
  const lineOf = (offset) => text.slice(0, offset).split("\n").length;
  const lines = text.split("\n");
  const problems = [];
  const keys = [];

  const exempt = [];
  const lineStarts = [0];
  for (let k = 0; k < text.length; k++)
    if (text[k] === "\n") lineStarts.push(k + 1);
  // 标记的目标行以 { 结尾时，豁免整个代码块，例如只产出日志文字的函数。
  const blockEnd = (target) => {
    const start = lineStarts[target - 1] ?? text.length;
    const end = lineStarts[target] ?? text.length;
    const open = code.slice(start, end).trimEnd();
    if (!open.endsWith("{")) return target;
    let depth = 0;
    for (let k = start + open.length - 1; k < code.length; k++) {
      if (code[k] === "{") depth++;
      else if (code[k] === "}" && --depth === 0) return lineOf(k);
    }
    return target;
  };
  const exemption = (line) =>
    exempt.find((e) => line >= e.target && line <= e.end);
  for (const token of tokens) {
    if (token.kind !== "comment" || inTests(token.from)) continue;
    const at = token.text.indexOf(marker);
    if (at < 0) continue;
    const line = lineOf(token.from);
    const reason = token.text
      .slice(at + marker.length)
      .replace(/\*\/$/, "")
      .trim();
    if (!reason) {
      problems.push(`${shown}:${line} 豁免标记缺少理由`);
      continue;
    }
    const lineStart = text.lastIndexOf("\n", token.from - 1) + 1;
    let target = line;
    if (!text.slice(lineStart, token.from).trim()) {
      target = lineOf(token.to) + 1;
      while (target <= lines.length && !lines[target - 1].trim()) target++;
    }
    exempt.push({ line, target, end: blockEnd(target), used: false });
  }

  const stack = [];
  let pending = false;
  let previous = "";
  for (let index = 0; index < tokens.length; index++) {
    const token = tokens[index];
    if (token.kind === "comment") continue;
    if (token.kind === "code") {
      for (let k = 0; k < token.text.length; k++) {
        const ch = token.text[k];
        const before = previous + token.text.slice(0, k);
        if (ch === "!") {
          const name = before.match(/([A-Za-z_]\w*)\s*$/)?.[1];
          const next = token.text.slice(k + 1).match(/^\s*([([{])/);
          if (name && next) pending = exemptMacros.has(name);
        } else if ("([{".includes(ch)) {
          stack.push(pending || (stack.at(-1) ?? false));
          pending = false;
        } else if (")]}".includes(ch)) stack.pop();
      }
      previous = (previous + token.text).slice(-80);
      if (cjk.test(token.text) && !inTests(token.from)) {
        const line = lineOf(token.from + token.text.search(cjk));
        const hit = exemption(line);
        if (hit) hit.used = true;
        else problems.push(`${shown}:${line} ${lines[line - 1].trim()}`);
      }
      continue;
    }
    previous = (previous + '""').slice(-80);
    if (inTests(token.from)) continue;
    if (cjk.test(token.text) && !(stack.at(-1) ?? false)) {
      const line = lineOf(token.from);
      const hit = exemption(line);
      if (hit) hit.used = true;
      else problems.push(`${shown}:${line} ${lines[line - 1].trim()}`);
    }
    const head = text.slice(Math.max(0, token.from - 40), token.from);
    const macro = /\btext!\s*\(\s*$/.test(head);
    const call = /\bText::key\s*\(\s*$/.test(head);
    if (macro || call) {
      const params = [];
      if (macro) {
        let depth = 0;
        let k = token.to;
        let segment = "";
        for (; k < text.length; k++) {
          const ch = text[k];
          if ("([{".includes(ch)) depth++;
          else if (")]}".includes(ch)) {
            if (depth === 0) break;
            depth--;
          }
          if (ch === "," && depth === 0) {
            const name = segment.match(/^\s*([A-Za-z_]\w*)\s*=(?!=)/)?.[1];
            if (name) params.push(name);
            segment = "";
          } else segment += ch;
        }
        const name = segment.match(/^\s*([A-Za-z_]\w*)\s*=(?!=)/)?.[1];
        if (name) params.push(name);
        // 首段是键本身，不是参数
      }
      keys.push({
        key: unescape(token.text),
        params: macro ? params : null,
        where: `${shown}:${lineOf(token.from)}`,
      });
    }
  }
  for (const { line, target, used } of exempt)
    if (!used)
      problems.push(
        `${shown}:${line} 豁免标记未使用（第 ${target} 行没有中日韩字符字面量）`,
      );
  return {
    problems,
    keys,
    exempted: exempt.filter((e) => e.used).length,
  };
}

const placeholders = (message) =>
  new Set([...message.matchAll(/\{(\w+)\}/g)].map((m) => m[1]));

const isForms = (node) =>
  node &&
  typeof node === "object" &&
  typeof node.other === "string" &&
  Object.entries(node).every(
    ([key, value]) => pluralCategories.has(key) && typeof value === "string",
  );

function leaves(tree, prefix = "", out = new Map()) {
  for (const [key, value] of Object.entries(tree)) {
    const path = `${prefix}${key}`;
    if (typeof value === "string")
      out.set(path, { names: placeholders(value), forms: false });
    else if (isForms(value))
      out.set(path, {
        names: new Set(
          Object.values(value).flatMap((v) => [...placeholders(v)]),
        ),
        forms: true,
      });
    else if (value && typeof value === "object") leaves(value, `${path}.`, out);
    else out.set(path, { invalid: true });
  }
  return out;
}

const same = (a, b) => a.size === b.size && [...a].every((x) => b.has(x));

/**
 * 检查 Rust 源码与 Rust 侧的 JSON 消息表：
 * 注释、日志与断言之外的中日韩字面量；各语言消息表的键、复数形式与占位符一致；
 * text!/Text::key 用到的键存在、参数名与占位符一致；消息表中没有未被引用的键。
 */
export function checkRust(root, source = "zh-CN") {
  const srcDir = join(root, "src-tauri", "src");
  const catalogs = [
    ["framework", join(srcDir, "i18n")],
    ["product", join(srcDir, "product", "messages")],
  ];
  const problems = [];
  const files = rustFiles(srcDir);
  const results = files.map((file) => scanFile(file, root));
  problems.push(...results.flatMap((r) => r.problems));

  const locales = readdirSync(catalogs[0][1])
    .filter((name) => name.endsWith(".json"))
    .map((name) => name.slice(0, -5));
  const trees = new Map();
  for (const locale of locales) {
    const merged = {};
    for (const [area, dir] of catalogs) {
      const path = join(dir, `${locale}.json`);
      const shown = relative(root, path).replaceAll("\\", "/");
      if (!existsSync(path)) {
        problems.push(`缺少 ${shown}`);
        continue;
      }
      let tree;
      try {
        tree = JSON.parse(readFileSync(path, "utf8"));
      } catch (e) {
        problems.push(`${shown} 不是有效的 JSON：${e.message}`);
        continue;
      }
      for (const region of Object.keys(tree))
        if (region in merged)
          problems.push(
            `${shown} 的区域 ${region} 与${area === "product" ? "框架" : "其他文件"}重名`,
          );
      Object.assign(merged, tree);
    }
    trees.set(locale, leaves(merged));
  }
  const base = trees.get(source) ?? new Map();
  for (const [path, entry] of base)
    if (entry.invalid)
      problems.push(`${source} 消息表的 ${path} 不是文案或复数形式`);
  for (const [locale, entries] of trees) {
    if (locale === source) continue;
    for (const [path, entry] of base) {
      const other = entries.get(path);
      if (!other) problems.push(`${locale} 消息表缺少 ${path}`);
      else if (other.invalid || other.forms !== entry.forms)
        problems.push(`${locale} 消息表的 ${path} 与 ${source} 的形式不一致`);
      else if (!same(other.names, entry.names))
        problems.push(
          `${locale} 消息表的 ${path} 占位符 {${[...other.names].join("}、{")}} 与 ${source} 的 {${[...entry.names].join("}、{")}} 不一致`,
        );
    }
    for (const path of entries.keys())
      if (!base.has(path))
        problems.push(`${locale} 消息表多出 ${source} 没有的 ${path}`);
  }

  const used = new Set();
  for (const { key, params, where } of results.flatMap((r) => r.keys)) {
    used.add(key);
    const entry = base.get(key);
    if (!entry || entry.invalid) {
      problems.push(`${where} 消息键 ${key} 不在 ${source} 消息表中`);
      continue;
    }
    if (!params) continue;
    const given = new Set(params);
    if (!same(given, entry.names))
      problems.push(
        `${where} ${key} 的参数 {${params.join("}、{")}} 与消息表的占位符 {${[...entry.names].join("}、{")}} 不一致`,
      );
  }
  for (const path of base.keys())
    if (!used.has(path))
      problems.push(`${source} 消息表的 ${path} 没有被 Rust 代码引用`);

  return {
    problems,
    files: files.length,
    exempted: results.reduce((sum, r) => sum + r.exempted, 0),
  };
}
