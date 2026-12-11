import { readFileSync, readdirSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { checkRust } from "./lib/rust-i18n.mjs";

const root = fileURLToPath(new URL("..", import.meta.url));
const srcDir = join(root, "src");
const marker = "i18n-exempt";
const cjk =
  /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}\u3000-\u303f\uff00-\uffef]/u;
const regexBefore = new Set("(,=:[!&|?{};+-*%~^");
const regexKeywords =
  /(?:^|[^\w$])(?:return|typeof|case|do|else|in|of|new|delete|void|throw|yield|await)$/;

const shown = (file) => relative(root, file).replaceAll("\\", "/");

function sourceFiles(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return sourceFiles(path);
    if (entry.name.endsWith(".messages.ts")) return [];
    return /\.tsx?$/.test(entry.name) && !entry.name.endsWith(".d.ts")
      ? [path]
      : [];
  });
}

// 按词法近似扫描：识别字符串、模板字符串与正则，把注释替换为空格并收集注释内容，偏移保持不变。
function split(text) {
  const out = text.split("");
  const comments = [];
  const blank = (from, to) => {
    comments.push({ at: from, text: text.slice(from, to) });
    for (let k = from; k < to; k++) if (out[k] !== "\n") out[k] = " ";
  };
  const templates = [];
  let template = false;
  let i = 0;
  let last = "";
  while (i < text.length) {
    const ch = text[i];
    if (template) {
      if (ch === "\\") i += 2;
      else if (ch === "`") {
        template = false;
        last = "`";
        i++;
      } else if (text.startsWith("${", i)) {
        templates.push(0);
        template = false;
        last = "{";
        i += 2;
      } else i++;
      continue;
    }
    if (text.startsWith("//", i)) {
      const end = text.indexOf("\n", i);
      const stop = end < 0 ? text.length : end;
      blank(i, stop);
      i = stop;
    } else if (text.startsWith("/*", i)) {
      const end = text.indexOf("*/", i + 2);
      const stop = end < 0 ? text.length : end + 2;
      blank(i, stop);
      i = stop;
    } else if (ch === '"' || ch === "'") {
      let k = i + 1;
      while (k < text.length && text[k] !== ch && text[k] !== "\n")
        k += text[k] === "\\" ? 2 : 1;
      if (text[k] === ch) {
        i = k + 1;
        last = ch;
      } else i++;
    } else if (ch === "`") {
      template = true;
      i++;
    } else if (
      ch === "/" &&
      text[i - 1] !== "<" &&
      (!last ||
        regexBefore.has(last) ||
        regexKeywords.test(text.slice(Math.max(0, i - 12), i).trimEnd()))
    ) {
      let k = i + 1;
      let inClass = false;
      while (k < text.length && text[k] !== "\n") {
        if (text[k] === "\\") k++;
        else if (text[k] === "[") inClass = true;
        else if (text[k] === "]") inClass = false;
        else if (text[k] === "/" && !inClass) break;
        k++;
      }
      if (text[k] === "/") {
        i = k + 1;
        last = "/";
      } else {
        last = "/";
        i++;
      }
    } else {
      if (ch === "{" && templates.length) templates[templates.length - 1]++;
      else if (ch === "}" && templates.length) {
        if (templates[templates.length - 1]-- === 0) {
          templates.pop();
          template = true;
        }
      }
      if (!/\s/.test(ch)) last = ch;
      i++;
    }
  }
  return { code: out.join(""), comments };
}

function check(file) {
  const text = readFileSync(file, "utf8");
  const { code, comments } = split(text);
  const lines = code.split("\n");
  const lineOf = (offset) => text.slice(0, offset).split("\n").length;
  const problems = [];
  const exempt = new Map();
  for (const comment of comments) {
    const at = comment.text.indexOf(marker);
    if (at < 0) continue;
    const line = lineOf(comment.at);
    const reason = comment.text
      .slice(at + marker.length)
      .replace(/\*\/$/, "")
      .trim();
    if (!reason) {
      problems.push(`${shown(file)}:${line} 豁免标记缺少理由`);
      continue;
    }
    const lineStart = text.lastIndexOf("\n", comment.at - 1) + 1;
    let target = line;
    if (!code.slice(lineStart, comment.at).trim()) {
      target = lineOf(comment.at + comment.text.length) + 1;
      while (target <= lines.length && !lines[target - 1].trim()) target++;
    }
    exempt.set(target, { line, used: false });
  }
  const found = [];
  lines.forEach((content, index) => {
    if (!cjk.test(content)) return;
    const hit = exempt.get(index + 1);
    if (hit) hit.used = true;
    else found.push({ line: index + 1, text: text.split("\n")[index].trim() });
  });
  for (const { line, text: snippet } of found)
    problems.push(`${shown(file)}:${line} ${snippet}`);
  for (const [target, { line, used }] of exempt)
    if (!used)
      problems.push(
        `${shown(file)}:${line} 豁免标记未使用（第 ${target} 行没有中日韩字符字面量）`,
      );
  return {
    problems,
    exempted: [...exempt.values()].filter((e) => e.used).length,
  };
}

const files = sourceFiles(srcDir);
const results = files.map(check);
const problems = results.flatMap((r) => r.problems);
const exempted = results.reduce((sum, r) => sum + r.exempted, 0);
const rust = checkRust(root);
if (problems.length) {
  console.error(
    "消息表（*.messages.ts）之外出现中日韩字符字面量，或豁免标记有误：",
  );
  for (const problem of problems) console.error(`  - ${problem}`);
  console.error(
    `把文案移入消息表并通过 useI18n() 取词；确需保留的，在同一行或上一行加 // ${marker} 理由。写法见 docs/i18n.md。`,
  );
  process.exitCode = 1;
} else
  console.log(
    `已检查 ${files.length} 个前端源文件，消息表之外没有中日韩字符字面量（豁免 ${exempted} 处）。`,
  );
if (rust.problems.length) {
  console.error("Rust 侧文案有误：");
  for (const problem of rust.problems) console.error(`  - ${problem}`);
  console.error(
    `显示给用户的文案用 text!("区域.键", 参数 = 值) 写入 src-tauri/src/i18n/*.json 或 src-tauri/src/product/messages/*.json，各语言同时提供；日志与断言不受限制；确需保留的，在同一行或上一行加 // ${marker} 理由。写法见 docs/i18n.md。`,
  );
  process.exitCode = 1;
} else
  console.log(
    `已检查 ${rust.files} 个 Rust 源文件与各语言的 Rust 消息表（豁免 ${rust.exempted} 处）。`,
  );
