import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import "@testing-library/jest-dom/vitest";
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import type { ComponentType, ReactNode } from "react";
import type { Command } from "../src/desktop";

type Reporter = typeof import("../src/app/errors");
let App: ComponentType;
let ErrorBoundary: ComponentType<{ children: ReactNode }>;
let errors: Reporter;
let clock = 0;

beforeAll(async () => {
  vi.stubGlobal("isTauri", true);
  vi.stubGlobal("matchMedia", () => ({
    matches: false,
    addEventListener() {},
    removeEventListener() {},
  }));
  App = (await import("../src/app/App")).default;
  ErrorBoundary = (await import("../src/layout/ErrorBoundary")).ErrorBoundary;
  errors = await import("../src/app/errors");
});
beforeEach(() => {
  clock += 3_600_000;
  vi.spyOn(Date, "now").mockReturnValue(clock);
  mockWindows("main");
});
afterEach(() => {
  cleanup();
  clearMocks();
  vi.restoreAllMocks();
});

function backend(
  override: Partial<
    Record<Command, (args: Record<string, unknown>) => unknown>
  > = {},
) {
  const reported: Record<string, unknown>[] = [];
  mockIPC((command, payload) => {
    const args = payload as Record<string, unknown>;
    if (command === "log_frontend_error") reported.push(args);
    const handler = override[command as Command];
    if (handler) return handler(args);
    switch (command as Command) {
      case "projects_list":
        return { projects: [], activeId: null, revision: 0 };
      case "get_settings":
        return { theme: "system" };
      case "update_check":
        return { status: "unconfigured" };
      case "license_status":
        return { state: "unconfigured", message: "", configured: false };
      case "app_info":
        return { name: "测试应用", version: "1.0.0" };
      default:
        return null;
    }
  });
  return reported;
}

function Broken(): never {
  throw new Error("组件渲染失败");
}

test("页面渲染出错 → 错误信息、路由和组件栈写入桌面日志", async () => {
  const reported = backend();
  vi.spyOn(console, "error").mockImplementation(() => {});
  window.history.replaceState(null, "", "#/workspace");
  render(
    <ErrorBoundary>
      <Broken />
    </ErrorBoundary>,
  );
  expect(await screen.findByText("组件渲染失败")).toBeVisible();
  await waitFor(() => expect(reported).toHaveLength(1));
  expect(reported[0]).toMatchObject({
    kind: "render",
    message: "组件渲染失败",
    route: "/workspace",
  });
  expect(reported[0].stack).toEqual(expect.stringContaining("组件栈："));
  expect(reported[0].stack).toEqual(expect.stringContaining("Broken"));
});

test("反复出错 → 每 10 秒最多上报 10 条，超长内容被截断", async () => {
  const reported = backend();
  for (let i = 0; i < 50; i++)
    errors.reportError("error", new Error("x".repeat(10_000)));
  await waitFor(() => expect(reported).toHaveLength(10));
  expect((reported[0].message as string).length).toBeLessThanOrEqual(
    4 * 1024 + 1,
  );
  clock += 10_000;
  vi.spyOn(Date, "now").mockReturnValue(clock);
  errors.reportError("rejection", "稍后的拒绝");
  await waitFor(() => expect(reported).toHaveLength(11));
  expect(reported[10]).toMatchObject({
    kind: "rejection",
    message: "稍后的拒绝",
    stack: null,
  });
});

test("未捕获异常与未处理的 Promise 拒绝 → 通过同一命令上报", async () => {
  const reported = backend();
  errors.installErrorReporting();
  window.dispatchEvent(
    new ErrorEvent("error", {
      error: new Error("全局异常"),
      message: "全局异常",
    }),
  );
  window.dispatchEvent(
    Object.assign(new Event("unhandledrejection"), {
      reason: new Error("未处理的拒绝"),
    }),
  );
  await waitFor(() => expect(reported).toHaveLength(2));
  expect(reported.map((r) => [r.kind, r.message])).toEqual([
    ["error", "全局异常"],
    ["rejection", "未处理的拒绝"],
  ]);
});

test("导出诊断包 → 进行中可见且可继续操作，失败显示原因，重试成功显示保存位置", async () => {
  let fail: (reason: unknown) => void = () => {};
  const exportBundle = vi
    .fn()
    .mockImplementationOnce(() => new Promise((_, reject) => (fail = reject)))
    .mockResolvedValueOnce("D:\\support\\diagnostics.zip");
  backend({ diagnostics_export: exportBundle });
  window.history.replaceState(null, "", "#/about");
  const user = userEvent.setup();
  render(<App />);
  await user.click(await screen.findByRole("button", { name: "导出诊断包" }));
  expect(screen.getByRole("button", { name: "正在导出…" })).toBeDisabled();
  expect(screen.getByText(/正在生成诊断包/)).toBeVisible();
  expect(screen.getByRole("button", { name: "打开当前日志" })).toBeEnabled();
  expect(screen.getByRole("button", { name: "检查更新" })).toBeEnabled();

  fail(new Error("目标磁盘空间不足"));
  expect(await screen.findByText("目标磁盘空间不足")).toBeVisible();
  const button = screen.getByRole("button", { name: "导出诊断包" });
  expect(button).toBeEnabled();

  await user.click(button);
  expect(await screen.findByText("D:\\support\\diagnostics.zip")).toBeVisible();
  expect(screen.queryByText("目标磁盘空间不足")).toBeNull();
  expect(exportBundle).toHaveBeenCalledTimes(2);
});

test("浏览器预览 → 不调用桌面命令", async () => {
  vi.resetModules();
  vi.stubGlobal("isTauri", false);
  try {
    const preview: Reporter = await import("../src/app/errors");
    const reported = backend();
    preview.reportError("error", new Error("预览中的错误"));
    preview.installErrorReporting();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(reported).toHaveLength(0);
  } finally {
    vi.stubGlobal("isTauri", true);
  }
});
