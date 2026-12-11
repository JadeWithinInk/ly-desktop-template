import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import "@testing-library/jest-dom/vitest";
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import type { ComponentType } from "react";
import type { Command, Update, UpdateChannel } from "../src/desktop";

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
  window.history.replaceState(null, "", "#/about");
  mockWindows("main");
});
afterEach(() => {
  cleanup();
  clearMocks();
});

type Handler = (args: Record<string, unknown>) => unknown;

function backend(
  channel: UpdateChannel,
  check: (channel: UpdateChannel) => Update,
  override: Partial<Record<Command, Handler>> = {},
) {
  const calls: { command: string; args: Record<string, unknown> }[] = [];
  let current = channel;
  mockIPC((command, payload) => {
    const args = (payload ?? {}) as Record<string, unknown>;
    calls.push({ command, args });
    const handler = override[command as Command];
    if (handler) return handler(args);
    switch (command as Command) {
      case "get_settings":
        return { theme: "system", updateChannel: current };
      case "set_update_channel":
        current = args.channel as UpdateChannel;
        return { theme: "system", updateChannel: current };
      case "update_check":
        return check(current);
      case "update_progress":
        return { revision: 0, phase: "idle" };
      case "projects_list":
        return { projects: [], activeId: null, revision: 0 };
      case "license_status":
        return { state: "unconfigured", message: "", configured: false };
      case "app_info":
        return { name: "测试应用", version: "1.3.0" };
      default:
        return null;
    }
  });
  return calls;
}

const both: UpdateChannel[] = ["stable", "beta"];

test("切换到测试版 → 保存设置并按测试通道重新检查，显示测试版", async () => {
  const calls = backend("stable", (channel) =>
    channel === "beta"
      ? {
          status: "available",
          version: "1.4.0-beta.1",
          channel,
          channels: both,
        }
      : { status: "current", channel, channels: both },
  );
  const user = userEvent.setup();
  render(<App />);
  expect(await screen.findByText("当前已是最新版本")).toBeVisible();
  expect(screen.getByText(/只接收正式版/)).toBeVisible();

  await user.click(screen.getByRole("button", { name: "测试版" }));
  expect(await screen.findByText("发现新版本 1.4.0-beta.1")).toBeVisible();
  expect(screen.getByText(/提前接收测试版/)).toBeVisible();
  expect(calls.filter((c) => c.command === "set_update_channel")).toEqual([
    { command: "set_update_channel", args: { channel: "beta" } },
  ]);
  expect(calls.filter((c) => c.command === "update_check")).toHaveLength(2);
});

test("从测试版切回正式版 → 当前测试版更新时不提供降级", async () => {
  backend("beta", (channel) => ({
    status: "current",
    channel,
    channels: both,
  }));
  const user = userEvent.setup();
  render(<App />);
  await screen.findByText(/提前接收测试版/);
  await user.click(screen.getByRole("button", { name: "正式版" }));
  expect(await screen.findByText(/从测试版切回时不会降级/)).toBeVisible();
  expect(screen.getByText("当前已是最新版本")).toBeVisible();
  expect(screen.queryByRole("button", { name: "安装更新" })).toBeNull();
  expect(screen.queryByRole("button", { name: "回退到此版本" })).toBeNull();
});

test("只配置正式通道时不显示通道切换", async () => {
  backend("stable", (channel) => ({
    status: "current",
    channel,
    channels: ["stable"],
  }));
  render(<App />);
  await screen.findByText("当前已是最新版本");
  expect(screen.queryByRole("button", { name: "测试版" })).toBeNull();
  expect(screen.queryByText(/只接收正式版/)).toBeNull();
});

test("设置为测试版但产品未提供测试通道 → 说明按正式版检查", async () => {
  backend("beta", () => ({
    status: "current",
    channel: "stable",
    channels: ["stable"],
  }));
  render(<App />);
  expect(
    await screen.findByText("此应用未提供测试通道，按正式版检查更新。"),
  ).toBeVisible();
  expect(screen.queryByRole("button", { name: "测试版" })).toBeNull();
});

test("清单撤回当前版本 → 提示回退并按回退文案确认安装", async () => {
  const install = vi.fn(() => new Promise(() => {}));
  backend(
    "stable",
    (channel) => ({
      status: "available",
      version: "1.2.0",
      rollback: true,
      notes: "修复项目导入",
      channel,
      channels: both,
    }),
    { update_install: install },
  );
  const user = userEvent.setup();
  render(<App />);
  expect(
    await screen.findByText("当前版本已被发布方撤回，建议回退到 1.2.0"),
  ).toBeVisible();
  await user.click(screen.getByRole("button", { name: "回退到此版本" }));
  const dialog = within(await screen.findByRole("dialog"));
  expect(dialog.getByText("回退到 1.2.0？")).toBeVisible();
  expect(dialog.getByText(/发布方已撤回当前版本/)).toBeVisible();
  await user.click(dialog.getByRole("button", { name: "下载并安装" }));
  expect(install).toHaveBeenCalledWith({ expectedVersion: "1.2.0" });
});
