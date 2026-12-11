import { readFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import {
  expect,
  invoke,
  linkScheme,
  test,
  visibleWindowTitles,
  type DesktopApp,
  type Workspace,
} from "./desktop";

const NOTE_ROUTE = "/windows/note";

async function createProject(page: Page, name: string) {
  await page.getByRole("button", { name: "新建项目" }).first().click();
  const dialog = page.getByRole("dialog", { name: "新建项目" });
  await dialog.getByRole("textbox", { name: "项目名称" }).fill(name);
  await dialog.getByRole("button", { name: "新建项目" }).click();
  await expect(dialog).toBeHidden();
  const { projects } = await invoke<{
    projects: { id: string; name: string }[];
  }>(page, "projects_list");
  return projects.find((p) => p.name === name)!.id;
}

const noteFile = (ws: Workspace, id: string) =>
  join(ws.dataDir, "projects", id, "portable", "example-note", "note.txt");

const link = (action: string, query: string) =>
  `${linkScheme}://${action}?${query}`;

async function openWorkspace(app: DesktopApp) {
  await app.page
    .getByRole("navigation", { name: "应用导航" })
    .getByRole("link", { name: "工作台", exact: true })
    .click();
  await expect(app.page.getByRole("textbox", { name: "备注" })).toBeEnabled();
}

test("在新窗口中打开备注 → 单例复用；未保存时只在该窗口询问，保存后关闭，主窗口不受影响", async ({
  workspace,
}) => {
  const ws = workspace();
  const app = await ws.launch();
  const id = await createProject(app.page, "多窗口冒烟");
  await openWorkspace(app);
  const open = app.page.getByRole("button", { name: "在新窗口中打开" });
  await open.click();
  const note = await app.auxiliary(NOTE_ROUTE);
  const field = note.getByRole("textbox", { name: "备注" });
  await expect(field).toBeEnabled();
  await open.click();
  await expect.poll(() => app.pages().length).toBe(2);

  await field.fill("辅助窗口里的备注");
  await expect
    .poll(() => visibleWindowTitles(app.process.pid!))
    .toContain("*项目备注 - 多窗口冒烟");
  expect(visibleWindowTitles(app.process.pid!)).toContain("Ly Desktop");
  await note.getByRole("button", { name: "关闭窗口" }).click();
  const prompt = note.getByRole("dialog", { name: "关闭前保存修改？" });
  await prompt.getByRole("button", { name: "保存", exact: true }).click();
  await expect.poll(() => app.pages().length).toBe(1);
  expect(readFileSync(noteFile(ws, id), "utf8")).toBe("辅助窗口里的备注");
  expect(app.running).toBe(true);
  await expect(app.page.getByText("未保存", { exact: true })).toBeHidden();

  const state = JSON.parse(
    readFileSync(join(ws.dataDir, "window-state.json"), "utf8"),
  );
  expect(state.version).toBe(2);
  expect(state.windows.note.width).toBeGreaterThan(0);

  await open.click();
  await app.auxiliary(NOTE_ROUTE);
  expect(await app.close()).toBe(0);
});

test("关闭主窗口时先在有未保存修改的备注窗口询问：取消则都保留，不保存则一并关闭并退出", async ({
  workspace,
}) => {
  const ws = workspace();
  const app = await ws.launch();
  const id = await createProject(app.page, "汇总冒烟");
  await openWorkspace(app);
  await app.page.getByRole("button", { name: "在新窗口中打开" }).click();
  const note = await app.auxiliary(NOTE_ROUTE);
  await note.getByRole("textbox", { name: "备注" }).fill("还没保存");
  await expect
    .poll(() => visibleWindowTitles(app.process.pid!))
    .toContain("*项目备注 - 汇总冒烟");

  const closeMain = app.page.getByRole("button", { name: "关闭窗口" });
  const prompt = note.getByRole("dialog", { name: "关闭前保存修改？" });
  await closeMain.click();
  await prompt.getByRole("button", { name: "取消" }).click();
  await expect(prompt).toBeHidden();
  await new Promise((done) => setTimeout(done, 500));
  expect(app.running).toBe(true);
  expect(app.pages()).toHaveLength(2);

  await closeMain.click();
  await prompt.getByRole("button", { name: "不保存" }).click();
  expect(await app.waitForExit()).toBe(0);
  expect(() => readFileSync(noteFile(ws, id), "utf8")).toThrow();
});

test("应用未运行时用协议链接启动 → 打开备注窗口；无效链接写入日志后忽略", async ({
  workspace,
}) => {
  test.skip(!linkScheme, "产品未配置协议链接");
  const ws = workspace();
  let app = await ws.launch();
  const id = await createProject(app.page, "链接冒烟");
  expect(await app.close()).toBe(0);

  app = await ws.launch([
    link("open-note", `project=${id}`),
    link("delete-everything", `project=${id}`),
    `${linkScheme}://open-note?project=..%2F..`,
  ]);
  const note = await app.auxiliary(NOTE_ROUTE);
  await expect(note.getByRole("textbox", { name: "备注" })).toBeEnabled();
  expect(app.pages()).toHaveLength(2);
  await expect
    .poll(() => ws.logs())
    .toMatch(/忽略无效的协议链接[\s\S]*未登记的动作 delete-everything/);
  expect(ws.logs()).toMatch(/参数 project 的值不符合要求/);
  expect(await app.close()).toBe(0);
});

test("应用运行时再次以协议链接启动 → 新进程转交后退出，已打开的应用切换项目并打开备注窗口", async ({
  workspace,
}) => {
  test.skip(!linkScheme, "产品未配置协议链接");
  const ws = workspace();
  const app = await ws.launch();
  const first = await createProject(app.page, "甲");
  const second = await createProject(app.page, "乙");
  const active = async () =>
    (await invoke<{ activeId: string }>(app.page, "projects_list")).activeId;
  expect(await active()).toBe(first);

  expect(
    await ws.launchAgain([link("open-project", `project=${second}`)]),
  ).toBe(0);
  await expect.poll(active).toBe(second);
  await expect(
    app.page.getByRole("heading", { level: 1, name: "工作台" }),
  ).toBeVisible();

  expect(await ws.launchAgain([link("open-note", `project=${first}`)])).toBe(0);
  const note = await app.auxiliary(NOTE_ROUTE);
  await expect(note.getByText("项目备注 - 甲")).toBeVisible();
  expect(await active()).toBe(second);
  expect(await app.close()).toBe(0);
});
