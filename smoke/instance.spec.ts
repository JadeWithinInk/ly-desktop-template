import { execFileSync } from "node:child_process";
import { appPath, expect, test, windowState } from "./desktop";

function instancesOfThisBuild() {
  const script =
    "Get-CimInstance Win32_Process | " +
    "Where-Object { $_.ExecutablePath -eq $env:SMOKE_APP } | " +
    "ForEach-Object { $_.ProcessId }";
  return execFileSync("powershell.exe", ["-NoProfile", "-Command", script], {
    env: { ...process.env, SMOKE_APP: appPath },
    encoding: "utf8",
  })
    .split(/\s+/)
    .filter(Boolean)
    .map(Number);
}

test("应用运行时再次启动 → 新进程以 0 退出，已打开的窗口从最小化恢复，仍只有一个实例和窗口", async ({
  workspace,
}) => {
  const ws = workspace();
  const app = await ws.launch();
  const page = app.page;
  await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
  await page.getByRole("button", { name: "最小化" }).click();
  await expect.poll(() => windowState(page, "is_minimized")).toBe(true);

  expect(await ws.launchAgain()).toBe(0);
  await expect.poll(() => windowState(page, "is_minimized")).toBe(false);
  expect(await windowState(page, "is_visible")).toBe(true);
  expect(app.running).toBe(true);
  expect(app.browser.contexts().flatMap((c) => c.pages())).toHaveLength(1);
  expect(instancesOfThisBuild()).toEqual([app.process.pid]);

  await page.getByRole("link", { name: "设置", exact: true }).click();
  await expect(
    page.getByRole("heading", { level: 1, name: "设置" }),
  ).toBeVisible();
  expect(await app.close()).toBe(0);
});

test("不同数据目录的实例各自独立运行，数据互不可见", async ({ workspace }) => {
  const first = workspace();
  const second = workspace();
  const a = await first.launch();
  const b = await second.launch();
  expect(a.running && b.running).toBe(true);

  await a.page.getByRole("button", { name: "新建项目" }).click();
  const dialog = a.page.getByRole("dialog", { name: "新建项目" });
  await dialog.getByRole("textbox", { name: "项目名称" }).fill("只在甲中");
  await dialog.getByRole("button", { name: "新建项目" }).click();
  await expect(
    a.page.getByRole("listitem").filter({ hasText: "只在甲中" }),
  ).toBeVisible();
  await b.page.reload();
  await expect(b.page.getByText("还没有项目")).toBeVisible();

  expect(await b.close()).toBe(0);
  expect(a.running).toBe(true);
  expect(await a.close()).toBe(0);
});
