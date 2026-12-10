import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import {
  act,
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
import type { Command, Task, Tasks } from "../src/desktop";

let App: ComponentType;
beforeAll(async () => {
  vi.stubGlobal("isTauri", true);
  vi.stubGlobal("matchMedia", () => ({
    matches: false,
    addEventListener() {},
    removeEventListener() {},
  }));
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  App = (await import("../src/app/App")).default;
});
beforeEach(() => {
  window.history.replaceState(null, "", "#/workspace");
  mockWindows("main");
});
afterEach(() => {
  cleanup();
  clearMocks();
});

const report = (overrides: Partial<Task> = {}): Task => ({
  id: 1,
  title: "生成示例报告",
  module: "example-note",
  projectId: "a",
  projectName: "项目 A",
  status: "running",
  progress: 0.4,
  step: "正在整理第 3/5 部分",
  message: null,
  cancelRequested: false,
  startedAt: "2026-12-10T10:00:00+08:00",
  finishedAt: null,
  ...overrides,
});

const changed = (snapshot: Tasks) => act(() => emit("tasks:changed", snapshot));

type Handlers = Record<Command, (args: Record<string, unknown>) => unknown>;

function backend(override: Partial<Handlers>) {
  mockIPC(
    (command, payload) => {
      const handler = override[command as Command];
      if (handler) return handler(payload as Record<string, unknown>);
      switch (command as Command) {
        case "license_status":
          return { state: "valid", message: "", configured: true };
        case "get_settings":
          return { theme: "system" };
        case "projects_list":
          return {
            projects: [
              { id: "a", name: "项目 A", description: "" },
              { id: "b", name: "项目 B", description: "" },
            ],
            activeId: "a",
            revision: 1,
          };
        case "update_check":
          return { status: "current" };
        case "app_info":
          return { name: "测试应用", version: "1.0.0" };
        case "tasks_list":
          return { tasks: [], revision: 0 };
        case "example_note_read":
          return { projectId: "a", text: "", savedHereAt: null, report: null };
        default:
          return null;
      }
    },
    { shouldMockEvents: true },
  );
}

async function openTaskCenter(name: RegExp | string) {
  const user = userEvent.setup();
  await user.click(await screen.findByRole("button", { name }));
  return within(await screen.findByRole("dialog", { name: "后台任务" }));
}

test("从示例页启动报告 → 标题栏显示进度，用户可取消，取消后不弹出结束提示", async () => {
  const start = vi.fn(() => 1);
  const cancel = vi.fn(() => ({
    tasks: [report({ cancelRequested: true })],
    revision: 3,
  }));
  backend({ example_report_start: start, tasks_cancel: cancel });
  const user = userEvent.setup();
  render(<App />);
  await user.click(await screen.findByRole("button", { name: "生成报告" }));
  expect(start).toHaveBeenCalledWith({ projectId: "a" });
  expect(screen.queryByRole("button", { name: /任务进行中/ })).toBeNull();

  await changed({ tasks: [report({ progress: 0.2 })], revision: 1 });
  await changed({ tasks: [report()], revision: 2 });
  const panel = await openTaskCenter("1 个任务进行中");
  expect(panel.getByText("项目：项目 A")).toBeVisible();
  expect(panel.getByText("正在整理第 3/5 部分")).toBeVisible();
  const progress = panel.getByRole("progressbar", { name: "生成示例报告进度" });
  expect(progress).toHaveAttribute("aria-valuenow", "40");
  expect(screen.getByRole("button", { name: "生成报告" })).toBeDisabled();

  await user.click(panel.getByRole("button", { name: "取消生成示例报告" }));
  expect(cancel).toHaveBeenCalledWith({ id: 1 });
  expect(await panel.findByText("正在取消")).toBeVisible();

  const cancelled = report({
    status: "cancelled",
    message: "已取消",
    finishedAt: "x",
  });
  await changed({ tasks: [cancelled], revision: 4 });
  expect(await panel.findByText("已取消")).toBeVisible();
  expect(screen.queryByText(/生成示例报告[：失]/)).toBeNull();
  expect(screen.getByRole("button", { name: "生成报告" })).toBeEnabled();
});

test("任务在后台结束 → 成功和失败各给出一次提示，成功后示例页显示新报告", async () => {
  let saved: string | null = null;
  backend({
    example_note_read: () => ({
      projectId: "a",
      text: "",
      savedHereAt: null,
      report: saved,
    }),
    tasks_clear: () => ({ tasks: [], revision: 9 }),
  });
  render(<App />);
  expect(await screen.findByText("尚未生成报告")).toBeVisible();

  await changed({ tasks: [report()], revision: 1 });
  saved = "项目：项目 A\n备注字数：0\n";
  const done = report({
    status: "succeeded",
    message: "已写入项目「项目 A」",
    finishedAt: "x",
  });
  await changed({ tasks: [done], revision: 2 });
  const succeeded = "生成示例报告：已写入项目「项目 A」";
  const success = await screen.findByText(succeeded);
  expect(await screen.findByText(/备注字数：0/)).toBeVisible();
  await changed({ tasks: [done], revision: 3 });
  expect(screen.getByText(succeeded)).toBe(success);

  const failed = report({
    id: 2,
    projectId: "gone",
    projectName: "旧项目",
    status: "failed",
    message: "任务所属的项目已不可用：找不到项目",
    finishedAt: "x",
  });
  const failure = "生成示例报告失败：任务所属的项目已不可用：找不到项目";
  await changed({ tasks: [failed, done], revision: 4 });
  const shown = await screen.findByText(failure);
  await changed({ tasks: [failed, done], revision: 5 });
  expect(screen.getByText(failure)).toBe(shown);

  const panel = await openTaskCenter("后台任务");
  expect(panel.getByText("项目：旧项目（已删除）")).toBeVisible();
  expect(panel.getByText("失败")).toBeVisible();
  const clear = panel.getByRole("button", { name: "清除已结束" });
  await userEvent.setup().click(clear);
  await waitFor(() =>
    expect(screen.queryByRole("button", { name: "后台任务" })).toBeNull(),
  );
});

test("较早发出的任务快照晚到 → 不覆盖已显示的较新状态", async () => {
  let finishCancel: (snapshot: Tasks) => void = () => {};
  backend({
    tasks_list: () => ({ tasks: [report()], revision: 2 }),
    tasks_cancel: () =>
      new Promise<Tasks>((resolve) => (finishCancel = resolve)),
  });
  render(<App />);
  const panel = await openTaskCenter("1 个任务进行中");
  const cancel = panel.getByRole("button", { name: "取消生成示例报告" });
  await userEvent.setup().click(cancel);

  const done = report({
    status: "succeeded",
    message: "完成",
    finishedAt: "x",
  });
  await changed({ tasks: [done], revision: 5 });
  expect(await panel.findByText("已完成")).toBeVisible();
  const stale = { tasks: [report({ cancelRequested: true })], revision: 3 };
  await act(async () => finishCancel(stale));
  await changed({ tasks: [report({ progress: 0.9 })], revision: 4 });
  expect(panel.getByText("已完成")).toBeVisible();
  expect(panel.queryByRole("progressbar")).toBeNull();
  expect(screen.queryByRole("button", { name: /任务进行中/ })).toBeNull();
});
