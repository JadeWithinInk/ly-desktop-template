import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import {
  cleanup,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import "@testing-library/jest-dom/vitest";
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import type { ComponentType } from "react";
import type { Command } from "../src/desktop";
import { languageNames } from "../src/i18n/languages.messages";

const cjk =
  /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}\u3000-\u303f\uff00-\uffef]/u;
const attributes = [
  "aria-label",
  "title",
  "placeholder",
  "alt",
  "aria-valuetext",
];

/** 页面上残留的中日韩文字：文本节点与可读属性，语言选项中各语言的自称除外。 */
function untranslated(root: HTMLElement, allowed: string[] = []) {
  const found: string[] = [];
  const check = (text: string | null) => {
    let rest = text ?? "";
    for (const ok of allowed) rest = rest.replaceAll(ok, "");
    if (cjk.test(rest)) found.push(rest.trim());
  };
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) check(walker.currentNode.textContent);
  for (const element of root.querySelectorAll("*"))
    for (const name of attributes) check(element.getAttribute(name));
  return found;
}

let App: ComponentType;
let language = "en-US";
beforeAll(async () => {
  vi.stubGlobal("isTauri", true);
  vi.stubGlobal("matchMedia", () => ({
    matches: false,
    addEventListener() {},
    removeEventListener() {},
  }));
  App = (await import("../src/app/App")).default;
});
beforeEach(() => {
  language = "en-US";
  mockWindows("main");
  backend();
});
afterEach(() => {
  cleanup();
  clearMocks();
});

function backend() {
  const responses: Partial<Record<Command, (args: never) => unknown>> = {
    app_info: () => ({
      name: "Test App",
      version: "1.0.0",
      commit: "abc1234",
      builtAt: "2026-12-01T08:00:00Z",
      dataDir: "C:\\Data",
      logDir: "C:\\Data\\logs",
    }),
    get_settings: () => ({
      theme: "system",
      language,
      updateChannel: "stable",
    }),
    set_language: ({ language: next }: { language: string }) => {
      language = next;
      return { theme: "system", language, updateChannel: "stable" };
    },
    license_status: () => ({
      state: "expiring",
      message: { key: "tasks.cancelled" },
      configured: true,
      expiresAt: "2027-01-01T00:00:00Z",
      warningAt: null,
      licenseId: "8f0c5a8e-1111-2222-3333-444455556666",
    }),
    projects_list: () => ({
      projects: [{ id: "a", name: "Line A", description: "Inspection" }],
      unavailable: [],
      problems: {},
      activeId: "a",
      openedAt: { a: Date.parse("2026-12-09T06:30:00Z") },
      revision: 1,
    }),
    projects_take_imported: () => [],
    example_note_read: () => ({
      projectId: "a",
      text: "Check the fixture",
      savedHereAt: "2026-12-09T06:30:00Z",
      report: null,
    }),
    module_settings_get: () => ({ value: { pageSize: 50 }, problem: null }),
    project_settings_get: () => ({
      projectId: "a",
      value: { reportTitle: "Report" },
      problem: null,
    }),
    mcp_status: () => ({ enabled: false, port: 8765, url: null }),
    tray_autostart_status: () => ({
      tray: true,
      autostart: true,
      closeToTray: true,
      launchAtLogin: false,
      startHidden: false,
      notice: "disabledBySystem",
    }),
    update_check: () => ({ status: "current" }),
    update_progress: () => ({ revision: 0, phase: "idle" }),
    tasks_list: () => ({
      tasks: [
        {
          id: 1,
          title: { key: "example.report.title" },
          module: "example-note",
          projectId: "a",
          projectName: "Line A",
          status: "running",
          progress: 0.2,
          step: {
            key: "example.report.step",
            params: { step: "1", total: "5" },
          },
          message: null,
          cancelRequested: false,
          startedAt: "2026-12-09T06:30:00Z",
          finishedAt: null,
        },
      ],
      revision: 1,
    }),
    diagnostics_upload_status: () => ({
      configured: false,
      problem: null,
      destination: null,
      maxBytes: 0,
      autoSend: false,
      sending: false,
      pendingCrash: null,
      contents: [],
      excluded: [],
      descriptionLimit: 2000,
      contactLimit: 200,
    }),
    webview_recovery_take: () => null,
  };
  mockIPC(
    (command, payload) =>
      (
        responses[command as Command] as
          ((args: unknown) => unknown) | undefined
      )?.(payload) ?? null,
    { shouldMockEvents: true },
  );
}

const pages = [
  { path: "/projects", heading: "Projects", ready: "Line A" },
  { path: "/workspace", heading: "Overview", ready: "Check the fixture" },
  { path: "/settings", heading: "Settings", ready: "Start minimized to tray" },
  { path: "/license", heading: "License", ready: "Cancelled" },
  { path: "/about", heading: "About", ready: "Test App" },
];

test.each(pages)(
  "界面语言设为英文后，$path 页没有未翻译的中文",
  async ({ path, heading, ready }) => {
    window.history.replaceState(null, "", `#${path}`);
    render(<App />);
    expect(
      await screen.findByRole("heading", { name: heading, level: 1 }),
    ).toBeVisible();
    await screen.findAllByText(ready, { exact: false });
    expect(document.documentElement.lang).toBe("en-US");
    expect(untranslated(document.body, Object.values(languageNames))).toEqual(
      [],
    );
  },
);

test("在设置页切换界面语言立即生效，并记住所选语言", async () => {
  window.history.replaceState(null, "", "#/settings");
  const user = userEvent.setup();
  const view = render(<App />);
  await screen.findByRole("heading", { name: "Settings", level: 1 });
  await user.click(
    within(screen.getByRole("group", { name: "Language" })).getByRole(
      "button",
      { name: languageNames["zh-CN"] },
    ),
  );
  expect(
    await screen.findByRole("heading", { name: "设置", level: 1 }),
  ).toBeVisible();
  expect(language).toBe("zh-CN");
  expect(localStorage.getItem("ly-desktop:language")).toBe("zh-CN");
  view.unmount();

  language = "en-US";
  render(<App />);
  expect(
    await screen.findByRole("heading", { name: "设置", level: 1 }),
  ).toBeVisible();
  await waitFor(() =>
    expect(
      screen.getByRole("heading", { name: "Settings", level: 1 }),
    ).toBeVisible(),
  );
});
