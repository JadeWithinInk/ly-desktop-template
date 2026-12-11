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
import axe from "axe-core";
import type { ComponentType } from "react";
import type { Command, Project, UploadStatus } from "../src/desktop";
import {
  describeShortcuts,
  normalizeKeys,
  type Binding,
} from "../src/app/shortcuts";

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
  window.history.replaceState(null, "", "#/projects");
  mockWindows("main");
});
afterEach(() => {
  cleanup();
  clearMocks();
});

// jsdom 不做布局与渲染，axe 无法计算前景与背景色；对比度由 contrast.test.ts 按设计令牌检查。
const disabledRules = { "color-contrast": { enabled: false } };

async function violations(root: Element = document.body) {
  const results = await axe.run(root, {
    runOnly: {
      type: "tag",
      values: [
        "wcag2a",
        "wcag2aa",
        "wcag21a",
        "wcag21aa",
        "wcag22aa",
        "best-practice",
      ],
    },
    rules: disabledRules,
    resultTypes: ["violations"],
  });
  return results.violations.map(
    (v) =>
      `${v.id}: ${v.help}\n${v.nodes
        .map((n) => `  ${n.target.join(" ")}\n    ${n.failureSummary}`)
        .join("\n")}`,
  );
}

const uploadReady: UploadStatus = {
  configured: true,
  problem: null,
  destination: "support.example.com",
  maxBytes: 32 * 1024 * 1024,
  autoSend: false,
  sending: false,
  pendingCrash: null,
  contents: [{ path: "app.json", description: "应用名称与版本" }],
  excluded: ["授权模块的本机存储"],
  descriptionLimit: 4000,
  contactLimit: 200,
};

type Handlers = Partial<
  Record<Command, (args: Record<string, unknown>) => unknown>
>;

function backend(
  override: Handlers = {},
  initial: Project[] = [
    { id: "a", name: "项目 A", description: "第一条产线" },
    { id: "b", name: "项目 B", description: "" },
  ],
) {
  const projects = [...initial];
  let activeId: string | null = projects[0]?.id ?? null;
  const snapshot = () => ({ projects: [...projects], activeId, revision: 0 });
  mockIPC(
    (command, payload) => {
      const handler = override[command as Command];
      if (handler) return handler(payload as Record<string, unknown>);
      const args = payload as Record<string, string>;
      switch (command as Command) {
        case "license_status":
          return { state: "unconfigured", message: "", configured: false };
        case "get_settings":
          return { theme: "system" };
        case "projects_list":
          return snapshot();
        case "projects_switch":
          activeId = args.id;
          return snapshot();
        case "projects_delete": {
          const index = projects.findIndex((p) => p.id === args.id);
          projects.splice(index, 1);
          if (activeId === args.id) activeId = null;
          return snapshot();
        }
        case "projects_take_imported":
          return [];
        case "update_check":
          return { status: "available", version: "2.0.0", notes: "修复" };
        case "app_info":
          return { name: "测试应用", version: "1.0.0" };
        case "tasks_list":
          return { tasks: [], revision: 0 };
        case "mcp_status":
          return { enabled: false, port: 39101, url: null };
        case "module_settings_get":
          return { value: { pageSize: 50 }, problem: null };
        case "project_settings_get":
          return {
            projectId: activeId,
            value: { reportTitle: "示例报告" },
            problem: null,
          };
        case "example_note_read":
          return {
            projectId: activeId,
            text: "",
            savedHereAt: null,
            report: null,
          };
        case "diagnostics_upload_status":
          return uploadReady;
        default:
          return null;
      }
    },
    { shouldMockEvents: true },
  );
}

const heading = (name: string) =>
  screen.findByRole("heading", { level: 1, name });

test.each([
  ["#/projects", "项目"],
  ["#/workspace", "工作台"],
  ["#/settings", "设置"],
  ["#/license", "软件授权"],
  ["#/about", "关于"],
])("%s 页面没有 axe 违规", async (hash, title) => {
  window.history.replaceState(null, "", hash);
  backend();
  render(<App />);
  await heading(title);
  await screen.findAllByRole("heading", { level: 2 });
  expect(await violations()).toEqual([]);
});

test("空项目列表页没有 axe 违规", async () => {
  backend({}, []);
  render(<App />);
  await heading("项目");
  expect(await screen.findByText("还没有项目")).toBeVisible();
  expect(await violations()).toEqual([]);
});

test("新建与删除项目对话框：打开时聚焦、无违规、关闭后焦点回到合理位置", async () => {
  backend();
  const user = userEvent.setup();
  render(<App />);
  await heading("项目");
  const create = screen.getByRole("button", { name: "新建项目" });
  await user.click(create);
  const dialog = await screen.findByRole("dialog", { name: "新建项目" });
  await waitFor(() =>
    expect(
      within(dialog).getByRole("textbox", { name: /项目名称/ }),
    ).toHaveFocus(),
  );
  expect(await violations()).toEqual([]);
  await user.keyboard("{Escape}");
  await waitFor(() => expect(create).toHaveFocus());

  await user.click(await screen.findByRole("button", { name: "删除项目 B" }));
  const remove = await screen.findByRole("dialog", { name: "删除项目" });
  expect(remove).toHaveAccessibleDescription(/项目 B/);
  expect(await violations()).toEqual([]);
  await user.click(within(remove).getByRole("button", { name: "确认删除" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  await waitFor(() => expect(screen.getByRole("main")).toHaveFocus());
});

test("未保存确认、更新确认对话框带描述且无违规", async () => {
  window.history.replaceState(null, "", "#/workspace");
  backend();
  const user = userEvent.setup();
  render(<App />);
  await heading("工作台");
  const note = await screen.findByRole("textbox", { name: "备注" });
  await waitFor(() => expect(note).toBeEnabled());
  await user.type(note, "草稿");
  await user.click(screen.getByRole("link", { name: "关于" }));
  const unsaved = await screen.findByRole("dialog", {
    name: "离开页面前保存修改？",
  });
  expect(unsaved).toHaveAccessibleDescription(/未保存的修改/);
  expect(await violations()).toEqual([]);
  await user.click(within(unsaved).getByRole("button", { name: "不保存" }));
  await heading("关于");

  await user.click(await screen.findByRole("button", { name: "安装更新" }));
  const confirm = await screen.findByRole("dialog");
  expect(confirm).toHaveAccessibleDescription(/2\.0\.0/);
  expect(await violations()).toEqual([]);
});

test("发送诊断包对话框聚焦第一个输入框，异常退出询问带描述，均无违规", async () => {
  window.history.replaceState(null, "", "#/about");
  backend({
    diagnostics_upload_status: () => ({
      ...uploadReady,
      pendingCrash: {
        ending: "abnormal",
        startedAt: "2026-12-10T08:30:00+08:00",
        version: "1.0.0",
      },
    }),
  });
  const user = userEvent.setup();
  render(<App />);
  const crash = await screen.findByRole("dialog", { name: "上次运行异常退出" });
  expect(crash).toHaveAccessibleDescription(/1\.0\.0/);
  expect(await violations()).toEqual([]);
  await user.click(within(crash).getByRole("button", { name: "查看并发送" }));
  const send = await screen.findByRole("dialog", { name: /发送给技术支持/ });
  await waitFor(() =>
    expect(
      within(send).getByRole("textbox", { name: /问题描述/ }),
    ).toHaveFocus(),
  );
  expect(await violations()).toEqual([]);
});

test("跳到主内容：第一个 Tab 停在链接上，激活后焦点进入主内容", async () => {
  backend();
  const user = userEvent.setup();
  render(<App />);
  await heading("项目");
  await user.tab();
  const skip = screen.getByRole("link", { name: "跳到主内容" });
  expect(skip).toHaveFocus();
  await user.keyboard("{Enter}");
  expect(screen.getByRole("main")).toHaveFocus();
  expect(window.location.hash).toBe("#/projects");
});

test("全局快捷键：切换模块、打开设置并播报页面，F6 在区域间移动", async () => {
  backend();
  const user = userEvent.setup();
  render(<App />);
  await heading("项目");
  await user.keyboard("{Control>}2{/Control}");
  await heading("工作台");
  expect(screen.getByRole("main")).toHaveFocus();

  await user.keyboard("{Control>},{/Control}");
  await heading("设置");
  expect(screen.getByRole("main")).toHaveFocus();
  await waitFor(() =>
    expect(
      document.querySelector(".qs-sr-only[aria-live='polite']"),
    ).toHaveTextContent("已打开设置"),
  );

  await user.keyboard("{F6}");
  expect(
    within(document.querySelector<HTMLElement>(".titlebar")!).getByRole(
      "button",
      { name: "最小化" },
    ),
  ).toHaveFocus();
  await user.keyboard("{F6}");
  expect(screen.getByRole("link", { name: "设置" })).toHaveFocus();
  await user.keyboard("{F6}");
  expect(screen.getByRole("main")).toHaveFocus();
  await user.keyboard("{Shift>}{F6}{/Shift}");
  expect(screen.getByRole("link", { name: "设置" })).toHaveFocus();
});

test("快捷键一览列出注册表中的当前页面与全局快捷键，Esc 关闭后焦点复原", async () => {
  window.history.replaceState(null, "", "#/workspace");
  backend();
  const user = userEvent.setup();
  render(<App />);
  await heading("工作台");
  const note = await screen.findByRole("textbox", { name: "备注" });
  await waitFor(() => expect(note).toBeEnabled());
  await user.click(note);
  await user.keyboard("{F1}");
  const dialog = await screen.findByRole("dialog", { name: "快捷键一览" });
  const keys = (table: string, action: string) =>
    [
      ...within(dialog)
        .getByRole("table", { name: table })
        .querySelectorAll("tbody tr"),
    ]
      .map((row) => [...row.querySelectorAll("td")])
      .find(([label]) => label.textContent?.startsWith(action))?.[1]
      .textContent;
  expect(keys("当前页面", "撤销")).toBe("Ctrl+Z");
  expect(keys("当前页面", "重做")).toBe("Ctrl+Y 或 Ctrl+Shift+Z");
  expect(keys("全局", "保存全部修改")).toBe("Ctrl+S");
  expect(keys("全局", "打开设置")).toBe("Ctrl+,");
  expect(keys("全局", "快捷键一览")).toBe("F1 或 Ctrl+/");
  expect(keys("全局", "切换项目")).toBe("Ctrl+K");
  expect(keys("全局", "打开“项目”")).toBe("Ctrl+1");
  expect(keys("全局", "打开“关于”")).toBe("Ctrl+5");
  expect(await violations()).toEqual([]);
  await user.keyboard("{Escape}");
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  await waitFor(() => expect(note).toHaveFocus());
});

test("项目切换器：Ctrl+K 打开，方向键在结果间移动，筛选后 Enter 切换", async () => {
  backend();
  const user = userEvent.setup();
  render(<App />);
  await heading("项目");
  await user.keyboard("{Control>}k{/Control}");
  const dialog = await screen.findByRole("dialog", { name: "切换项目" });
  const search = within(dialog).getByRole("textbox", { name: "搜索项目" });
  await waitFor(() => expect(search).toHaveFocus());
  expect(await violations()).toEqual([]);
  await user.keyboard("{ArrowDown}");
  expect(within(dialog).getByRole("button", { name: /项目 A/ })).toHaveFocus();
  await user.keyboard("{ArrowDown}");
  expect(within(dialog).getByRole("button", { name: /项目 B/ })).toHaveFocus();
  await user.keyboard("{ArrowUp}{ArrowUp}");
  expect(search).toHaveFocus();
  await user.type(search, "B");
  expect(within(dialog).queryByRole("button", { name: /项目 A/ })).toBeNull();
  await user.keyboard("{Enter}");
  await heading("工作台");
  await waitFor(() =>
    expect(
      screen.getByRole("combobox", { name: "当前项目" }),
    ).toHaveTextContent("项目 B"),
  );
});

test("出错的提示条以 alert 播报，容器本身是持续存在的礼貌型播报区", async () => {
  backend({
    projects_switch: () => {
      throw new Error("项目目录不可用");
    },
  });
  const user = userEvent.setup();
  render(<App />);
  await heading("项目");
  expect(document.querySelector(".qs-snackbars")).toHaveAttribute(
    "aria-live",
    "polite",
  );
  await user.keyboard("{Control>}k{/Control}");
  const dialog = await screen.findByRole("dialog", { name: "切换项目" });
  await user.click(within(dialog).getByRole("button", { name: /项目 B/ }));
  const alert = await screen.findByRole("alert");
  expect(alert).toHaveTextContent("项目目录不可用");
  expect(alert).not.toHaveAttribute("aria-live");
});

test("axe 检查本身有效：没有名称的按钮和输入框会被报告", async () => {
  render(
    <main>
      <h1>自检</h1>
      <button type="button">
        <svg aria-hidden="true" />
      </button>
      <input />
    </main>,
  );
  const found = (await violations()).map((v) => v.split(":")[0]);
  expect(found).toEqual(expect.arrayContaining(["button-name", "label"]));
});

test("快捷键一览的数据：页面作用域覆盖同组合的全局绑定，同名操作合并组合", () => {
  const binding = (
    keys: string,
    scope: "global" | "page",
    label?: string,
    inInput: boolean = false,
  ): Binding => ({
    id: `${scope}:${keys}:${label}`,
    keys: normalizeKeys(keys),
    scope,
    label,
    inInput,
    handler: () => {},
  });
  expect(
    describeShortcuts([
      binding("Ctrl+S", "global", "保存全部修改", true),
      binding("F1", "global", "帮助"),
      binding("Ctrl+/", "global", "帮助"),
      binding("Ctrl+K", "global", "旧绑定"),
      binding("Ctrl+K", "global", "新绑定"),
      binding("Ctrl+S", "page", "保存备注"),
      binding("Ctrl+E", "page"),
    ]),
  ).toEqual([
    { label: "帮助", scope: "global", keys: ["f1", "ctrl+/"], inInput: false },
    { label: "新绑定", scope: "global", keys: ["ctrl+k"], inInput: false },
    { label: "保存备注", scope: "page", keys: ["ctrl+s"], inInput: false },
  ]);
});
