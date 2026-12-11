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
import { emit } from "@tauri-apps/api/event";
import type { ComponentType } from "react";
import type { Command } from "../src/desktop";

const external = vi.hoisted(() => ({
  dirty: false,
  save: (() => {}) as () => unknown,
}));

vi.mock("../src/app/PackageImports", async () => {
  const { useUnsavedChanges } = await import("../src/app/unsaved");
  return {
    PackageImports() {
      useUnsavedChanges("test:external", external.dirty, {
        label: "外部草稿",
        persistent: true,
        save: () => external.save(),
      });
      return null;
    },
  };
});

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
beforeEach(() => {
  window.history.replaceState(null, "", "#/workspace");
  mockWindows("main");
  external.dirty = false;
  external.save = () => {};
});
afterEach(() => {
  cleanup();
  clearMocks();
});

type Handler = (args: Record<string, unknown>) => unknown;

function backend(override: Partial<Record<Command, Handler>> = {}) {
  let activeId = "a";
  let revision = 1;
  const notes: Record<string, string> = { a: "A 的备注", b: "B 的备注" };
  const projects = [
    { id: "a", name: "项目 A", description: "" },
    { id: "b", name: "项目 B", description: "" },
  ];
  const snapshot = () => ({
    projects: [...projects],
    activeId,
    openedAt: {},
    revision,
  });
  const calls: { command: string; args: Record<string, unknown> }[] = [];
  const handlers: Partial<Record<Command, Handler>> = {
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
    projects_delete: ({ id }) => {
      projects.splice(
        projects.findIndex((p) => p.id === id),
        1,
      );
      if (activeId === id) activeId = "";
      revision++;
      return { ...snapshot(), activeId: activeId || null };
    },
    projects_take_imported: () => [],
    tasks_list: () => ({ tasks: [], revision: 0 }),
    update_check: () => ({ status: "current" }),
    app_info: () => ({ name: "测试应用", version: "1.0.0" }),
    example_note_read: () => ({
      projectId: activeId,
      text: notes[activeId],
      savedHereAt: null,
      report: null,
    }),
    example_note_write: ({ projectId, text }) => {
      notes[projectId as string] = text as string;
      return {
        projectId,
        text,
        savedHereAt: "2026-01-02T03:04:05+08:00",
        report: null,
      };
    },
    window_close_ack: () => true,
    ...override,
  };
  mockIPC(
    (command, payload) => {
      const args = (payload ?? {}) as Record<string, unknown>;
      calls.push({ command, args });
      return handlers[command as Command]?.(args) ?? null;
    },
    { shouldMockEvents: true },
  );
  const called = (command: Command) =>
    calls.filter((c) => c.command === command).map((c) => c.args);
  return { notes, called, active: () => activeId };
}

async function editNote(text = "改过的备注") {
  const user = userEvent.setup();
  render(<App />);
  const field = await screen.findByDisplayValue("A 的备注");
  await user.clear(field);
  await user.type(field, text);
  return { user, field };
}

const prompt = (name: string) => screen.findByRole("dialog", { name });
const requestClose = (request = 1) =>
  emit("window:close-requested", { request });

test("没有未保存修改时，关闭请求立即放行且不弹确认", async () => {
  const { called } = backend();
  render(<App />);
  await screen.findByDisplayValue("A 的备注");
  await requestClose(7);
  await waitFor(() =>
    expect(called("window_close_resolve")).toEqual([
      { request: 7, proceed: true },
    ]),
  );
  expect(called("window_close_ack")).toEqual([{ request: 7 }]);
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("编辑备注 → 标题栏与后端都知道有未保存修改；撤销、重做、Ctrl+S 可用", async () => {
  const { called, notes } = backend();
  const { user, field } = await editNote("新内容");
  expect(screen.getByText("未保存")).toBeVisible();
  expect(screen.getByText("有未保存的修改")).toBeVisible();
  await waitFor(() =>
    expect(called("unsaved_report").at(-1)).toEqual({ dirty: true }),
  );

  await user.keyboard("{Control>}z{/Control}");
  expect(field).toHaveValue("A 的备注");
  expect(screen.queryByText("未保存")).toBeNull();
  await user.keyboard("{Control>}y{/Control}");
  expect(field).toHaveValue("新内容");
  await user.keyboard("{Control>}z{/Control}");
  await user.keyboard("{Control>}{Shift>}z{/Shift}{/Control}");
  expect(field).toHaveValue("新内容");

  await user.keyboard("{Control>}s{/Control}");
  expect(await screen.findByText(/本机上次保存/)).toBeVisible();
  expect(notes.a).toBe("新内容");
  expect(screen.queryByText("未保存")).toBeNull();
  await waitFor(() =>
    expect(called("unsaved_report").at(-1)).toEqual({ dirty: false }),
  );
  expect(screen.getByRole("button", { name: "撤销" })).toBeEnabled();
  await user.type(field, "。");
  await user.click(screen.getByRole("button", { name: "撤销" }));
  expect(field).toHaveValue("新内容");
  expect(screen.queryByText("未保存")).toBeNull();
  await user.click(screen.getByRole("button", { name: "撤销" }));
  expect(field).toHaveValue("A 的备注");
  expect(screen.getByText("未保存")).toBeVisible();
});

test("关窗确认：取消保留编辑，不保存则放行并还原内容", async () => {
  const { called, notes } = backend();
  const { user, field } = await editNote();
  await requestClose(1);
  let dialog = within(await prompt("关闭前保存修改？"));
  expect(dialog.getByText(/项目备注/)).toBeVisible();
  await user.click(dialog.getByRole("button", { name: "取消" }));
  await waitFor(() =>
    expect(called("window_close_resolve")).toEqual([
      { request: 1, proceed: false },
    ]),
  );
  expect(field).toHaveValue("改过的备注");

  await requestClose(2);
  dialog = within(await prompt("关闭前保存修改？"));
  await user.click(dialog.getByRole("button", { name: "不保存" }));
  await waitFor(() =>
    expect(called("window_close_resolve").at(-1)).toEqual({
      request: 2,
      proceed: true,
    }),
  );
  expect(notes.a).toBe("A 的备注");
  expect(field).toHaveValue("A 的备注");
});

test("关窗确认：保存失败时不关闭并显示原因，重试成功后放行", async () => {
  let fail = true;
  const written: string[] = [];
  const { called } = backend({
    example_note_write: ({ projectId, text }) => {
      if (fail) throw new Error("磁盘已满");
      written.push(text as string);
      return { projectId, text, savedHereAt: null, report: null };
    },
  });
  const { user } = await editNote();
  await requestClose(3);
  const dialog = within(await prompt("关闭前保存修改？"));
  await user.click(dialog.getByRole("button", { name: "保存" }));
  expect(await dialog.findByText("保存失败：磁盘已满")).toBeVisible();
  expect(called("window_close_resolve")).toEqual([]);

  fail = false;
  await user.click(dialog.getByRole("button", { name: "保存" }));
  await waitFor(() =>
    expect(called("window_close_resolve")).toEqual([
      { request: 3, proceed: true },
    ]),
  );
  expect(written).toEqual(["改过的备注"]);
});

test("界面应答过晚（后端已超时放行）时不再弹出确认", async () => {
  const { called } = backend({ window_close_ack: () => false });
  await editNote();
  await requestClose(4);
  await waitFor(() => expect(called("window_close_ack")).toHaveLength(1));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(called("window_close_resolve")).toEqual([]);
});

test("侧栏切换项目：取消则留在原项目，保存后再切换", async () => {
  const { called, notes, active } = backend();
  const { user } = await editNote();
  const pick = async () => {
    await user.click(screen.getByRole("combobox", { name: "当前项目" }));
    await user.click(await screen.findByRole("option", { name: "项目 B" }));
  };
  await pick();
  let dialog = within(await prompt("切换项目前保存修改？"));
  await user.click(dialog.getByRole("button", { name: "取消" }));
  expect(called("projects_switch")).toEqual([]);
  expect(screen.getByDisplayValue("改过的备注")).toBeVisible();

  await pick();
  dialog = within(await prompt("切换项目前保存修改？"));
  await user.click(dialog.getByRole("button", { name: "保存" }));
  expect(await screen.findByDisplayValue("B 的备注")).toBeVisible();
  expect(notes.a).toBe("改过的备注");
  expect(active()).toBe("b");
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("离开编辑页：取消则留在原页，不保存则离开", async () => {
  const { called } = backend();
  const { user } = await editNote();
  const nav = within(screen.getByRole("navigation", { name: "应用导航" }));
  await user.click(nav.getByRole("link", { name: "项目" }));
  let dialog = within(await prompt("离开页面前保存修改？"));
  await user.click(dialog.getByRole("button", { name: "取消" }));
  expect(screen.getByRole("heading", { name: "工作台" })).toBeVisible();
  expect(screen.getByDisplayValue("改过的备注")).toBeVisible();

  await user.click(nav.getByRole("link", { name: "项目" }));
  dialog = within(await prompt("离开页面前保存修改？"));
  await user.click(dialog.getByRole("button", { name: "不保存" }));
  expect(
    await screen.findByRole("heading", { name: "项目", level: 1 }),
  ).toBeVisible();
  expect(called("example_note_write")).toEqual([]);
  await waitFor(() =>
    expect(called("unsaved_report").at(-1)).toEqual({ dirty: false }),
  );
});

test("删除当前项目前询问；跨页面保留的草稿取消则不删除，不保存则删除", async () => {
  external.dirty = true;
  const { called } = backend();
  window.history.replaceState(null, "", "#/projects");
  const user = userEvent.setup();
  render(<App />);
  const remove = async () => {
    await user.click(await screen.findByRole("button", { name: "删除项目 A" }));
    const confirm = within(await screen.findByRole("dialog"));
    await user.click(confirm.getByRole("button", { name: "确认删除" }));
  };
  await remove();
  let dialog = within(await prompt("删除项目前保存修改？"));
  expect(dialog.getByText(/外部草稿/)).toBeVisible();
  await user.click(dialog.getByRole("button", { name: "取消" }));
  expect(called("projects_delete")).toEqual([]);
  await user.click(screen.getByRole("button", { name: "取消" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

  await remove();
  dialog = within(await prompt("删除项目前保存修改？"));
  await user.click(dialog.getByRole("button", { name: "不保存" }));
  await waitFor(() => expect(called("projects_delete")).toEqual([{ id: "a" }]));
});

test("删除非当前项目不询问", async () => {
  external.dirty = true;
  const { called } = backend();
  window.history.replaceState(null, "", "#/projects");
  const user = userEvent.setup();
  render(<App />);
  await user.click(await screen.findByRole("button", { name: "删除项目 B" }));
  const confirm = within(await screen.findByRole("dialog"));
  await user.click(confirm.getByRole("button", { name: "确认删除" }));
  await waitFor(() => expect(called("projects_delete")).toEqual([{ id: "b" }]));
  expect(screen.queryByText("删除项目前保存修改？")).toBeNull();
});

test("安装更新前询问：保存失败不安装，保存成功后安装", async () => {
  external.dirty = true;
  let fail = true;
  const saved = vi.fn();
  external.save = () => {
    if (fail) throw new Error("网络盘不可用");
    saved();
  };
  const { called } = backend({
    update_check: () => ({ status: "available", version: "2.0.0" }),
  });
  window.history.replaceState(null, "", "#/about");
  const user = userEvent.setup();
  render(<App />);
  const install = async () => {
    await user.click(await screen.findByRole("button", { name: "安装更新" }));
    const confirm = within(await prompt("下载并安装更新？"));
    await user.click(confirm.getByRole("button", { name: "下载并安装" }));
    return within(await prompt("安装更新前保存修改？"));
  };
  let dialog = await install();
  await user.click(dialog.getByRole("button", { name: "保存" }));
  expect(await dialog.findByText("保存失败：网络盘不可用")).toBeVisible();
  await user.click(dialog.getByRole("button", { name: "取消" }));
  expect(called("update_install")).toEqual([]);

  fail = false;
  dialog = await install();
  await user.click(dialog.getByRole("button", { name: "保存" }));
  await waitFor(() =>
    expect(called("update_install")).toEqual([{ expectedVersion: "2.0.0" }]),
  );
  expect(saved).toHaveBeenCalledTimes(1);
});
