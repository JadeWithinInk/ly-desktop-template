import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import "@testing-library/jest-dom/vitest";
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import type { ComponentType } from "react";
import type { Command, TrayAutostart } from "../src/desktop";

let App: ComponentType;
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
  window.history.replaceState(null, "", "#/settings");
  mockWindows("main");
});
afterEach(() => {
  cleanup();
  clearMocks();
});

const off: TrayAutostart = {
  tray: true,
  autostart: true,
  closeToTray: false,
  launchAtLogin: false,
  startHidden: false,
  notice: null,
};

type Handler = (args: Record<string, unknown>) => unknown;

function backend(
  initial: TrayAutostart,
  override: Partial<Record<Command, Handler>> = {},
) {
  let current = initial;
  const set = vi.fn((args: Record<string, unknown>) => {
    current = {
      ...current,
      closeToTray: current.tray && (args.closeToTray as boolean),
      launchAtLogin: current.autostart && (args.launchAtLogin as boolean),
      startHidden: args.startHidden as boolean,
      notice: null,
    };
    return current;
  });
  mockIPC((command, payload) => {
    const args = (payload ?? {}) as Record<string, unknown>;
    const handler = override[command as Command];
    if (handler) return handler(args);
    switch (command as Command) {
      case "tray_autostart_status":
        return current;
      case "tray_autostart_set":
        return set(args);
      case "get_settings":
        return { theme: "system" };
      case "module_settings_get":
        return { value: { pageSize: 50 }, problem: null };
      case "projects_list":
        return { projects: [], activeId: null, revision: 0 };
      case "projects_take_imported":
        return [];
      case "license_status":
        return { state: "unconfigured", message: "", configured: false };
      case "update_check":
        return { status: "current" };
      case "app_info":
        return { name: "测试应用", version: "1.0.0" };
      default:
        return null;
    }
  });
  return set;
}

test("开启关闭时最小化到托盘 → 保存全部开关，其余保持不变", async () => {
  const set = backend(off);
  const user = userEvent.setup();
  render(<App />);
  const close = await screen.findByRole("checkbox", {
    name: "关闭窗口时最小化到托盘",
  });
  expect(close).not.toBeChecked();
  await user.click(close);
  await waitFor(() => expect(close).toBeChecked());
  expect(set).toHaveBeenCalledWith({
    closeToTray: true,
    launchAtLogin: false,
    startHidden: false,
  });
});

test("启动时最小化到托盘只在开启自动启动后可用", async () => {
  const set = backend(off);
  const user = userEvent.setup();
  render(<App />);
  const hidden = await screen.findByRole("checkbox", {
    name: "启动时最小化到托盘",
  });
  expect(hidden).toBeDisabled();
  await user.click(
    screen.getByRole("checkbox", { name: "登录 Windows 时自动启动" }),
  );
  await waitFor(() => expect(hidden).toBeEnabled());
  await user.click(hidden);
  await waitFor(() => expect(hidden).toBeChecked());
  expect(set).toHaveBeenLastCalledWith({
    closeToTray: false,
    launchAtLogin: true,
    startHidden: true,
  });
});

test("系统中已禁用自启动 → 提示以实际状态为准，修改设置后提示消失", async () => {
  backend({ ...off, notice: "disabledBySystem" });
  const user = userEvent.setup();
  render(<App />);
  const notice = await screen.findByText(/在任务管理器或系统设置/);
  expect(notice).toBeVisible();
  expect(
    screen.getByRole("checkbox", { name: "登录 Windows 时自动启动" }),
  ).not.toBeChecked();
  await user.click(
    screen.getByRole("checkbox", { name: "登录 Windows 时自动启动" }),
  );
  await waitFor(() =>
    expect(screen.queryByText(/在任务管理器或系统设置/)).toBeNull(),
  );
});

test("写入自启动失败 → 显示原因，开关保持原状态", async () => {
  backend(off, {
    tray_autostart_set: () => {
      throw { key: "tray.setFailed", params: { error: "拒绝访问。" } };
    },
  });
  const user = userEvent.setup();
  render(<App />);
  const login = await screen.findByRole("checkbox", {
    name: "登录 Windows 时自动启动",
  });
  await user.click(login);
  expect(
    await screen.findByText("无法修改开机自启动：拒绝访问。"),
  ).toBeVisible();
  expect(login).not.toBeChecked();
});

test("只开启托盘时不显示开机启动相关开关", async () => {
  backend({ ...off, autostart: false });
  render(<App />);
  expect(
    await screen.findByRole("checkbox", { name: "关闭窗口时最小化到托盘" }),
  ).toBeVisible();
  expect(
    screen.queryByRole("checkbox", { name: "登录 Windows 时自动启动" }),
  ).toBeNull();
  expect(
    screen.queryByRole("checkbox", { name: "启动时最小化到托盘" }),
  ).toBeNull();
});

test("产品未开启托盘与自启动时不显示这张卡片", async () => {
  backend({ ...off, tray: false, autostart: false });
  render(<App />);
  expect(
    await screen.findByRole("heading", { level: 1, name: "设置" }),
  ).toBeVisible();
  await screen.findByText("本机 MCP");
  expect(screen.queryByText("后台运行与开机启动")).toBeNull();
});

test("英文界面 → 卡片、对账提示与 Rust 返回的错误都按英文显示", async () => {
  backend(
    { ...off, notice: "removedElsewhere" },
    {
      get_settings: () => ({
        theme: "system",
        language: "en-US",
        updateChannel: "stable",
      }),
      tray_autostart_set: () => {
        throw { key: "tray.setFailed", params: { error: "Access is denied." } };
      },
    },
  );
  const user = userEvent.setup();
  render(<App />);
  expect(
    await screen.findByText("Background and startup", {}, { timeout: 3000 }),
  ).toBeVisible();
  expect(
    screen.getByText("The startup entry was removed outside the app.", {
      exact: false,
    }),
  ).toBeVisible();
  await user.click(
    screen.getByRole("checkbox", {
      name: "Start automatically when I sign in to Windows",
    }),
  );
  expect(
    await screen.findByText(
      "Couldn’t change start at sign-in: Access is denied.",
    ),
  ).toBeVisible();
});
