import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import {
  clickDialogButton,
  expect,
  invoke,
  test,
  visibleWindowTitles,
  windowState,
  type Workspace,
} from "./desktop";

const FEATURES_VARIABLE = "LY_DESKTOP_TRAY_AUTOSTART";
const IDOK = 1;

const settings = (ws: Workspace) =>
  JSON.parse(readFileSync(join(ws.dataDir, "settings.json"), "utf8"));

test("开启关闭时最小化到托盘 → 关窗只隐藏、不询问保存且首次提示一次，再次启动恢复窗口与未保存的修改", async ({
  workspace,
}) => {
  const ws = workspace();
  ws.variables[FEATURES_VARIABLE] = "tray";
  const app = await ws.launch();
  const page = app.page;
  const pid = app.process.pid!;
  const nav = (name: string) =>
    page
      .getByRole("navigation", { name: "应用导航" })
      .getByRole("link", { name, exact: true });

  await nav("设置").click();
  const closeToTray = page.getByRole("checkbox", {
    name: "关闭窗口时最小化到托盘",
  });
  await closeToTray.click();
  await expect(closeToTray).toBeChecked();
  expect(settings(ws).closeToTray).toBe(true);

  await nav("项目").click();
  await page.getByRole("button", { name: "新建项目" }).click();
  const dialog = page.getByRole("dialog", { name: "新建项目" });
  await dialog.getByRole("textbox", { name: "项目名称" }).fill("托盘冒烟");
  await dialog.getByRole("button", { name: "新建项目" }).click();
  await expect(dialog).toBeHidden();
  await nav("工作台").click();
  const note = page.getByRole("textbox", { name: "备注" });
  await expect(note).toBeEnabled();
  await note.fill("隐藏到托盘时保留的备注");
  await expect(page.getByText("未保存", { exact: true })).toBeVisible();

  await page.getByRole("button", { name: "关闭窗口" }).click();
  await expect.poll(() => windowState(page, "is_visible")).toBe(false);
  await expect.poll(() => visibleWindowTitles(pid)).toEqual(["Ly Desktop"]);
  expect(app.running).toBe(true);
  await expect(
    page.getByRole("dialog", { name: "关闭前保存修改？" }),
  ).toBeHidden();
  expect(settings(ws).trayHintShown).toBe(true);
  clickDialogButton(pid, "Ly Desktop", IDOK);
  await expect.poll(() => visibleWindowTitles(pid)).toEqual([]);

  expect(await ws.launchAgain()).toBe(0);
  await expect.poll(() => windowState(page, "is_visible")).toBe(true);
  await expect(note).toHaveValue("隐藏到托盘时保留的备注");
  await expect(page.getByText("未保存", { exact: true })).toBeVisible();

  await page.getByRole("button", { name: "关闭窗口" }).click();
  await expect.poll(() => windowState(page, "is_visible")).toBe(false);
  await new Promise((done) => setTimeout(done, 1000));
  expect(visibleWindowTitles(pid), "提示只出现一次").toEqual([]);
  expect(app.running).toBe(true);
  expect(ws.logs()).toContain("主窗口已隐藏到托盘");

  expect(await ws.launchAgain()).toBe(0);
  await expect.poll(() => windowState(page, "is_visible")).toBe(true);
  await invoke(page, "tray_autostart_set", {
    closeToTray: false,
    launchAtLogin: false,
    startHidden: false,
  });
  await page.getByRole("button", { name: "关闭窗口" }).click();
  const prompt = page.getByRole("dialog", { name: "关闭前保存修改？" });
  await expect(prompt).toBeVisible();
  await prompt.getByRole("button", { name: "保存", exact: true }).click();
  expect(await app.waitForExit()).toBe(0);
});

test("由开机自启动拉起且选择了启动时最小化到托盘 → 窗口不显示，再次启动时出现", async ({
  workspace,
}) => {
  const ws = workspace();
  ws.variables[FEATURES_VARIABLE] = "tray,autostart";
  mkdirSync(ws.dataDir, { recursive: true });
  writeFileSync(
    join(ws.dataDir, "settings.json"),
    JSON.stringify({ schema: 2, startHidden: true, modules: {} }),
  );
  const app = await ws.launch(["--autostart"]);
  const page = app.page;
  expect(await windowState(page, "is_visible")).toBe(false);
  expect(visibleWindowTitles(app.process.pid!)).toEqual([]);

  expect(await ws.launchAgain()).toBe(0);
  await expect.poll(() => windowState(page, "is_visible")).toBe(true);
  await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
  expect(await app.close()).toBe(0);
});

test("隐藏到托盘时辅助窗口保留且不询问；关闭到托盘关闭后，关主窗口先在备注窗口询问", async ({
  workspace,
}) => {
  const ws = workspace();
  ws.variables[FEATURES_VARIABLE] = "tray";
  const app = await ws.launch();
  const page = app.page;
  const pid = app.process.pid!;
  await invoke(page, "tray_autostart_set", {
    closeToTray: true,
    launchAtLogin: false,
    startHidden: false,
  });
  await page.getByRole("button", { name: "新建项目" }).first().click();
  const dialog = page.getByRole("dialog", { name: "新建项目" });
  await dialog.getByRole("textbox", { name: "项目名称" }).fill("托盘多窗口");
  await dialog.getByRole("button", { name: "新建项目" }).click();
  await expect(dialog).toBeHidden();
  await page
    .getByRole("navigation", { name: "应用导航" })
    .getByRole("link", { name: "工作台", exact: true })
    .click();
  await page.getByRole("button", { name: "在新窗口中打开" }).click();
  const note = await app.auxiliary("/windows/note");
  const field = note.getByRole("textbox", { name: "备注" });
  await expect(field).toBeEnabled();
  await field.fill("主窗口隐藏时仍在编辑");

  await page.getByRole("button", { name: "关闭窗口" }).click();
  await expect.poll(() => windowState(page, "is_visible")).toBe(false);
  await expect
    .poll(() => visibleWindowTitles(pid).sort())
    .toEqual(["*项目备注 - 托盘多窗口", "Ly Desktop"]);
  clickDialogButton(pid, "Ly Desktop", IDOK);
  await expect
    .poll(() => visibleWindowTitles(pid))
    .toEqual(["*项目备注 - 托盘多窗口"]);
  expect(app.pages()).toHaveLength(2);
  await expect(field).toHaveValue("主窗口隐藏时仍在编辑");
  await expect(
    note.getByRole("dialog", { name: "关闭前保存修改？" }),
  ).toBeHidden();

  expect(await ws.launchAgain()).toBe(0);
  await expect.poll(() => windowState(page, "is_visible")).toBe(true);
  await invoke(page, "tray_autostart_set", {
    closeToTray: false,
    launchAtLogin: false,
    startHidden: false,
  });
  await page.getByRole("button", { name: "关闭窗口" }).click();
  const prompt = note.getByRole("dialog", { name: "关闭前保存修改？" });
  await expect(prompt).toBeVisible();
  await prompt.getByRole("button", { name: "不保存" }).click();
  expect(await app.waitForExit()).toBe(0);
});
