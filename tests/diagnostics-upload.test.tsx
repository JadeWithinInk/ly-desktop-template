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
import type { Command, Task, UploadStatus } from "../src/desktop";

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
  window.history.replaceState(null, "", "#/about");
  mockWindows("main");
});
afterEach(() => {
  cleanup();
  clearMocks();
});

const ready = (overrides: Partial<UploadStatus> = {}): UploadStatus => ({
  configured: true,
  problem: null,
  destination: "support.example.com",
  maxBytes: 32 * 1024 * 1024,
  autoSend: false,
  sending: false,
  pendingCrash: null,
  contents: [
    { path: "app.json", description: "应用名称与版本" },
    {
      path: "logs/",
      description: {
        key: "diagnostics.contents.logs",
        params: { limit: "64" },
      },
    },
    {
      path: "modules/example-note/",
      description: {
        key: "diagnostics.contents.module",
        params: { name: "example-note" },
      },
    },
  ],
  excluded: ["授权模块的本机存储", { key: "diagnostics.excluded.activation" }],
  descriptionLimit: 4000,
  contactLimit: 200,
  ...overrides,
});

const upload = (overrides: Partial<Task> = {}): Task => ({
  id: 7,
  title: { key: "diagnostics.upload.title" },
  module: "diagnostics-upload",
  projectId: null,
  projectName: null,
  status: "running",
  progress: 0.5,
  step: {
    key: "diagnostics.upload.progress",
    params: { sent: "1.0 MiB", total: "2.0 MiB" },
  },
  message: null,
  cancelRequested: false,
  startedAt: "2026-12-11T10:00:00+08:00",
  finishedAt: null,
  ...overrides,
});

type Handlers = Record<Command, (args: Record<string, unknown>) => unknown>;

function backend(override: Partial<Handlers>) {
  mockIPC(
    (command, payload) => {
      const handler = override[command as Command];
      if (handler) return handler(payload as Record<string, unknown>);
      switch (command as Command) {
        case "license_status":
          return { state: "unconfigured", message: "", configured: false };
        case "get_settings":
          return { theme: "system" };
        case "projects_list":
          return { projects: [], activeId: null, revision: 0 };
        case "update_check":
          return { status: "unconfigured" };
        case "app_info":
          return { name: "测试应用", version: "1.0.0" };
        case "tasks_list":
          return { tasks: [], revision: 0 };
        default:
          return null;
      }
    },
    { shouldMockEvents: true },
  );
}

test("未配置回传 → 关于页只有导出，没有发送入口和自动发送开关", async () => {
  backend({
    diagnostics_upload_status: () => ready({ configured: false }),
  });
  render(<App />);
  expect(
    await screen.findByRole("button", { name: "导出诊断包" }),
  ).toBeVisible();
  await waitFor(() =>
    expect(screen.queryByText("上次运行异常退出")).toBeNull(),
  );
  expect(screen.queryByRole("button", { name: "发送给技术支持" })).toBeNull();
  expect(
    screen.queryByRole("checkbox", { name: "异常退出后自动发送诊断包" }),
  ).toBeNull();
});

test("配置有误 → 显示原因，不提供发送", async () => {
  backend({
    diagnostics_upload_status: () =>
      ready({
        problem: { key: "diagnostics.config.https" },
        destination: null,
      }),
  });
  render(<App />);
  expect(
    await screen.findByText(
      /诊断回传配置有误，无法发送：诊断回传地址必须使用 HTTPS/,
    ),
  ).toBeVisible();
  expect(screen.queryByRole("button", { name: "发送给技术支持" })).toBeNull();
});

test("发送给技术支持 → 先列出发送内容并由用户确认，之后显示进度和回执", async () => {
  const start = vi.fn(() => 7);
  backend({
    diagnostics_upload_status: () => ready(),
    diagnostics_upload_start: start,
  });
  const user = userEvent.setup();
  render(<App />);
  await user.click(
    await screen.findByRole("button", { name: "发送给技术支持" }),
  );
  const dialog = within(
    await screen.findByRole("dialog", { name: "将诊断包发送给技术支持？" }),
  );
  expect(dialog.getByText(/support\.example\.com/)).toBeVisible();
  expect(dialog.getByText("app.json")).toBeVisible();
  expect(dialog.getByText(/保留期内的运行日志，合计最多 64 MiB/)).toBeVisible();
  expect(
    dialog.getByText(/业务模块 example-note 提供的诊断信息/),
  ).toBeVisible();
  expect(dialog.getByText("授权模块的本机存储")).toBeVisible();
  expect(
    dialog.getByText("激活凭据（只在激活请求中使用，不落盘）"),
  ).toBeVisible();
  expect(start).not.toHaveBeenCalled();

  await user.type(
    dialog.getByLabelText("问题描述（可选）"),
    "导入项目后界面卡住",
  );
  await user.type(dialog.getByLabelText(/联系方式/), "李工 0571-0000");
  await user.click(dialog.getByRole("button", { name: "同意并发送" }));
  expect(start).toHaveBeenCalledWith({
    description: "导入项目后界面卡住",
    contact: "李工 0571-0000",
    afterCrash: false,
  });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

  await act(() => emit("tasks:changed", { tasks: [upload()], revision: 1 }));
  expect(
    await screen.findByRole("progressbar", { name: "诊断包发送进度" }),
  ).toBeVisible();
  expect(screen.getByText("正在上传诊断包：1.0 MiB / 2.0 MiB")).toBeVisible();
  expect(screen.getByRole("button", { name: "正在发送…" })).toBeDisabled();

  await act(() =>
    emit("tasks:changed", {
      tasks: [
        upload({
          status: "succeeded",
          progress: 1,
          message: {
            key: "diagnostics.upload.sentWithReceipt",
            params: { receipt: "R-42" },
          },
        }),
      ],
      revision: 2,
    }),
  );
  expect((await screen.findAllByText(/回执编号：R-42/)).length).toBeGreaterThan(
    0,
  );
  expect(screen.getByRole("button", { name: "发送给技术支持" })).toBeEnabled();
});

test("发送失败 → 显示原因和本地保留位置；取消确认 → 不发送", async () => {
  const start = vi.fn(() => 8);
  backend({
    diagnostics_upload_status: () => ready(),
    diagnostics_upload_start: start,
    tasks_list: () => ({
      tasks: [
        upload({
          status: "failed",
          message: {
            key: "diagnostics.upload.kept",
            params: {
              reason: {
                key: "diagnostics.upload.failed",
                params: {
                  count: 4,
                  reason: { key: "diagnostics.upload.timeout" },
                },
              },
              path: "C:\\data\\diagnostics\\outbox\\a.zip",
            },
          },
        }),
      ],
      revision: 1,
    }),
  });
  const user = userEvent.setup();
  render(<App />);
  expect(
    await screen.findByText(
      /诊断包发送失败（已尝试 4 次）：请求超时。诊断包已保留在 C:\\data\\diagnostics\\outbox\\a\.zip/,
    ),
  ).toBeVisible();
  await user.click(screen.getByRole("button", { name: "发送给技术支持" }));
  const dialog = within(await screen.findByRole("dialog"));
  await user.click(dialog.getByRole("button", { name: "取消" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(start).not.toHaveBeenCalled();
});

test("自动发送开关 → 保存到应用设置", async () => {
  const set = vi.fn((args: Record<string, unknown>) =>
    ready({ autoSend: args.enabled as boolean }),
  );
  backend({
    diagnostics_upload_status: () => ready(),
    diagnostics_auto_send_set: set,
  });
  const user = userEvent.setup();
  render(<App />);
  const toggle = await screen.findByRole("checkbox", {
    name: "异常退出后自动发送诊断包",
  });
  expect(toggle).not.toBeChecked();
  await user.click(toggle);
  expect(set).toHaveBeenCalledWith({ enabled: true });
  await waitFor(() => expect(toggle).toBeChecked());
  await user.click(toggle);
  expect(set).toHaveBeenLastCalledWith({ enabled: false });
  await waitFor(() => expect(toggle).not.toBeChecked());
});

const crashed = ready({
  pendingCrash: {
    ending: "abnormal",
    startedAt: "2026-12-10T08:30:00+08:00",
    version: "1.0.0",
  },
});

test("上次异常退出 → 启动后询问，确认内容后带上异常退出标记发送", async () => {
  window.history.replaceState(null, "", "#/projects");
  const start = vi.fn(() => 9);
  const dismiss = vi.fn(() => ready());
  backend({
    diagnostics_upload_status: () => crashed,
    diagnostics_upload_start: start,
    diagnostics_crash_dismiss: dismiss,
  });
  const user = userEvent.setup();
  render(<App />);
  const prompt = within(
    await screen.findByRole("dialog", { name: "上次运行异常退出" }),
  );
  expect(prompt.getByText(/版本 1\.0\.0/)).toBeVisible();
  await user.click(prompt.getByRole("button", { name: "查看并发送" }));
  const dialog = within(
    await screen.findByRole("dialog", { name: "将诊断包发送给技术支持？" }),
  );
  await user.click(dialog.getByRole("button", { name: "同意并发送" }));
  expect(start).toHaveBeenCalledWith({
    description: "",
    contact: "",
    afterCrash: true,
  });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
});

test("上次异常退出 → 选择不发送后不再询问", async () => {
  window.history.replaceState(null, "", "#/projects");
  const start = vi.fn(() => 9);
  const dismiss = vi.fn(() => ready());
  backend({
    diagnostics_upload_status: () => crashed,
    diagnostics_upload_start: start,
    diagnostics_crash_dismiss: dismiss,
  });
  const user = userEvent.setup();
  render(<App />);
  const prompt = within(
    await screen.findByRole("dialog", { name: "上次运行异常退出" }),
  );
  await user.click(prompt.getByRole("button", { name: "不发送" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(dismiss).toHaveBeenCalledTimes(1);
  expect(start).not.toHaveBeenCalled();
});
