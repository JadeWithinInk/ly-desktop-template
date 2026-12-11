import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import {
  cleanup,
  fireEvent,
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
import type { Command, Project } from "../src/desktop";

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
  window.history.replaceState(null, "", "#/projects");
  mockWindows("main");
});
afterEach(() => {
  cleanup();
  clearMocks();
});

function backend(
  override: Partial<
    Record<
      Command | `plugin:${string}`,
      (args: Record<string, unknown>) => unknown
    >
  > = {},
) {
  const records: Project[] = [];
  mockIPC(
    (command, payload) => {
      const handler = override[command as Command];
      if (handler) return handler(payload as Record<string, unknown>);
      switch (command as Command) {
        case "license_status":
          return {
            state: "expired",
            message: "授权已到期",
            configured: true,
            expiresAt: "2020-01-01T00:00:00Z",
          };
        case "get_settings":
          return { theme: "system" };
        case "module_settings_get":
          return { value: { pageSize: 50 }, problem: null };
        case "project_settings_get":
          return {
            projectId: "a",
            value: { reportTitle: "示例报告" },
            problem: null,
          };
        case "projects_list":
          return { projects: records, activeId: null };
        case "projects_create": {
          const p = payload as { name: string; description: string };
          records.push({ id: "first", ...p });
          return { projects: records, activeId: "first" };
        }
        case "projects_take_imported":
          return [];
        case "update_check":
          return { status: "current" };
        case "app_info":
          return { name: "测试应用", version: "1.0.0" };
        default:
          return null;
      }
    },
    { shouldMockEvents: true },
  );
}

test("授权已过期 → 用户仍可创建并看到当前项目", async () => {
  backend();
  const user = userEvent.setup();
  render(<App />);
  expect(await screen.findByText("授权已到期")).toBeVisible();
  await user.click(screen.getByRole("button", { name: "新建项目" }));
  const dialog = within(await screen.findByRole("dialog"));
  await user.type(dialog.getByLabelText(/项目名称/), "首件检验");
  await user.click(dialog.getByRole("button", { name: "新建项目" }));
  const row = within(await screen.findByRole("listitem"));
  expect(row.getByText("首件检验")).toBeVisible();
  expect(row.getByText("当前项目")).toBeVisible();
});

test("用户暂缓已发现的更新 → 仍在当前工作页且不开始安装", async () => {
  let installed = false;
  backend({
    update_check: () => ({ status: "available", version: "2.0.0" }),
    update_install: () => {
      installed = true;
    },
  });
  const user = userEvent.setup();
  render(<App />);
  const banner = await screen.findByText("发现新版本 2.0.0");
  const alert = banner.closest("[role='status'],[role='alert'],.qs-alert")!;
  const dismiss = within(alert as HTMLElement).getByRole("button", {
    name: /关闭/,
  });
  await user.click(dismiss);
  expect(screen.queryByText("发现新版本 2.0.0")).toBeNull();
  expect(screen.getByRole("heading", { name: "项目" })).toBeVisible();
  expect(installed).toBe(false);
});

test("切换目标项目打开失败 → 当前项目与错误原因同时可见", async () => {
  backend({
    projects_list: () => ({
      projects: [
        { id: "a", name: "项目 A", description: "" },
        { id: "b", name: "项目 B", description: "" },
      ],
      activeId: "a",
    }),
    projects_switch: () => {
      throw new Error("项目目录不可用");
    },
  });
  const user = userEvent.setup();
  render(<App />);
  const target = within(
    (await within(screen.getByRole("main")).findByText("项目 B")).closest(
      "li",
    )!,
  );
  await user.click(target.getByRole("button", { name: "切换" }));
  expect(await screen.findByText("项目目录不可用")).toBeVisible();
  const active = within(screen.getByRole("main"))
    .getByText("项目 A")
    .closest("li")!;
  expect(within(active).getByText("当前项目")).toBeVisible();
});

test("保存示例备注 → 写入读取时所属的项目，切换后显示另一项目的备注", async () => {
  let activeId = "a";
  let revision = 1;
  const notes: Record<string, { text: string; savedHereAt: string | null }> = {
    a: { text: "A 的备注", savedHereAt: null },
    b: { text: "B 的备注", savedHereAt: null },
  };
  const snapshot = () => ({
    projects: [
      { id: "a", name: "项目 A", description: "" },
      { id: "b", name: "项目 B", description: "" },
    ],
    activeId,
    revision,
  });
  const write = vi.fn(({ projectId, text }) => {
    notes[projectId] = { text, savedHereAt: "2026-01-02T03:04:05+08:00" };
    return { projectId, ...notes[projectId] };
  });
  backend({
    projects_list: snapshot,
    projects_switch: ({ id }) => {
      activeId = id as string;
      revision++;
      return snapshot();
    },
    example_note_read: () => ({ projectId: activeId, ...notes[activeId] }),
    example_note_write: write,
  });
  window.history.replaceState(null, "", "#/workspace");
  const user = userEvent.setup();
  render(<App />);
  const field = await screen.findByDisplayValue("A 的备注");
  expect(screen.getByText("尚未在本机保存")).toBeVisible();
  expect(screen.getByRole("button", { name: "保存备注" })).toBeDisabled();
  await user.clear(field);
  await user.type(field, "首件已复检");
  await user.click(screen.getByRole("button", { name: "保存备注" }));
  expect(await screen.findByText(/本机上次保存/)).toBeVisible();
  expect(write).toHaveBeenCalledWith({ projectId: "a", text: "首件已复检" });

  const nav = within(screen.getByRole("navigation", { name: "应用导航" }));
  await user.click(nav.getByRole("link", { name: "项目" }));
  const target = within(
    (await within(screen.getByRole("main")).findByText("项目 B")).closest(
      "li",
    )!,
  );
  await user.click(target.getByRole("button", { name: "切换" }));
  await user.click(nav.getByRole("link", { name: "工作台" }));
  expect(await screen.findByDisplayValue("B 的备注")).toBeVisible();
  expect(screen.getByText("尚未在本机保存")).toBeVisible();
  expect(notes.a.text).toBe("首件已复检");
});

test("后端通知当前项目变化 → 界面随之更新，且不被较早的命令结果覆盖", async () => {
  const records = [
    { id: "a", name: "项目 A", description: "" },
    { id: "b", name: "项目 B", description: "" },
  ];
  let finishRename: (value: unknown) => void = () => {};
  backend({
    projects_list: () => ({ projects: records, activeId: "a", revision: 1 }),
    projects_rename: () => new Promise((resolve) => (finishRename = resolve)),
  });
  const user = userEvent.setup();
  render(<App />);
  const main = within(screen.getByRole("main"));
  const row = (name: string) =>
    within(main.getByText(name).closest("li") as HTMLElement);
  await main.findByText("项目 A");
  expect(row("项目 A").getByText("当前项目")).toBeVisible();

  await user.click(row("项目 A").getByRole("button", { name: "编辑项目 A" }));
  const dialog = within(await screen.findByRole("dialog"));
  await user.click(dialog.getByRole("button", { name: "编辑项目" }));

  await emit("projects:changed", {
    projects: [records[0], { ...records[1], name: "项目 B2" }],
    activeId: "b",
    revision: 3,
  });
  expect(await main.findByText("项目 B2")).toBeVisible();
  expect(row("项目 B2").getByText("当前项目")).toBeVisible();
  expect(row("项目 A").queryByText("当前项目")).toBeNull();

  finishRename({ projects: records, activeId: "a", revision: 2 });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(row("项目 B2").getByText("当前项目")).toBeVisible();
  expect(main.queryByText("项目 B")).toBeNull();

  await emit("projects:changed", {
    projects: records,
    activeId: null,
    revision: 4,
  });
  await main.findByText("项目 B");
  expect(main.queryByText("当前项目")).toBeNull();
});

test("再次检查更新失败 → 撤下旧版本安装入口，重试成功后显示新版本", async () => {
  const check = vi
    .fn()
    .mockResolvedValueOnce({ status: "available", version: "2.0.0" })
    .mockRejectedValueOnce(new Error("更新服务不可达"))
    .mockResolvedValueOnce({ status: "available", version: "2.1.0" });
  backend({ update_check: check });
  window.history.replaceState(null, "", "#/about");
  const user = userEvent.setup();
  render(<App />);
  await screen.findByText("发现新版本 2.0.0");
  await user.click(screen.getByRole("button", { name: "检查更新" }));
  expect(await screen.findByText("更新服务不可达")).toBeVisible();
  expect(screen.queryByRole("button", { name: "安装更新" })).toBeNull();
  expect(screen.queryByText("发现新版本 2.0.0")).toBeNull();
  await user.click(screen.getByRole("button", { name: "检查更新" }));
  expect(await screen.findByText("发现新版本 2.1.0")).toBeVisible();
  expect(screen.getByRole("button", { name: "安装更新" })).toBeEnabled();
});

test("确认安装后显示下载进度与安装状态，期间不能重复安装或重新检查，离开再回来仍可见", async () => {
  let latest: unknown = { revision: 0, phase: "idle" };
  const publish = async (progress: Record<string, unknown>) => {
    latest = progress;
    await emit("updates:progress", progress);
  };
  const install = vi.fn(() => new Promise(() => {}));
  backend({
    update_check: () => ({ status: "available", version: "2.0.0" }),
    update_install: install,
    update_progress: () => latest,
  });
  window.history.replaceState(null, "", "#/about");
  const user = userEvent.setup();
  render(<App />);
  await screen.findByText("发现新版本 2.0.0");
  await user.click(screen.getByRole("button", { name: "安装更新" }));
  const dialog = within(await screen.findByRole("dialog"));
  await user.click(dialog.getByRole("button", { name: "下载并安装" }));
  expect(install).toHaveBeenCalledWith({ expectedVersion: "2.0.0" });
  expect(screen.getByRole("button", { name: "正在更新…" })).toBeDisabled();
  expect(screen.getByRole("button", { name: "检查更新" })).toBeDisabled();

  await publish({
    revision: 1,
    phase: "downloading",
    version: "2.0.0",
    downloaded: 3 * 1048576,
    total: null,
  });
  expect(
    await screen.findByText("正在下载 2.0.0：已下载 3.0 MB"),
  ).toBeVisible();
  await publish({
    revision: 2,
    phase: "downloading",
    version: "2.0.0",
    downloaded: 5 * 1048576,
    total: 20 * 1048576,
  });
  expect(
    await screen.findByText("正在下载 2.0.0：25%（5.0 MB / 20.0 MB）"),
  ).toBeVisible();
  expect(
    screen.getByRole("progressbar", { name: "更新下载进度" }),
  ).toHaveAttribute("aria-valuenow", String(5 * 1048576));

  const nav = within(screen.getByRole("navigation", { name: "应用导航" }));
  await user.click(nav.getByRole("link", { name: "项目" }));
  await user.click(nav.getByRole("link", { name: "关于" }));
  expect(
    await screen.findByText("正在下载 2.0.0：25%（5.0 MB / 20.0 MB）"),
  ).toBeVisible();
  expect(screen.getByRole("button", { name: "正在更新…" })).toBeDisabled();
  expect(screen.getByRole("button", { name: "检查更新" })).toBeDisabled();

  await publish({ revision: 3, phase: "installing", version: "2.0.0" });
  expect(await screen.findByText(/正在校验更新包签名/)).toBeVisible();
  expect(screen.queryByText(/正在下载/)).toBeNull();
  expect(install).toHaveBeenCalledOnce();
});

test("更新安装失败 → 显示原因并保留当前版本，重试时再次安装且不能重复点击", async () => {
  const install = vi
    .fn()
    .mockImplementationOnce(async () => {
      await emit("updates:progress", {
        revision: 1,
        phase: "downloading",
        version: "2.0.0",
        downloaded: 0,
        total: 100,
      });
      const error = {
        key: "updates.installFailed",
        params: { error: "签名无效" },
      };
      await emit("updates:progress", {
        revision: 2,
        phase: "failed",
        version: "2.0.0",
        error,
      });
      throw error;
    })
    .mockImplementationOnce(() => new Promise(() => {}));
  backend({
    get_settings: () => ({ theme: "system", language: "zh-CN" }),
    update_check: () => ({ status: "available", version: "2.0.0" }),
    update_install: install,
  });
  window.history.replaceState(null, "", "#/about");
  const user = userEvent.setup();
  render(<App />);
  await user.click(await screen.findByRole("button", { name: "安装更新" }));
  const dialog = within(await screen.findByRole("dialog"));
  await user.click(dialog.getByRole("button", { name: "下载并安装" }));
  expect(
    await screen.findByText(
      "2.0.0 未安装，继续使用当前版本。安装更新失败：签名无效",
    ),
  ).toBeVisible();
  expect(screen.queryByText("安装更新失败：签名无效")).toBeNull();
  expect(screen.getByText("发现新版本 2.0.0")).toBeVisible();
  expect(screen.getByRole("button", { name: "检查更新" })).toBeEnabled();

  await user.click(screen.getByRole("button", { name: "重试" }));
  expect(install).toHaveBeenCalledTimes(2);
  expect(install).toHaveBeenLastCalledWith({ expectedVersion: "2.0.0" });
  expect(screen.queryByRole("button", { name: "重试" })).toBeNull();
  expect(screen.getByRole("button", { name: "正在更新…" })).toBeDisabled();
});

test("收起侧栏后仍能导航，并切换应用主题", async () => {
  const setTheme = vi.fn(({ theme }) => ({ theme }));
  backend({ set_theme: setTheme });
  window.history.replaceState(null, "", "#/Projects/");
  const user = userEvent.setup();
  const { container } = render(<App />);
  const nav = within(screen.getByRole("navigation", { name: "应用导航" }));
  expect(nav.getByRole("link", { name: "项目" })).toHaveAttribute(
    "aria-current",
    "page",
  );
  expect(nav.getByRole("combobox", { name: "当前项目" })).toBeVisible();

  await user.click(nav.getByRole("button", { name: "收起侧栏" }));
  expect(nav.queryByRole("combobox", { name: "当前项目" })).toBeNull();
  await user.click(nav.getByRole("link", { name: "设置" }));
  await waitFor(() =>
    expect(nav.getByRole("link", { name: "设置" })).toHaveAttribute(
      "aria-current",
      "page",
    ),
  );
  await user.click(await screen.findByRole("button", { name: "浅色" }));
  expect(setTheme).toHaveBeenCalledWith({ theme: "light" });
  expect(container.querySelector("[data-theme]")).toHaveAttribute(
    "data-theme",
    "light",
  );

  await user.click(nav.getByRole("button", { name: "展开侧栏" }));
  expect(nav.getByRole("combobox", { name: "当前项目" })).toBeVisible();
});

test("标题栏窗口按钮与拖动区域分别发送窗口命令", async () => {
  const startDragging = vi.fn();
  const minimize = vi.fn();
  const toggleMaximize = vi.fn();
  const close = vi.fn();
  backend({
    "plugin:window|is_maximized": () => false,
    "plugin:window|start_dragging": startDragging,
    "plugin:window|minimize": minimize,
    "plugin:window|toggle_maximize": toggleMaximize,
    "plugin:window|close": close,
  });
  const user = userEvent.setup();
  render(<App />);
  const title = await screen.findByText("测试应用");

  await user.click(screen.getByRole("button", { name: "最小化" }));
  await user.click(screen.getByRole("button", { name: "最大化" }));
  await user.click(screen.getByRole("button", { name: "关闭窗口" }));
  expect(minimize).toHaveBeenCalledOnce();
  expect(toggleMaximize).toHaveBeenCalledOnce();
  expect(close).toHaveBeenCalledOnce();
  expect(startDragging).not.toHaveBeenCalled();

  fireEvent.mouseDown(title, { button: 0, detail: 1 });
  fireEvent.mouseDown(title, { button: 0, detail: 2 });
  await waitFor(() => {
    expect(startDragging).toHaveBeenCalledOnce();
    expect(toggleMaximize).toHaveBeenCalledTimes(2);
  });
});

test("模块设置恢复默认时说明原因，保存成功后提示消失，保存失败时保留输入并显示原因", async () => {
  const save = vi.fn(({ value }) => {
    const next = value as { pageSize: number };
    if (next.pageSize === 200) throw new Error("无法写入设置文件");
    return { value: next, problem: null };
  });
  backend({
    get_settings: () => ({
      theme: "dark",
      language: "zh-CN",
      problem: "设置文件无法读取，已恢复默认值。",
    }),
    module_settings_get: () => ({
      value: { pageSize: 50 },
      problem: {
        key: "settings.moduleDamaged",
        params: { file: "settings.broken-1.json" },
      },
    }),
    module_settings_set: save,
  });
  window.history.replaceState(null, "", "#/settings");
  const user = userEvent.setup();
  render(<App />);
  expect(
    await screen.findByText("设置文件无法读取，已恢复默认值。"),
  ).toBeVisible();
  const damaged =
    "此模块的设置无法读取，已恢复默认值。原设置文件保留为 settings.broken-1.json";
  expect(await screen.findByText(damaged)).toBeVisible();
  const field = screen.getByLabelText("每页条数");
  expect(field).toHaveValue(50);
  expect(screen.getByRole("button", { name: "保存" })).toBeDisabled();

  await user.clear(field);
  await user.type(field, "80");
  await user.click(screen.getByRole("button", { name: "保存" }));
  await waitFor(() =>
    expect(save).toHaveBeenCalledWith({
      module: "example",
      value: { pageSize: 80 },
    }),
  );
  await waitFor(() => expect(screen.queryByText(damaged)).toBeNull());
  expect(screen.getByRole("button", { name: "保存" })).toBeDisabled();

  await user.clear(field);
  await user.type(field, "500");
  await user.click(screen.getByRole("button", { name: "保存" }));
  expect(await screen.findByText("无法写入设置文件")).toBeVisible();
  expect(save).toHaveBeenLastCalledWith({
    module: "example",
    value: { pageSize: 200 },
  });
  expect(field).toHaveValue(200);
  expect(screen.getByRole("button", { name: "保存" })).toBeEnabled();
});

test("项目设置跟随当前项目：未打开项目时提示，切换后读取新项目，保存写回显示中的项目", async () => {
  const projects = [
    { id: "a", name: "项目 A", description: "" },
    { id: "b", name: "项目 B", description: "" },
  ];
  let activeId: string | null = null;
  const titles: Record<string, string> = { a: "A 的报告", b: "B 的报告" };
  const read = vi.fn(() => {
    if (!activeId) throw new Error("当前没有打开的项目");
    return {
      projectId: activeId,
      value: { reportTitle: titles[activeId] },
      problem: activeId === "a" ? "此模块的设置无法读取，已恢复默认值。" : null,
    };
  });
  const save = vi.fn(({ projectId, value }) => {
    const next = value as { reportTitle: string };
    if (next.reportTitle === "") throw new Error("报告标题须为 1–40 个字符");
    titles[projectId as string] = next.reportTitle;
    return { projectId, value: next, problem: null };
  });
  backend({
    projects_list: () => ({ projects, activeId, revision: 1 }),
    project_settings_get: read,
    project_settings_set: save,
  });
  window.history.replaceState(null, "", "#/settings");
  const user = userEvent.setup();
  render(<App />);
  expect(
    await screen.findByText("尚未打开项目。打开或新建项目后可修改项目设置。"),
  ).toBeVisible();
  expect(read).not.toHaveBeenCalled();

  activeId = "a";
  await emit("projects:changed", { projects, activeId, revision: 2 });
  expect(
    await screen.findByText(
      "保存在当前项目「项目 A」中，随项目复制、导出和导入；切换项目后显示该项目的设置。",
    ),
  ).toBeVisible();
  const field = await screen.findByLabelText("示例报告标题");
  await waitFor(() => expect(field).toHaveValue("A 的报告"));
  expect(
    screen.getByText("此模块的设置无法读取，已恢复默认值。"),
  ).toBeVisible();
  const button = screen.getByRole("button", { name: "保存项目设置" });
  expect(button).toBeDisabled();

  await user.clear(field);
  await user.click(button);
  expect(await screen.findByText("报告标题须为 1–40 个字符")).toBeVisible();
  await user.type(field, "首件报告");
  await user.click(button);
  await waitFor(() =>
    expect(save).toHaveBeenLastCalledWith({
      projectId: "a",
      module: "example-report",
      value: { reportTitle: "首件报告" },
    }),
  );
  await waitFor(() =>
    expect(
      screen.queryByText("此模块的设置无法读取，已恢复默认值。"),
    ).toBeNull(),
  );
  expect(button).toBeDisabled();

  activeId = "b";
  await emit("projects:changed", { projects, activeId, revision: 3 });
  await waitFor(() =>
    expect(screen.getByLabelText("示例报告标题")).toHaveValue("B 的报告"),
  );
  expect(read).toHaveBeenLastCalledWith({ module: "example-report" });
  expect(titles).toEqual({ a: "首件报告", b: "B 的报告" });
});

const projectRows = () =>
  within(screen.getByRole("main"))
    .getAllByRole("listitem")
    .map((row) => within(row).getByRole("strong").textContent);

test("应用运行中收到项目包 → 列表更新并提示，可前往项目页；导入失败显示原因且列表不变", async () => {
  const records: Project[] = [{ id: "a", name: "项目 A", description: "" }];
  let revision = 1;
  let queued: unknown[] = [];
  const snapshot = () => ({
    projects: [...records],
    activeId: "a",
    revision,
  });
  backend({
    projects_list: snapshot,
    projects_take_imported: () => {
      const taken = queued;
      queued = [];
      return taken;
    },
  });
  window.history.replaceState(null, "", "#/settings");
  const user = userEvent.setup();
  render(<App />);
  await screen.findByRole("heading", { name: "设置" });

  const imported = { id: "n", name: "导入的项目", description: "" };
  records.push(imported);
  revision = 2;
  await emit("projects:changed", snapshot());
  queued = [{ status: "imported", file: "备份.lyproj", project: imported }];
  await emit("projects:imported");
  expect(await screen.findByText("已导入项目“导入的项目”")).toBeVisible();
  await user.click(screen.getByRole("button", { name: "查看项目" }));
  expect(screen.getByRole("heading", { name: "项目" })).toBeVisible();
  const main = within(screen.getByRole("main"));
  const row = within(main.getByText("导入的项目").closest("li")!);
  expect(row.queryByText("当前项目")).toBeNull();
  expect(row.getByText("尚未在本机打开")).toBeVisible();
  expect(
    within(main.getByText("项目 A").closest("li")!).getByText("当前项目"),
  ).toBeVisible();

  queued = [
    {
      status: "failed",
      file: "损坏.lyproj",
      error: {
        key: "projects.package.checksumFailed",
        params: { name: "portable/a.txt" },
      },
    },
  ];
  await emit("projects:imported");
  expect(
    await screen.findByText(/^无法导入 损坏\.lyproj：.+portable\/a\.txt$/),
  ).toBeVisible();
  expect(projectRows()).toEqual(["项目 A", "导入的项目"]);
});

test("界面加载前已完成的导入 → 加载后仍显示结果，并读到包含新项目的列表", async () => {
  const records: Project[] = [];
  const pending = [
    {
      status: "imported",
      file: "a.lyproj",
      project: { id: "x", name: "甲", description: "" },
    },
    {
      status: "imported",
      file: "b.lyproj",
      project: { id: "y", name: "乙", description: "" },
    },
    { status: "failed", file: "c.lyproj", error: "不支持的项目包格式或版本" },
  ];
  const first = pending[0].project as Project;
  const take = vi.fn(() => pending.splice(0));
  let lists = 0;
  backend({
    projects_list: () => {
      if (++lists > 1) records.splice(0, records.length, first);
      return {
        projects: [...records],
        activeId: records[0]?.id ?? null,
        revision: lists,
      };
    },
    projects_take_imported: take,
  });
  render(<App />);
  expect(
    await screen.findByText(
      "已导入 2 个项目：甲、乙；无法导入 c.lyproj：不支持的项目包格式或版本",
    ),
  ).toBeVisible();
  expect(await within(screen.getByRole("main")).findByText("甲")).toBeVisible();
  expect(take).toHaveBeenCalledOnce();
});

test("项目页按最近打开排序并显示上次打开时间", async () => {
  const opened = new Date(2026, 11, 9, 14, 30).getTime();
  backend({
    projects_list: () => ({
      projects: [
        { id: "a", name: "项目 A", description: "" },
        { id: "b", name: "项目 B", description: "" },
        { id: "c", name: "项目 C", description: "" },
      ],
      activeId: "a",
      openedAt: { a: opened, c: opened + 60_000 },
      revision: 1,
    }),
  });
  const user = userEvent.setup();
  render(<App />);
  await within(screen.getByRole("main")).findByText("项目 C");
  expect(projectRows()).toEqual(["项目 A", "项目 B", "项目 C"]);
  await user.click(screen.getByRole("button", { name: "最近打开" }));
  expect(projectRows()).toEqual(["项目 C", "项目 A", "项目 B"]);
  const row = (name: string) =>
    within(within(screen.getByRole("main")).getByText(name).closest("li")!);
  expect(row("项目 B").getByText("尚未在本机打开")).toBeVisible();
  expect(
    row("项目 A").getByText(/^上次打开 2026年12月9日 14:30$/),
  ).toBeVisible();
  await user.click(screen.getByRole("button", { name: "名称" }));
  expect(projectRows()).toEqual(["项目 A", "项目 B", "项目 C"]);
});

test("侧栏先列出最近打开的项目，快速切换成功后进入工作台，失败时保持原项目并显示原因", async () => {
  Element.prototype.hasPointerCapture ??= () => false;
  Element.prototype.releasePointerCapture ??= () => {};
  Element.prototype.scrollIntoView ??= () => {};
  let activeId = "a";
  let revision = 1;
  const openedAt: Record<string, number> = { a: 3, c: 2, e: 1 };
  const snapshot = () => ({
    projects: ["A", "B", "C", "D", "E", "F", "G"].map((n) => ({
      id: n.toLowerCase(),
      name: "项目 " + n,
      description: "",
    })),
    activeId,
    openedAt: { ...openedAt },
    revision,
  });
  const switchTo = vi.fn(({ id }: Record<string, unknown>) => {
    if (id === "e") throw new Error("项目目录不可用");
    activeId = id as string;
    openedAt[activeId] = 4;
    revision++;
    return snapshot();
  });
  backend({
    projects_list: snapshot,
    projects_switch: switchTo,
    example_note_read: () => null,
  });
  const user = userEvent.setup();
  render(<App />);
  const nav = within(screen.getByRole("navigation", { name: "应用导航" }));
  const select = nav.getByRole("combobox", { name: "当前项目" });
  await waitFor(() => expect(select).toHaveTextContent("项目 A"));

  await user.click(select);
  const recent = within(screen.getByRole("group", { name: "最近打开" }));
  expect(recent.getAllByRole("option").map((o) => o.textContent)).toEqual([
    "项目 A",
    "项目 C",
    "项目 E",
  ]);
  const others = within(screen.getByRole("group", { name: "其他项目" }));
  expect(others.getAllByRole("option").map((o) => o.textContent)).toEqual([
    "项目 B",
    "项目 D",
    "项目 F",
    "项目 G",
  ]);
  await user.click(recent.getByRole("option", { name: "项目 C" }));
  expect(switchTo).toHaveBeenLastCalledWith({ id: "c" });
  await waitFor(() => expect(select).toHaveTextContent("项目 C"));
  await waitFor(() =>
    expect(nav.getByRole("link", { name: "工作台" })).toHaveAttribute(
      "aria-current",
      "page",
    ),
  );

  await user.click(select);
  const reordered = within(screen.getByRole("group", { name: "最近打开" }));
  expect(reordered.getAllByRole("option").map((o) => o.textContent)).toEqual([
    "项目 C",
    "项目 A",
    "项目 E",
  ]);
  await user.click(reordered.getByRole("option", { name: "项目 E" }));
  expect(await screen.findByText("项目目录不可用")).toBeVisible();
  expect(select).toHaveTextContent("项目 C");
  expect(switchTo).toHaveBeenCalledTimes(2);
});
