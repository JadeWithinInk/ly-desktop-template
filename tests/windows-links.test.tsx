import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import "@testing-library/jest-dom/vitest";
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
import type { ComponentType } from "react";
import type { Command } from "../src/desktop";

let App: ComponentType;
beforeAll(async () => {
  vi.stubGlobal("isTauri", true);
  vi.stubGlobal("matchMedia", () => ({
    matches: false,
    addEventListener() {},
    removeEventListener() {},
  }));
  Element.prototype.hasPointerCapture ??= () => false;
  Element.prototype.releasePointerCapture ??= () => {};
  Element.prototype.scrollIntoView ??= () => {};
  App = (await import("../src/app/App")).default;
});
afterEach(() => {
  cleanup();
  clearMocks();
});

type Handler = (args: Record<string, unknown>) => unknown;

function backend(override: Partial<Record<string, Handler>> = {}) {
  let activeId = "a";
  let revision = 1;
  let links: unknown[] = [];
  const projects = [
    { id: "a", name: "项目 A", description: "" },
    { id: "b", name: "项目 B", description: "" },
  ];
  const notes: Record<string, string> = { a: "A 的备注", b: "B 的备注" };
  const note = (projectId: string) => ({
    projectId,
    text: notes[projectId],
    savedHereAt: null,
    report: null,
  });
  const snapshot = () => ({
    projects: [...projects],
    unavailable: [],
    problems: {},
    activeId,
    openedAt: {},
    revision,
  });
  const calls: { command: string; args: Record<string, unknown> }[] = [];
  const handlers: Partial<Record<string, Handler>> = {
    license_status: () => ({
      state: "valid",
      message: "",
      configured: false,
      expiresAt: null,
      warningAt: null,
      licenseId: null,
    }),
    get_settings: () => ({ theme: "system" }),
    projects_list: snapshot,
    projects_switch: ({ id }) => {
      activeId = id as string;
      revision++;
      return snapshot();
    },
    projects_take_imported: () => [],
    tasks_list: () => ({ tasks: [], revision: 0 }),
    update_check: () => ({ status: "current" }),
    app_info: () => ({ name: "测试应用", version: "1.0.0" }),
    example_note_read: () => note(activeId),
    example_note_load: ({ projectId }) => note(projectId as string),
    example_note_write: ({ projectId, text }) => {
      notes[projectId as string] = text as string;
      return { ...note(projectId as string), savedHereAt: "2026-01-02" };
    },
    window_open: () => "aux-note-1",
    links_take: () => {
      const taken = links;
      links = [];
      return taken;
    },
    "plugin:window|title": () => "项目备注 - 项目 B",
    ...override,
  };
  mockIPC(
    (command, payload) => {
      const args = (payload ?? {}) as Record<string, unknown>;
      calls.push({ command, args });
      return handlers[command]?.(args) ?? null;
    },
    { shouldMockEvents: true },
  );
  const called = (command: Command | string) =>
    calls.filter((c) => c.command === command).map((c) => c.args);
  return {
    called,
    notes,
    projects,
    active: () => activeId,
    queue: (...next: unknown[]) => (links = [...links, ...next]),
  };
}

function openAuxiliary(hash: string) {
  window.history.replaceState(null, "", hash);
  mockWindows("aux-note-1", "main");
}

function openMain(hash = "#/workspace") {
  window.history.replaceState(null, "", hash);
  mockWindows("main");
}

test("备注窗口按绑定的项目读写，不随主窗口的当前项目，也不检查授权与更新", async () => {
  openAuxiliary("#/windows/note?project=b");
  const { called, notes } = backend();
  const user = userEvent.setup();
  render(<App />);
  const field = await screen.findByDisplayValue("B 的备注");
  expect(await screen.findByText("项目备注 - 项目 B")).toBeVisible();
  expect(called("example_note_load")).toContainEqual({ projectId: "b" });
  expect(called("example_note_read")).toEqual([]);
  expect(screen.queryByRole("navigation", { name: "应用导航" })).toBeNull();
  expect(screen.queryByRole("button", { name: "在新窗口中打开" })).toBeNull();

  await user.clear(field);
  await user.type(field, "窗口里改的");
  await user.keyboard("{Control>}s{/Control}");
  await waitFor(() => expect(notes.b).toBe("窗口里改的"));
  expect(notes.a).toBe("A 的备注");
  expect(called("license_status")).toEqual([]);
  expect(called("update_check")).toEqual([]);
});

test("绑定的项目不在列表中时，备注窗口说明原因而不显示编辑区", async () => {
  openAuxiliary("#/windows/note?project=gone");
  backend();
  render(<App />);
  expect(
    await screen.findByText(
      "该窗口绑定的项目已删除或无法打开，可以关闭此窗口。",
    ),
  ).toBeVisible();
  expect(screen.queryByRole("textbox", { name: "备注" })).toBeNull();
});

test("未登记的窗口路由显示页面不存在", async () => {
  openAuxiliary("#/windows/unknown");
  backend();
  render(<App />);
  expect(
    await screen.findByText("该窗口的页面不存在，可以关闭此窗口。"),
  ).toBeVisible();
});

test("主窗口的备注卡片可以在新窗口中打开当前项目的备注", async () => {
  openMain();
  const { called } = backend();
  const user = userEvent.setup();
  render(<App />);
  await screen.findByDisplayValue("A 的备注");
  await user.click(screen.getByRole("button", { name: "在新窗口中打开" }));
  await waitFor(() =>
    expect(called("window_open")).toEqual([
      { kind: "note", params: { project: "a" } },
    ]),
  );
});

test("打开窗口失败时提示原因", async () => {
  openMain();
  backend({
    window_open: () => {
      throw new Error("最多同时打开 32 个辅助窗口");
    },
  });
  const user = userEvent.setup();
  render(<App />);
  await screen.findByDisplayValue("A 的备注");
  await user.click(screen.getByRole("button", { name: "在新窗口中打开" }));
  expect(
    await screen.findByText("无法打开窗口：最多同时打开 32 个辅助窗口"),
  ).toBeVisible();
});

test("启动前到达的协议链接：切换到指定项目并回到工作台", async () => {
  openMain("#/settings");
  const { called, queue, active } = backend();
  queue({ action: "open-project", params: { project: "b" } });
  render(<App />);
  await waitFor(() => expect(active()).toBe("b"));
  expect(called("projects_switch")).toEqual([{ id: "b" }]);
  expect(await screen.findByDisplayValue("B 的备注")).toBeVisible();
});

test("运行中收到的协议链接：有未保存修改时先询问，取消则不切换", async () => {
  openMain();
  const { called, queue, active } = backend();
  const user = userEvent.setup();
  render(<App />);
  const field = await screen.findByDisplayValue("A 的备注");
  await user.type(field, "草稿");
  await waitFor(() => expect(called("links_take").length).toBeGreaterThan(0));
  queue({ action: "open-project", params: { project: "b" } });
  await emit("links:received");
  const dialog = await screen.findByRole("dialog", {
    name: "切换项目前保存修改？",
  });
  await user.click(
    (await screen.findAllByRole("button", { name: "取消" })).at(-1)!,
  );
  await waitFor(() => expect(dialog).not.toBeInTheDocument());
  expect(active()).toBe("a");
  expect(called("projects_switch")).toEqual([]);
});

test("协议链接打开页面：只接受已知页面", async () => {
  openMain();
  const { queue } = backend();
  render(<App />);
  await screen.findByDisplayValue("A 的备注");
  queue(
    { action: "open-page", params: { path: "/evil" } },
    { action: "open-page", params: { path: "/settings" } },
  );
  await emit("links:received");
  expect(await screen.findByText("链接指向的页面不存在：/evil")).toBeVisible();
  expect(
    await screen.findByRole("heading", { level: 1, name: "设置" }),
  ).toBeVisible();
});

test("其他窗口修改设置后，本窗口跟随广播更新", async () => {
  openAuxiliary("#/windows/note?project=a");
  backend();
  render(<App />);
  await screen.findByDisplayValue("A 的备注");
  await emit("settings:changed", { theme: "dark" });
  await waitFor(() =>
    expect(document.querySelector(".app-theme")?.outerHTML).toMatch(/dark/),
  );
});
