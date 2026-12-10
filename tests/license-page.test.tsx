import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { act, cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import "@testing-library/jest-dom/vitest";
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import type { ComponentType } from "react";
import type { Command, License } from "../src/desktop";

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
  window.history.replaceState(null, "", "#/license");
  mockWindows("main");
});
afterEach(() => {
  cleanup();
  clearMocks();
});

const license = (overrides: Partial<License> = {}): License => ({
  state: "valid",
  message: "授权有效，可离线使用",
  configured: true,
  expiresAt: "2099-01-01T00:00:00Z",
  warningAt: "2098-12-25T00:00:00Z",
  licenseId: "LIC-001",
  ...overrides,
});
const unactivated = license({
  state: "unactivated",
  message: "尚未激活，请输入授权编号和激活秘密",
  expiresAt: null,
  warningAt: null,
  licenseId: null,
});

type Handlers = Record<Command, (args: Record<string, unknown>) => unknown>;

function backend(status: () => License, override: Partial<Handlers> = {}) {
  mockIPC(
    (command, payload) => {
      const handler = override[command as Command];
      if (handler) return handler(payload as Record<string, unknown>);
      switch (command as Command) {
        case "license_status":
          return status();
        case "get_settings":
          return { theme: "system" };
        case "projects_list":
          return { projects: [], activeId: null, revision: 1 };
        case "update_check":
          return { status: "current" };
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

function pending<T>() {
  let resolve: (value: T) => void = () => {};
  const promise = new Promise<T>((ok) => (resolve = ok));
  return { promise, resolve };
}

const nav = () => within(screen.getByRole("navigation", { name: "应用导航" }));

test.each([
  {
    status: license({
      state: "unconfigured",
      message: "授权配置缺少公钥",
      configured: false,
      expiresAt: null,
      warningAt: null,
      licenseId: null,
    }),
    badge: "待配置",
    sync: false,
    activate: false,
  },
  { status: unactivated, badge: "未激活", sync: false, activate: true },
  { status: license(), badge: "有效", sync: true, activate: false },
  {
    status: license({
      state: "expiring",
      message: "授权将在七天内到期，请续约并联网更新授权",
    }),
    badge: "即将到期",
    sync: true,
    activate: false,
  },
  {
    status: license({
      state: "expired",
      message: "授权已到期，请联系管理员续期并更新授权",
    }),
    badge: "已到期",
    sync: true,
    activate: false,
  },
  {
    status: license({
      state: "invalid",
      message: "设备指纹与激活设备不一致",
      expiresAt: null,
      warningAt: null,
    }),
    badge: "证书无效",
    sync: true,
    activate: true,
  },
  {
    status: license({
      state: "recovery",
      message: "已激活的本机缺少已接受的离线证书；请联系管理员恢复授权",
      expiresAt: null,
      warningAt: null,
      licenseId: null,
    }),
    badge: "需要处理",
    sync: false,
    activate: true,
  },
])(
  "授权状态为 $status.state → 显示“$badge”与原因，只提供该状态可用的操作",
  async ({ status, badge, sync, activate }) => {
    backend(() => status);
    render(<App />);
    expect(await screen.findByText(badge)).toBeVisible();
    expect(screen.getByText(status.message)).toBeVisible();
    if (status.licenseId) expect(screen.getByText("LIC-001")).toBeVisible();
    expect(!!screen.queryByText("到期时间")).toBe(!!status.expiresAt);
    expect(!!screen.queryByRole("button", { name: "更新授权" })).toBe(sync);
    expect(!!screen.queryByRole("button", { name: "激活授权" })).toBe(activate);
    expect(!!screen.queryByLabelText(/激活凭据/)).toBe(activate);
  },
);

test("激活授权 → 去除首尾空白后提交，进行中不能重复提交，成功后页面与顶部授权提示同时刷新", async () => {
  let current = unactivated;
  const activated = pending<License>();
  const activate = vi.fn(() => activated.promise);
  backend(() => current, { license_activate: activate });
  window.history.replaceState(null, "", "#/projects");
  const user = userEvent.setup();
  render(<App />);
  expect(await screen.findByText(unactivated.message)).toBeVisible();

  await user.click(screen.getByRole("link", { name: "查看授权" }));
  expect(await screen.findByText("未激活")).toBeVisible();
  expect(screen.queryByRole("link", { name: "查看授权" })).toBeNull();
  const submit = screen.getByRole("button", { name: "激活授权" });
  expect(submit).toBeDisabled();
  await user.type(screen.getByLabelText(/授权编号/), "  LIC-001 ");
  expect(submit).toBeDisabled();
  const secret = screen.getByLabelText(/激活凭据/);
  await user.type(secret, " s3cret ");
  await user.click(submit);
  expect(activate).toHaveBeenCalledWith({
    licenseId: "LIC-001",
    activationSecret: "s3cret",
  });
  expect(submit).toBeDisabled();
  await user.type(secret, "{Enter}");
  expect(activate).toHaveBeenCalledOnce();

  current = license();
  await act(async () => activated.resolve(current));
  expect(await screen.findByText("有效")).toBeVisible();
  expect(screen.getByText("授权有效，可离线使用")).toBeVisible();
  expect(screen.getByText("LIC-001")).toBeVisible();
  expect(screen.queryByLabelText(/激活凭据/)).toBeNull();
  expect(screen.getByRole("button", { name: "更新授权" })).toBeEnabled();

  await user.click(nav().getByRole("link", { name: "项目" }));
  expect(
    await screen.findByRole("heading", { name: "项目", level: 1 }),
  ).toBeVisible();
  expect(screen.queryByText(unactivated.message)).toBeNull();
  expect(screen.queryByRole("link", { name: "查看授权" })).toBeNull();
});

test("激活失败 → 显示原因并保留未激活状态与输入，可直接再次激活", async () => {
  const activate = vi
    .fn()
    .mockRejectedValueOnce(new Error("激活秘密不正确"))
    .mockResolvedValueOnce(license());
  backend(() => unactivated, { license_activate: activate });
  const user = userEvent.setup();
  render(<App />);
  await user.type(await screen.findByLabelText(/授权编号/), "LIC-001");
  await user.type(screen.getByLabelText(/激活凭据/), "wrong");
  await user.click(screen.getByRole("button", { name: "激活授权" }));

  expect(await screen.findByText("激活秘密不正确")).toBeVisible();
  expect(screen.getByText("未激活")).toBeVisible();
  expect(screen.getByText(unactivated.message)).toBeVisible();
  expect(screen.getByLabelText(/授权编号/)).toHaveValue("LIC-001");
  expect(screen.getByLabelText(/激活凭据/)).toHaveValue("wrong");
  expect(screen.queryByRole("button", { name: "重试" })).toBeNull();

  await user.click(screen.getByRole("button", { name: "激活授权" }));
  expect(await screen.findByText("有效")).toBeVisible();
  expect(screen.queryByText("激活秘密不正确")).toBeNull();
  expect(activate).toHaveBeenCalledTimes(2);
});

test("更新授权失败后重试 → 期间按钮禁用，失败保留原状态，成功后顶部到期提示消失", async () => {
  const expiring = license({
    state: "expiring",
    message: "授权将在七天内到期，请续约并联网更新授权",
  });
  const synced = pending<License>();
  const sync = vi
    .fn()
    .mockRejectedValueOnce(new Error("无法连接授权服务器"))
    .mockImplementationOnce(() => synced.promise);
  backend(() => expiring, { license_sync: sync });
  window.history.replaceState(null, "", "#/projects");
  const user = userEvent.setup();
  render(<App />);
  expect(await screen.findByText(expiring.message)).toBeVisible();
  await user.click(screen.getByRole("link", { name: "查看授权" }));

  const update = await screen.findByRole("button", { name: "更新授权" });
  await user.click(update);
  expect(await screen.findByText("无法连接授权服务器")).toBeVisible();
  expect(screen.getByText("即将到期")).toBeVisible();
  expect(screen.queryByRole("button", { name: "重试" })).toBeNull();

  await user.click(update);
  expect(update).toBeDisabled();
  expect(screen.queryByText("无法连接授权服务器")).toBeNull();
  await act(async () => synced.resolve(license()));
  expect(await screen.findByText("有效")).toBeVisible();
  expect(update).toBeEnabled();
  expect(sync).toHaveBeenCalledTimes(2);

  await user.click(nav().getByRole("link", { name: "项目" }));
  expect(
    await screen.findByRole("heading", { name: "项目", level: 1 }),
  ).toBeVisible();
  expect(screen.queryByText(expiring.message)).toBeNull();
});

test("读取授权状态失败 → 顶部提示原因，授权页点击重试后显示读取到的状态", async () => {
  const status = vi
    .fn()
    .mockRejectedValueOnce(new Error("授权服务未初始化"))
    .mockReturnValue(unactivated);
  backend(status);
  window.history.replaceState(null, "", "#/projects");
  const user = userEvent.setup();
  render(<App />);
  expect(
    await screen.findByText("无法读取授权状态：授权服务未初始化"),
  ).toBeVisible();

  await user.click(screen.getByRole("link", { name: "查看授权" }));
  expect(await screen.findByText("授权服务未初始化")).toBeVisible();
  expect(screen.getByText("未读取")).toBeVisible();
  await user.click(screen.getByRole("button", { name: "重试" }));
  expect(await screen.findByText("未激活")).toBeVisible();
  expect(screen.queryByText("授权服务未初始化")).toBeNull();
  expect(screen.getByRole("button", { name: "激活授权" })).toBeDisabled();
});
