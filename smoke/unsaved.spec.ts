import { readFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import {
  closeWindowTitled,
  expect,
  invoke,
  test,
  visibleWindowTitles,
  type DesktopApp,
  type Workspace,
} from "./desktop";

async function editNote(ws: Workspace, text: string) {
  const app = await ws.launch();
  const page = app.page;
  await page.getByRole("button", { name: "新建项目" }).click();
  const dialog = page.getByRole("dialog", { name: "新建项目" });
  await dialog.getByRole("textbox", { name: "项目名称" }).fill("未保存冒烟");
  await dialog.getByRole("button", { name: "新建项目" }).click();
  await expect(dialog).toBeHidden();
  const { activeId } = await invoke<{ activeId: string }>(
    page,
    "projects_list",
  );
  await page
    .getByRole("navigation", { name: "应用导航" })
    .getByRole("link", { name: "工作台", exact: true })
    .click();
  const note = page.getByRole("textbox", { name: "备注" });
  await expect(note).toBeEnabled();
  await note.fill(text);
  await expect(page.getByText("未保存", { exact: true })).toBeVisible();
  await expect
    .poll(() => visibleWindowTitles(app.process.pid!))
    .toContain("*Ly Desktop");
  const file = join(
    ws.dataDir,
    "projects",
    activeId,
    "portable",
    "example-note",
    "note.txt",
  );
  return { app, page, file };
}

const closePrompt = (page: Page) =>
  page.getByRole("dialog", { name: "关闭前保存修改？" });

async function stillRunning(app: DesktopApp) {
  await new Promise((done) => setTimeout(done, 500));
  expect(app.running).toBe(true);
}

test("有未保存的备注时关窗被拦下：取消后窗口保留，系统关闭再次询问并可保存后退出", async ({
  workspace,
}) => {
  const ws = workspace();
  const { app, page, file } = await editNote(ws, "关窗前应保存的备注");

  await page.getByRole("button", { name: "关闭窗口" }).click();
  await expect(closePrompt(page)).toBeVisible();
  await stillRunning(app);
  await closePrompt(page)
    .getByRole("button", { name: "取消", exact: true })
    .click();
  await expect(closePrompt(page)).toBeHidden();
  await stillRunning(app);

  closeWindowTitled(app.process.pid!, "*Ly Desktop");
  await expect(closePrompt(page)).toBeVisible();
  await closePrompt(page)
    .getByRole("button", { name: "保存", exact: true })
    .click();
  expect(await app.waitForExit()).toBe(0);
  expect(readFileSync(file, "utf8")).toBe("关窗前应保存的备注");
  expect(ws.logs()).toContain("已确认关闭窗口");
});

test("界面卡住无法应答时，关窗在限时后仍然生效", async ({ workspace }) => {
  const ws = workspace();
  const { app, page } = await editNote(ws, "卡住时的备注");
  await page.evaluate(() => {
    setTimeout(() => {
      const end = Date.now() + 10_000;
      while (Date.now() < end);
    }, 0);
  });
  const closing = Date.now();
  closeWindowTitled(app.process.pid!, "*Ly Desktop");
  expect(await app.waitForExit()).toBe(0);
  expect(Date.now() - closing).toBeLessThan(9_000);
  expect(ws.logs()).toContain("界面未应答关闭请求，直接关闭窗口");
});
