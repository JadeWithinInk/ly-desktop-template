import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { cleanup, render, screen, within } from "@testing-library/react";
import "@testing-library/jest-dom/vitest";
import type { ComponentType } from "react";
import { plural, type MessageTree, type PluralForms } from "../src/i18n/core";
import { resolveLocale } from "../src/i18n/core";
import {
  I18nProvider,
  createI18n,
  loadLocale,
  sourceLocale,
  useI18n,
  type Dictionary,
  type I18n,
  type Messages,
} from "../src/i18n";
import {
  isLoaded,
  locales,
  messages,
  registeredLocales,
} from "../src/i18n/locales";
import { ErrorBoundary } from "../src/layout/ErrorBoundary";
import { Failure } from "../src/app/common";

let App: ComponentType;
beforeAll(async () => {
  vi.stubGlobal("matchMedia", () => ({
    matches: false,
    addEventListener() {},
    removeEventListener() {},
  }));
  App = (await import("../src/app/App")).default;
});
afterEach(() => {
  cleanup();
  delete locales["de-DE"];
  vi.restoreAllMocks();
});

function pseudo(tree: MessageTree, tag: string): MessageTree {
  return Object.fromEntries(
    Object.entries(tree).map(([key, value]) => {
      if (typeof value === "string") return [key, `[${tag}] ${value}`];
      const [forms] = Object.getOwnPropertySymbols(value);
      if (!forms) return [key, pseudo(value as MessageTree, tag)];
      const { other } = (value as unknown as Record<symbol, PluralForms>)[
        forms
      ];
      return [
        key,
        plural({
          one: `[${tag}:one] ${other}`,
          other: `[${tag}:other] ${other}`,
        }),
      ];
    }),
  );
}

function fakeGerman() {
  const dictionary = pseudo(messages, "de") as unknown as Dictionary;
  const about = Object.fromEntries(
    Object.entries(dictionary.about).filter(([key]) => key !== "title"),
  );
  return { ...dictionary, about } as Dictionary;
}

function Probe() {
  const { t, date, number, bytes, locale } = useI18n();
  const opened = new Date(2026, 11, 9, 14, 30);
  return (
    <ul>
      <li>locale:{locale}</li>
      <li>{t("projects.count", { count: 1 })}</li>
      <li>{t("projects.count", { count: 1234 })}</li>
      <li>{t("projects.lastOpened", { time: date(opened) })}</li>
      <li>{number(1234.5)}</li>
      <li>{bytes(5 * 1048576)}</li>
      <li>{t("about.title")}</li>
    </ul>
  );
}

function Broken(): never {
  throw new Error("boom");
}

function Screen() {
  return (
    <>
      <Probe />
      <Failure text="x" retry={() => {}} />
      <ErrorBoundary>
        <Broken />
      </ErrorBoundary>
    </>
  );
}

test("英文按需加载：加载完成前显示简体中文，完成后切换为英文", async () => {
  expect(isLoaded("en-US")).toBe(false);
  render(
    <I18nProvider locale="en-US">
      <Probe />
    </I18nProvider>,
  );
  expect(screen.getByText("locale:zh-CN")).toBeVisible();
  expect(await screen.findByText("locale:en-US")).toBeVisible();
  expect(isLoaded("en-US")).toBe(true);
});

test("注册简体中文与英文，系统偏好不受支持的语言时选用中文", () => {
  expect(registeredLocales()).toEqual([sourceLocale, "en-US"]);
  expect(
    resolveLocale(registeredLocales(), ["de-DE", "fr"], sourceLocale),
  ).toBe("zh-CN");
  expect(resolveLocale(registeredLocales(), ["en-GB"], sourceLocale)).toBe(
    "en-US",
  );
  vi.spyOn(navigator, "languages", "get").mockReturnValue(["de-DE"]);
  render(
    <I18nProvider>
      <Probe />
    </I18nProvider>,
  );
  expect(screen.getByText("locale:zh-CN")).toBeVisible();
  expect(screen.getByText("1 个项目")).toBeVisible();
  expect(screen.getByText("1,234 个项目")).toBeVisible();
  expect(screen.getByText("上次打开 2026年12月9日 14:30")).toBeVisible();
  expect(screen.getByText("5.0 MB")).toBeVisible();
});

test("英文的复数、日期与数字按英文格式化", async () => {
  await loadLocale("en-US");
  render(
    <I18nProvider locale="en-US">
      <Probe />
    </I18nProvider>,
  );
  expect(screen.getByText("locale:en-US")).toBeVisible();
  expect(screen.getByText("1 project")).toBeVisible();
  expect(screen.getByText("1,234 projects")).toBeVisible();
  expect(screen.getByText(/Dec 9, 2026, 2:30\sPM/)).toBeVisible();
  expect(screen.getByText("1,234.5")).toBeVisible();
  expect(screen.getByText("5.0 MB")).toBeVisible();
});

test("Rust 返回的文案按当前语言取词，参数可嵌套，原文与未知键原样显示", async () => {
  await loadLocale("en-US");
  const nested = {
    key: "tasks.projectGone",
    params: { error: { key: "tasks.notFound" } },
  };
  const en = createI18n("en-US");
  const zh = createI18n("zh-CN");
  expect(en.text(nested)).toBe(
    "The project this task belongs to is no longer available: Task not found",
  );
  expect(zh.text(nested)).toBe("任务所属的项目已不可用：找不到任务");
  expect(en.text("os error 5")).toBe("os error 5");
  expect(en.text({ key: "nope.missing" })).toBe("nope.missing");
  expect(en.error({ key: "tasks.cancelled" })).toBe("Cancelled");
  expect(en.error(new Error("boom"))).toBe("boom");
  expect(en.error(42)).toBe("42");
});

test("注册假的第二语言后切换：文案、复数与格式化随之变化，缺键回退中文", () => {
  vi.spyOn(console, "error").mockImplementation(() => {});
  const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
  const available = { ...locales, "de-DE": fakeGerman() };
  const view = render(
    <I18nProvider locales={available} locale="zh-CN">
      <Screen />
    </I18nProvider>,
  );
  expect(screen.getByText("页面出错了")).toBeVisible();
  expect(screen.getAllByRole("button", { name: "重试" })).toHaveLength(2);
  expect(screen.getByText("1,234.5")).toBeVisible();
  expect(document.documentElement.lang).toBe("zh-CN");

  view.rerender(
    <I18nProvider locales={available} locale="de-DE">
      <Screen />
    </I18nProvider>,
  );
  expect(screen.getByText("locale:de-DE")).toBeVisible();
  expect(document.documentElement.lang).toBe("de-DE");
  expect(screen.getByText("[de] 页面出错了")).toBeVisible();
  expect(screen.getAllByRole("button", { name: "[de] 重试" })).toHaveLength(2);
  expect(screen.getByText("[de:one] 1 个项目")).toBeVisible();
  expect(screen.getByText("[de:other] 1.234 个项目")).toBeVisible();
  expect(screen.getByText("[de] 上次打开 09.12.2026, 14:30")).toBeVisible();
  expect(screen.getByText("1.234,5")).toBeVisible();
  expect(screen.getByText("[de] 5,0 MB")).toBeVisible();
  expect(screen.getByText("关于")).toBeVisible();
  expect(warn).toHaveBeenCalledWith(expect.stringContaining("about.title"));
});

test("应用按系统偏好选用已注册的语言，未注册时回到中文", async () => {
  await loadLocale("en-US");
  const languages = vi.spyOn(navigator, "languages", "get");
  languages.mockReturnValue(["de-AT", "en"]);
  locales["de-DE"] = fakeGerman();
  window.history.replaceState(null, "", "#/projects");
  const view = render(<App />);
  const nav = within(screen.getByRole("navigation"));
  expect(nav.getByText("[de] 软件授权")).toBeVisible();
  expect(
    screen.getByText(
      "[de] 浏览器预览 · 项目文件、本机授权及系统服务需要桌面应用。",
    ),
  ).toBeVisible();
  view.unmount();

  delete locales["de-DE"];
  const english = render(<App />);
  expect(
    within(screen.getByRole("navigation")).getByText("License"),
  ).toBeVisible();
  english.unmount();

  languages.mockReturnValue(["fr-FR"]);
  render(<App />);
  expect(
    within(screen.getByRole("navigation")).getByText("软件授权"),
  ).toBeVisible();
});

test("未知键不会抛错，原样显示键名", () => {
  const i18n = createI18n("zh-CN");
  const t = i18n.t as (key: string) => string;
  expect(t("nope.missing")).toBe("nope.missing");
  expect(i18n.t("tasks.running", { count: 2 })).toBe("2 个任务进行中");
});

export function compileTimeChecks(i18n: I18n) {
  i18n.t("nav.projects");
  i18n.t("update.available", { version: "2.0.0" });
  i18n.t("projects.count", { count: 3 });
  i18n.rich("diagnostics.saved", { path: <b>D:\</b> });
  // @ts-expect-error 键写错
  i18n.t("nav.projectz");
  // @ts-expect-error 缺少插值参数
  i18n.t("update.available");
  // @ts-expect-error 插值参数名写错
  i18n.t("update.available", { ver: "2.0.0" });
  // @ts-expect-error 不带参数的文案不接受参数
  i18n.t("nav.projects", { name: "x" });
  // @ts-expect-error 含数量的文案必须给数字 count
  i18n.t("projects.count", { count: "3" });
  // @ts-expect-error 取纯文本时参数不能是元素
  i18n.t("diagnostics.saved", { path: <b /> });

  const navWithoutAbout = {} as Omit<Messages["nav"], "about">;
  // @ts-expect-error 第二语言缺键
  const incomplete: Dictionary = { ...messages, nav: navWithoutAbout };
  const translated: Dictionary["update"]["available"] =
    "Neue Version {version}";
  // @ts-expect-error 译文丢了占位符
  const lost: Dictionary["update"]["available"] = "Neue Version";
  return [incomplete, translated, lost];
}
