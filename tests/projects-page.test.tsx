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
import type { ComponentType } from "react";
import type { Command, Project, Projects } from "../src/desktop";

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

const projectA: Project = { id: "a", name: "项目 A", description: "旧描述" };
const projectB: Project = { id: "b", name: "项目 B", description: "" };

type Handlers = Record<Command, (args: Record<string, unknown>) => unknown>;

function backend(override: Partial<Handlers>, initial?: Projects) {
  const snapshot = initial ?? {
    projects: [projectA, projectB],
    unavailable: [],
    problems: {},
    activeId: "a",
    openedAt: {},
    revision: 1,
  };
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
          return snapshot;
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
  let reject: (cause: unknown) => void = () => {};
  const promise = new Promise<T>((ok, fail) => {
    resolve = ok;
    reject = fail;
  });
  return { promise, resolve, reject };
}

const main = () => within(screen.getByRole("main"));
const row = (name: string) =>
  within(main().getByText(name).closest("li") as HTMLElement);
const openDialog = async (name: string) =>
  within(await screen.findByRole("dialog", { name }));

test("新建项目 → 空白名称不能提交，名称与描述去除首尾空白，进行中不能关闭或重复提交，完成后成为当前项目", async () => {
  const created = pending<Projects>();
  const create = vi.fn(() => created.promise);
  backend({ projects_create: create });
  const user = userEvent.setup();
  render(<App />);
  await main().findByText("项目 A");

  await user.click(main().getByRole("button", { name: "新建项目" }));
  const dialog = await openDialog("新建项目");
  const submit = dialog.getByRole("button", { name: "新建项目" });
  expect(submit).toBeDisabled();
  const name = dialog.getByLabelText(/项目名称/);
  await user.type(name, "   ");
  expect(submit).toBeDisabled();
  await user.type(name, "首件检验  ");
  await user.type(dialog.getByLabelText("项目描述"), "  夜班专用 ");
  await user.click(submit);
  expect(create).toHaveBeenCalledWith({
    name: "首件检验",
    description: "夜班专用",
  });

  expect(submit).toBeDisabled();
  expect(dialog.getByRole("button", { name: "取消" })).toBeDisabled();
  await user.type(name, "{Enter}");
  await user.keyboard("{Escape}");
  expect(screen.getByRole("dialog", { name: "新建项目" })).toBeVisible();
  expect(create).toHaveBeenCalledOnce();

  const created3: Project = {
    id: "c",
    name: "首件检验",
    description: "夜班专用",
  };
  await act(async () =>
    created.resolve({
      projects: [created3, projectA, projectB],
      activeId: "c",
      unavailable: [],
      problems: {},
      openedAt: {},
      revision: 2,
    }),
  );
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(row("首件检验").getByText("夜班专用")).toBeVisible();
  expect(row("首件检验").getByText("当前项目")).toBeVisible();
  expect(row("项目 A").queryByText("当前项目")).toBeNull();
});

test("编辑项目保存失败 → 对话框保持打开并显示原因、保留输入，再次保存成功后列表显示新名称与描述", async () => {
  const rename = vi
    .fn()
    .mockRejectedValueOnce(new Error("名称已被其他项目使用"))
    .mockResolvedValueOnce({
      projects: [projectB, { id: "a", name: "检验线 A", description: "白班" }],
      activeId: "a",
      unavailable: [],
      problems: {},
      openedAt: {},
      revision: 2,
    });
  backend({ projects_rename: rename });
  const user = userEvent.setup();
  render(<App />);
  await main().findByText("项目 A");

  await user.click(row("项目 A").getByRole("button", { name: "编辑项目 A" }));
  const dialog = await openDialog("编辑项目");
  const name = dialog.getByLabelText(/项目名称/);
  const description = dialog.getByLabelText("项目描述");
  expect(name).toHaveValue("项目 A");
  expect(description).toHaveValue("旧描述");
  await user.clear(name);
  await user.type(name, " 检验线 A ");
  await user.clear(description);
  await user.type(description, "白班 ");
  await user.click(dialog.getByRole("button", { name: "编辑项目" }));

  expect(await dialog.findByText("名称已被其他项目使用")).toBeVisible();
  expect(name).toHaveValue(" 检验线 A ");
  expect(description).toHaveValue("白班 ");
  expect(dialog.getByRole("button", { name: "编辑项目" })).toBeEnabled();
  const list = within(screen.getByRole("main", { hidden: true }));
  expect(list.getByText("项目 A")).toBeInTheDocument();

  await user.click(dialog.getByRole("button", { name: "编辑项目" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(rename).toHaveBeenCalledTimes(2);
  expect(rename).toHaveBeenLastCalledWith({
    id: "a",
    name: "检验线 A",
    description: "白班",
  });
  expect(row("检验线 A").getByText("白班")).toBeVisible();
  expect(row("检验线 A").getByText("当前项目")).toBeVisible();
  expect(main().queryByText("项目 A")).toBeNull();
});

test("复制项目 → 默认名称为“原名 副本”且只提交编号和名称，完成后按返回的快照标记当前项目", async () => {
  const copy = vi.fn(() => ({
    projects: [
      projectA,
      projectB,
      { id: "b2", name: "项目 B 副本", description: "" },
    ],
    activeId: "b2",
    revision: 2,
  }));
  backend({ projects_copy: copy });
  const user = userEvent.setup();
  render(<App />);
  await main().findByText("项目 B");

  await user.click(row("项目 B").getByRole("button", { name: "复制项目 B" }));
  const dialog = await openDialog("复制项目");
  expect(dialog.getByLabelText(/项目名称/)).toHaveValue("项目 B 副本");
  expect(dialog.queryByLabelText("项目描述")).toBeNull();
  await user.click(dialog.getByRole("button", { name: "复制项目" }));

  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(copy).toHaveBeenCalledOnce();
  expect(copy.mock.calls[0]).toStrictEqual([{ id: "b", name: "项目 B 副本" }]);
  expect(row("项目 B 副本").getByText("当前项目")).toBeVisible();
  expect(row("项目 A").queryByText("当前项目")).toBeNull();
  expect(row("项目 A").getByRole("button", { name: "切换" })).toBeEnabled();
});

test("删除当前项目 → 只提交项目编号，删除后侧栏与工作台都回到未打开项目的状态", async () => {
  const removed = pending<Projects>();
  const remove = vi.fn(() => removed.promise);
  backend({ projects_delete: remove });
  const user = userEvent.setup();
  render(<App />);
  await main().findByText("项目 A");
  const nav = within(screen.getByRole("navigation", { name: "应用导航" }));
  expect(nav.getByRole("combobox", { name: "当前项目" })).toHaveTextContent(
    "项目 A",
  );

  await user.click(row("项目 A").getByRole("button", { name: "删除项目 A" }));
  const dialog = await openDialog("删除项目");
  expect(
    dialog.getByText("删除“项目 A”及其本机数据？此操作无法撤销。"),
  ).toBeVisible();
  await user.click(dialog.getByRole("button", { name: "确认删除" }));
  expect(remove.mock.calls[0]).toStrictEqual([{ id: "a" }]);
  expect(dialog.getByRole("button", { name: "确认删除" })).toBeDisabled();
  expect(dialog.getByRole("button", { name: "取消" })).toBeDisabled();

  await act(async () =>
    removed.resolve({
      projects: [projectB],
      activeId: null,
      unavailable: [],
      problems: {},
      openedAt: {},
      revision: 2,
    }),
  );
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(main().queryByText("项目 A")).toBeNull();
  expect(main().queryByText("当前项目")).toBeNull();
  expect(row("项目 B").getByRole("button", { name: "切换" })).toBeEnabled();
  expect(nav.getByRole("combobox", { name: "当前项目" })).toHaveTextContent(
    "未选择项目",
  );

  await user.click(nav.getByRole("link", { name: "工作台" }));
  expect(await screen.findByText("尚未打开项目")).toBeVisible();
  expect(screen.queryByText("项目 A")).toBeNull();
});

test("切换项目进行中 → 页面与侧栏的项目操作全部禁用，完成后当前项目标记移到目标项目", async () => {
  const switched = pending<Projects>();
  const change = vi.fn(() => switched.promise);
  backend({ projects_switch: change });
  const user = userEvent.setup();
  render(<App />);
  await main().findByText("项目 B");
  const nav = within(screen.getByRole("navigation", { name: "应用导航" }));
  expect(row("项目 A").queryByRole("button", { name: "切换" })).toBeNull();

  await user.click(row("项目 B").getByRole("button", { name: "切换" }));
  expect(change).toHaveBeenCalledWith({ id: "b" });
  for (const name of ["新建项目", "导入项目"])
    expect(main().getByRole("button", { name })).toBeDisabled();
  for (const name of ["编辑项目 A", "复制项目 A", "导出项目 A", "删除项目 A"])
    expect(row("项目 A").getByRole("button", { name })).toBeDisabled();
  expect(row("项目 B").getByRole("button", { name: "切换" })).toBeDisabled();
  expect(nav.getByRole("combobox", { name: "当前项目" })).toBeDisabled();

  await act(async () =>
    switched.resolve({
      projects: [projectA, projectB],
      activeId: "b",
      unavailable: [],
      problems: {},
      openedAt: {},
      revision: 2,
    }),
  );
  expect(await row("项目 B").findByText("当前项目")).toBeVisible();
  expect(row("项目 B").queryByRole("button", { name: "切换" })).toBeNull();
  expect(row("项目 A").getByRole("button", { name: "切换" })).toBeEnabled();
  expect(main().getByRole("button", { name: "新建项目" })).toBeEnabled();
  expect(nav.getByRole("combobox", { name: "当前项目" })).toHaveTextContent(
    "项目 B",
  );
  expect(change).toHaveBeenCalledOnce();
});

test("项目列表 → 标出需要更高版本、已损坏的项目及迁移失败的模块，无法打开的项目只能删除", async () => {
  const remove = vi.fn(() => ({
    projects: [projectA, projectB],
    unavailable: [
      { id: "d", name: null, kind: "damaged", reason: "清单无法解析" },
    ],
    problems: {},
    activeId: "a",
    openedAt: {},
    revision: 2,
  }));
  const user = userEvent.setup();
  backend(
    { projects_delete: remove },
    {
      projects: [projectA, projectB],
      unavailable: [
        {
          id: "n",
          name: "新版项目",
          kind: "newer",
          version: 3,
          supported: 1,
        },
        { id: "d", name: null, kind: "damaged", reason: "清单无法解析" },
      ],
      problems: {
        b: [
          {
            module: "vision",
            kind: "failed",
            reason: {
              key: "projects.migration.stageFailed",
              params: { error: "缺少配置" },
            },
          },
          { module: "report", kind: "newer", version: 4, supported: 2 },
        ],
      },
      activeId: "a",
      openedAt: {},
      revision: 1,
    },
  );
  render(<App />);
  await main().findByText("项目 B");

  expect(row("项目 B").getByText("部分数据不可用")).toBeVisible();
  expect(
    row("项目 B").getByText(/模块 vision 的数据迁移失败.*缺少配置/),
  ).toBeVisible();
  expect(
    row("项目 B").getByText(
      /模块 report 的数据来自更高版本的应用（数据版本 4，本应用支持 2）/,
    ),
  ).toBeVisible();
  expect(row("项目 A").queryByText("部分数据不可用")).toBeNull();
  expect(row("项目 B").getByRole("button", { name: "切换" })).toBeEnabled();

  expect(main().getByText("无法打开的项目")).toBeVisible();
  expect(row("新版项目").getByText("需要更高版本")).toBeVisible();
  expect(row("新版项目").getByText(/格式版本 3，本应用支持 1/)).toBeVisible();
  expect(
    row("新版项目")
      .getAllByRole("button")
      .map((b) => b.getAttribute("aria-label")),
  ).toStrictEqual(["删除新版项目"]);
  expect(row("未命名项目").getByText("已损坏")).toBeVisible();
  expect(row("未命名项目").getByText(/清单无法解析/)).toBeVisible();

  await user.click(
    row("新版项目").getByRole("button", { name: "删除新版项目" }),
  );
  const dialog = await openDialog("删除项目");
  expect(
    dialog.getByText(/删除“新版项目”的全部文件？本应用无法打开此项目/),
  ).toBeVisible();
  await user.click(dialog.getByRole("button", { name: "确认删除" }));
  expect(remove.mock.calls[0]).toStrictEqual([{ id: "n" }]);
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(main().queryByText("新版项目")).toBeNull();
  expect(row("未命名项目").getByText("已损坏")).toBeVisible();
});
