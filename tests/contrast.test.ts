import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";
import { describe, expect, test } from "vitest";

const require = createRequire(join(process.cwd(), "package.json"));
const tokens = readFileSync(require.resolve("qing-steel/tokens.css"), "utf8");

function scheme(selector: string) {
  const start = tokens.indexOf(selector);
  expect(start).toBeGreaterThanOrEqual(0);
  const block = tokens.slice(start, tokens.indexOf("}", start));
  return Object.fromEntries(
    [...block.matchAll(/--([\w-]+):\s*(#[0-9a-f]{6})/gi)].map(([, k, v]) => [
      k,
      v,
    ]),
  );
}

function luminance(hex: string) {
  const [r, g, b] = [1, 3, 5].map((i) => {
    const c = parseInt(hex.slice(i, i + 2), 16) / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(a: string, b: string) {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

const surfaces = ["surface", "surface-low", "surface-high", "surface-lowest"];

// 正文与标签文字 4.5:1；输入框边框、焦点环等界面元件 3:1（WCAG 1.4.3、1.4.11）。
const text: [string, string[]][] = [
  ["on-surface", surfaces],
  ["on-surface-variant", surfaces],
  ["primary", surfaces],
  ["ng", ["surface-low", "surface-high"]],
  ["on-primary", ["primary"]],
  ["on-primary-container", ["primary-container"]],
  ["on-secondary-container", ["secondary-container"]],
  ["on-ok-container", ["ok-container"]],
  ["on-warn-container", ["warn-container"]],
  ["on-ng-container", ["ng-container"]],
  ["inverse-on-surface", ["inverse-surface"]],
];
const components: [string, string[]][] = [
  ["outline", surfaces],
  ["primary", surfaces],
  ["on-surface-variant", surfaces],
];

describe.each([
  ["浅色", scheme(':root[data-theme="light"]')],
  ["深色", scheme(':root[data-theme="dark"]')],
])("%s主题的设计令牌对比度", (_, colors) => {
  test.each(text)("文字 %s", (fg, bgs) => {
    for (const bg of bgs)
      expect(
        contrast(colors[fg], colors[bg]),
        `${fg} / ${bg}`,
      ).toBeGreaterThanOrEqual(4.5);
  });
  test.each(components)("界面元件 %s", (fg, bgs) => {
    for (const bg of bgs)
      expect(
        contrast(colors[fg], colors[bg]),
        `${fg} / ${bg}`,
      ).toBeGreaterThanOrEqual(3);
  });
});

test("输入框边框改用 outline：qing-steel 默认的 outline-variant 达不到 3:1", () => {
  const css = readFileSync(join(process.cwd(), "src", "styles.css"), "utf8");
  expect(css).toMatch(
    /:where\(\.qs-root\) :is\(\.qs-input, \.qs-textarea, \.qs-select-trigger, \.qs-file\) \{\s*border-color: var\(--outline\);/,
  );
  const light = scheme(':root[data-theme="light"]');
  expect(
    contrast(light["outline-variant"], light["surface-lowest"]),
  ).toBeLessThan(3);
});
