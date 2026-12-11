import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";
import "@testing-library/jest-dom/vitest";
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import type { ComponentType } from "react";
import type { Command, RecoveryNotice } from "../src/desktop";

let App: ComponentType;
let installHeartbeat: () => void;
beforeAll(async () => {
  vi.stubGlobal("isTauri", true);
  vi.stubGlobal("matchMedia", () => ({
    matches: false,
    addEventListener() {},
    removeEventListener() {},
  }));
  App = (await import("../src/app/App")).default;
  installHeartbeat = (await import("../src/app/recovery")).installHeartbeat;
});
beforeEach(() => {
  window.history.replaceState(null, "", "#/projects");
  mockWindows("main");
});
afterEach(() => {
  cleanup();
  clearMocks();
  vi.useRealTimers();
});

function backend(notice: RecoveryNotice | null) {
  const calls: { command: string; args: unknown }[] = [];
  let pending = notice;
  mockIPC(
    (command, payload) => {
      calls.push({ command, args: payload });
      switch (command as Command) {
        case "webview_recovery_take": {
          const taken = pending;
          pending = null;
          return taken;
        }
        case "license_status":
          return { state: "unconfigured", message: "", configured: false };
        case "get_settings":
          return { theme: "system" };
        case "projects_list":
          return { projects: [], activeId: null };
        case "projects_take_imported":
          return [];
        case "update_check":
          return { status: "current" };
        case "tasks_list":
          return { tasks: [], revision: 0 };
        default:
          return null;
      }
    },
    { shouldMockEvents: true },
  );
  return (command: Command) =>
    calls.filter((c) => c.command === command).map((c) => c.args);
}

test("崩溃后重新加载的页面提示一次已恢复", async () => {
  const called = backend({ reason: "crashed", lostUnsaved: false });
  render(<App />);
  expect(await screen.findByText("界面意外重启，已恢复。")).toBeVisible();
  expect(called("webview_recovery_take")).toHaveLength(1);
});

test("崩溃前有未保存的修改时，提示中说明修改已丢失", async () => {
  backend({ reason: "unresponsive", lostUnsaved: true });
  render(<App />);
  expect(
    await screen.findByText(
      "界面无响应，已重新加载。重新加载前未保存的修改已丢失。",
    ),
  ).toBeVisible();
});

test("正常启动没有恢复提示", async () => {
  const called = backend(null);
  render(<App />);
  expect(await screen.findByRole("button", { name: "新建项目" })).toBeVisible();
  expect(called("webview_recovery_take")).toHaveLength(1);
  expect(screen.queryByText(/界面意外重启|界面无响应/)).toBeNull();
});

test("心跳定期上报页面是否可见", async () => {
  vi.useFakeTimers();
  const called = backend(null);
  installHeartbeat();
  expect(called("webview_heartbeat")).toEqual([{ visible: true }]);
  await vi.advanceTimersByTimeAsync(5_000);
  expect(called("webview_heartbeat")).toHaveLength(2);
  Object.defineProperty(document, "visibilityState", {
    configurable: true,
    get: () => "hidden",
  });
  document.dispatchEvent(new Event("visibilitychange"));
  expect(called("webview_heartbeat").at(-1)).toEqual({ visible: false });
  delete (document as { visibilityState?: unknown }).visibilityState;
});
