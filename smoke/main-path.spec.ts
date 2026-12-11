import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { appVersion, expect, invoke, test, windowState } from "./desktop";

const nav = (page: Page, name: string) =>
  page
    .getByRole("navigation", { name: "应用导航" })
    .getByRole("link", { name, exact: true });

const heading = (page: Page, name: string) =>
  page.getByRole("heading", { level: 1, name, exact: true });

async function createProject(page: Page, name: string, description = "") {
  await nav(page, "项目").click();
  await page.getByRole("button", { name: "新建项目" }).click();
  const dialog = page.getByRole("dialog", { name: "新建项目" });
  await dialog.getByRole("textbox", { name: "项目名称" }).fill(name);
  await dialog.getByRole("textbox", { name: "项目描述" }).fill(description);
  await dialog.getByRole("button", { name: "新建项目" }).click();
  await expect(dialog).toBeHidden();
  await expect(
    page.getByRole("listitem").filter({ hasText: name }),
  ).toBeVisible();
}

async function activeProjectId(page: Page) {
  const { activeId } = await invoke<{ activeId: string | null }>(
    page,
    "projects_list",
  );
  expect(activeId).not.toBeNull();
  return activeId!;
}

test("首次启动进入项目页；新建项目并保存备注，重启后仍是该项目与备注", async ({
  workspace,
}) => {
  const ws = workspace();
  let app = await ws.launch();
  let page = app.page;
  expect(await windowState(page, "is_visible")).toBe(true);
  await expect(heading(page, "项目")).toBeVisible();
  await expect(page.getByText("还没有项目")).toBeVisible();

  await createProject(page, "冒烟项目", "真实窗口中创建");
  const item = page.getByRole("listitem").filter({ hasText: "冒烟项目" });
  await expect(item).toContainText("当前项目");
  await expect(item).toContainText("真实窗口中创建");
  await expect(page.getByRole("combobox", { name: "当前项目" })).toContainText(
    "冒烟项目",
  );
  const id = await activeProjectId(page);

  await nav(page, "工作台").click();
  await expect(heading(page, "工作台")).toBeVisible();
  const note = page.getByRole("textbox", { name: "备注" });
  await expect(note).toBeEnabled();
  const text = "第一行\n重启后应当保留的备注";
  await note.fill(text);
  await page.getByRole("button", { name: "保存备注" }).click();
  await expect(page.getByText(/^本机上次保存：/)).toBeVisible();
  await expect(page.getByRole("button", { name: "保存备注" })).toBeDisabled();
  expect(
    readFileSync(
      join(ws.dataDir, "projects", id, "portable", "example-note", "note.txt"),
      "utf8",
    ),
  ).toBe(text);

  expect(await app.close()).toBe(0);
  app = await ws.launch();
  page = app.page;
  expect(await windowState(page, "is_visible")).toBe(true);
  await expect(heading(page, "工作台")).toBeVisible();
  await expect(page.getByRole("combobox", { name: "当前项目" })).toContainText(
    "冒烟项目",
  );
  await expect(page.getByRole("textbox", { name: "备注" })).toHaveValue(text);
  await expect(page.getByText(/^本机上次保存：/)).toBeVisible();
  expect(await activeProjectId(page)).toBe(id);
  expect(await app.close()).toBe(0);
});

test("设置页切换主题并保存示例模块设置，重启后保留", async ({ workspace }) => {
  const ws = workspace();
  let app = await ws.launch();
  let page = app.page;
  await nav(page, "设置").click();
  await expect(heading(page, "设置")).toBeVisible();
  const theme = page.getByRole("group", { name: "主题" });
  await expect(
    theme.getByRole("button", { name: "跟随系统", pressed: true }),
  ).toBeVisible();
  const scheme = () =>
    page
      .getByRole("main")
      .evaluate((main) => getComputedStyle(main).colorScheme);
  await theme.getByRole("button", { name: "浅色" }).click();
  await expect(
    theme.getByRole("button", { name: "浅色", pressed: true }),
  ).toBeVisible();
  await expect.poll(scheme).toContain("light");
  await theme.getByRole("button", { name: "深色" }).click();
  await expect(
    theme.getByRole("button", { name: "深色", pressed: true }),
  ).toBeVisible();
  await expect.poll(scheme).toContain("dark");

  const pageSize = page.getByRole("spinbutton", { name: "每页条数" });
  await expect(pageSize).toHaveValue("50");
  await pageSize.fill("80");
  const save = page.getByRole("button", { name: "保存", exact: true });
  await save.click();
  await expect(pageSize).toBeEnabled();
  await expect(save).toBeDisabled();
  const saved = () =>
    JSON.parse(readFileSync(join(ws.dataDir, "settings.json"), "utf8"));
  expect(saved().theme).toBe("dark");
  expect(saved().modules.example).toEqual({
    version: 1,
    data: { pageSize: 80 },
  });

  expect(await app.close()).toBe(0);
  app = await ws.launch();
  page = app.page;
  await nav(page, "设置").click();
  await expect(
    page
      .getByRole("group", { name: "主题" })
      .getByRole("button", { name: "深色", pressed: true }),
  ).toBeVisible();
  await expect.poll(scheme).toContain("dark");
  await expect(page.getByRole("spinbutton", { name: "每页条数" })).toHaveValue(
    "80",
  );
  await expect(page.getByText("已关闭", { exact: true })).toBeVisible();
  await expect(page.getByRole("spinbutton", { name: "监听端口" })).toHaveValue(
    "8765",
  );
  expect(await app.close()).toBe(0);
});

test("示例报告在后台运行：显示进度并写入项目，可取消；进行中关窗会取消任务并限时退出", async ({
  workspace,
}) => {
  const ws = workspace();
  const app = await ws.launch();
  const page = app.page;
  await createProject(page, "报告项目");
  const id = await activeProjectId(page);
  const reportFile = join(
    ws.dataDir,
    "projects",
    id,
    "portable",
    "example-note",
    "report.txt",
  );
  await nav(page, "工作台").click();
  await expect(page.getByText("尚未生成报告")).toBeVisible();

  const start = page.getByRole("button", { name: "生成报告" });
  const progress = page.getByRole("progressbar", { name: "报告生成进度" });
  await start.click();
  await expect(progress).toBeVisible();
  await expect(
    page.getByRole("main").getByText(/^正在整理第 [1-5]\/5 部分$/),
  ).toBeVisible();
  await expect(start).toBeDisabled();
  const center = page.getByRole("button", { name: "1 个任务进行中" });
  await center.click();
  await expect(page.getByText("项目：报告项目", { exact: true })).toBeVisible();
  await expect(
    page.getByRole("progressbar", { name: "生成示例报告进度" }),
  ).toBeVisible();
  await page.keyboard.press("Escape");

  await expect(
    page.getByText("生成示例报告：已写入项目「报告项目」"),
  ).toBeVisible({ timeout: 20_000 });
  await expect(progress).toBeHidden();
  await expect(page.getByText(/备注字数：0/)).toBeVisible();
  const report = readFileSync(reportFile, "utf8");
  expect(report).toMatch(/^示例报告\n项目：报告项目\n/);

  await start.click();
  await expect(progress).toBeVisible();
  await page.getByRole("button", { name: "取消生成" }).click();
  await expect(progress).toBeHidden();
  await expect(page.getByText(/备注字数：0/)).toBeVisible();
  await page.getByRole("button", { name: "后台任务" }).click();
  await expect(page.getByText("已取消", { exact: true })).toBeVisible();
  await expect(page.getByText("已完成", { exact: true })).toBeVisible();
  await page.keyboard.press("Escape");

  await start.click();
  await expect(progress).toBeVisible();
  await expect(
    page.getByRole("main").getByText(/^正在整理第 [1-5]\/5 部分$/),
  ).toBeVisible();
  const closing = Date.now();
  expect(await app.close()).toBe(0);
  expect(Date.now() - closing).toBeLessThan(8_000);

  const logs = ws.logs();
  expect(logs).toContain("应用退出，已请求取消进行中的后台任务");
  expect(logs).toMatch(/后台任务已结束 task=3 status=Cancelled/);
  expect(logs).not.toContain("退出等待超时");
  expect(readFileSync(reportFile, "utf8")).toBe(report);
  expect(readdirSync(join(reportFile, ".."))).toEqual([
    ".version.json",
    "report.txt",
  ]);
});

test("关于页显示版本、源码修订与重定向后的数据目录；授权未配置时不打扰", async ({
  workspace,
}) => {
  const ws = workspace();
  const app = await ws.launch();
  const page = app.page;
  await expect(heading(page, "项目")).toBeVisible();
  await expect(page.getByText(/授权已到期|无法读取授权状态/)).toHaveCount(0);

  await nav(page, "关于").click();
  await expect(heading(page, "关于")).toBeVisible();
  const main = page.getByRole("main");
  for (const value of [appVersion, ws.dataDir, join(ws.dataDir, "logs")])
    await expect(main.getByText(value, { exact: true })).toBeVisible();
  await expect(main.getByText(/^\d{4}-\d{2}-\d{2}T/)).toBeVisible();
  await expect(main.getByText("—", { exact: true })).toHaveCount(0);

  await nav(page, "软件授权").click();
  await expect(heading(page, "软件授权")).toBeVisible();
  await expect(main.getByText("待配置", { exact: true })).toBeVisible();
  expect(await app.close()).toBe(0);
});
