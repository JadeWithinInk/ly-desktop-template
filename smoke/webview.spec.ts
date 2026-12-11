import { execFileSync } from "node:child_process";
import { basename } from "node:path";
import {
  appPath,
  childProcesses,
  clickDialogButton,
  closeWindowTitled,
  expect,
  invoke,
  test,
  visibleWindowTitles,
  type DesktopApp,
  type Workspace,
} from "./desktop";

const FAULT = "WebView 进程故障：渲染进程退出";
const faults = (ws: Workspace) => ws.logs().split(FAULT).length - 1;

function crashPage(app: DesktopApp) {
  void app.page
    .context()
    .newCDPSession(app.page)
    .then((session) => session.send("Page.crash"))
    .catch(() => {});
}

function killWebview(ws: Workspace, type: "renderer" | "browser") {
  const filter =
    type === "renderer"
      ? "$_.CommandLine.Contains('--type=renderer')"
      : "-not $_.CommandLine.Contains('--type=')";
  const script =
    "Get-CimInstance Win32_Process -Filter \"Name='msedgewebview2.exe'\" | " +
    `Where-Object { $_.CommandLine -and $_.CommandLine.Contains($env:SMOKE_MARKER) -and ${filter} } | ` +
    "ForEach-Object { Stop-Process -Id $_.ProcessId -Force; $_.ProcessId }";
  const killed = execFileSync(
    "powershell.exe",
    ["-NoProfile", "-Command", script],
    { env: { ...process.env, SMOKE_MARKER: ws.root }, encoding: "utf8" },
  )
    .split(/\r?\n/)
    .filter(Boolean);
  expect(killed.length).toBeGreaterThan(0);
}

async function crashAndRecover(
  ws: Workspace,
  app: DesktopApp,
  crash: () => void,
) {
  const before = faults(ws);
  crash();
  await expect.poll(() => faults(ws), { timeout: 15_000 }).toBe(before + 1);
  return app.reconnect();
}

test("渲染进程崩溃 → 写入日志、自动重新加载并提示，未保存状态复位，关窗不受阻", async ({
  workspace,
}) => {
  const ws = workspace();
  const app = await ws.launch();
  let page = app.page;
  await page.getByRole("button", { name: "新建项目" }).click();
  const dialog = page.getByRole("dialog", { name: "新建项目" });
  await dialog.getByRole("textbox", { name: "项目名称" }).fill("崩溃冒烟");
  await dialog.getByRole("button", { name: "新建项目" }).click();
  await expect(dialog).toBeHidden();
  await page
    .getByRole("navigation", { name: "应用导航" })
    .getByRole("link", { name: "工作台", exact: true })
    .click();
  const note = page.getByRole("textbox", { name: "备注" });
  await expect(note).toBeEnabled();
  await note.fill("崩溃前没保存的备注");
  await expect
    .poll(() => visibleWindowTitles(app.process.pid!))
    .toContain("*Ly Desktop");

  page = await crashAndRecover(ws, app, () => crashPage(app));
  await expect(
    page.getByText("界面意外重启，已恢复。重启前未保存的修改已丢失。"),
  ).toBeVisible();
  await expect(page.getByRole("textbox", { name: "备注" })).toHaveValue("");
  expect(visibleWindowTitles(app.process.pid!)).toContain("Ly Desktop");
  expect(visibleWindowTitles(app.process.pid!)).not.toContain("*Ly Desktop");
  expect(await invoke(page, "webview_recovery_take")).toBeNull();
  const logs = ws.logs();
  expect(logs).toContain(`${FAULT}（崩溃）`);
  expect(logs).toContain("处理：自动重新加载（60 秒内第 1 次，上限 3 次）");
  expect(logs).toContain("界面中未保存的修改已随页面丢失");

  const closing = Date.now();
  expect(await app.close()).toBe(0);
  expect(Date.now() - closing).toBeLessThan(2_500);
});

test("渲染进程反复退出 → 超过限额后停止自动重新加载并询问，关闭对话框后重新加载", async ({
  workspace,
}) => {
  const ws = workspace();
  const app = await ws.launch();
  for (let n = 1; n <= 3; n++) {
    await crashAndRecover(ws, app, () => killWebview(ws, "renderer"));
    expect(ws.logs()).toContain(`第 ${n} 次，上限 3 次`);
  }
  const prompt = "界面多次意外退出";
  killWebview(ws, "renderer");
  await expect
    .poll(() => visibleWindowTitles(app.process.pid!), { timeout: 15_000 })
    .toContain(prompt);
  expect(ws.logs()).toContain("停止自动重新加载并询问用户");
  expect(app.running).toBe(true);

  closeWindowTitled(app.process.pid!, prompt);
  const page = await app.reconnect();
  await expect(page.getByText("界面意外重启，已恢复。")).toBeVisible();
  expect(ws.logs()).toContain(`${prompt}：用户选择重新加载`);
  expect(await app.close()).toBe(0);
});

test("WebView2 浏览器进程退出 → 写入日志并询问重启或退出，关闭对话框即退出应用", async ({
  workspace,
}) => {
  const ws = workspace();
  const app = await ws.launch();
  const prompt = "界面运行环境已退出";
  killWebview(ws, "browser");
  await expect
    .poll(() => visibleWindowTitles(app.process.pid!), { timeout: 15_000 })
    .toContain(prompt);
  expect(ws.logs()).toContain("WebView 进程故障：浏览器进程退出");
  expect(ws.logs()).toContain("无法在当前窗口恢复，询问用户重启或退出");
  expect(app.running).toBe(true);

  closeWindowTitled(app.process.pid!, prompt);
  expect(await app.waitForExit()).toBe(0);
  expect(ws.logs()).toContain(`${prompt}：用户选择退出应用`);
});

test("WebView2 浏览器进程退出后选择重启应用 → 旧进程以 0 退出，新进程接管数据目录并打开窗口", async ({
  workspace,
}) => {
  const ws = workspace();
  const app = await ws.launch();
  const pid = app.process.pid!;
  const prompt = "界面运行环境已退出";
  killWebview(ws, "browser");
  await expect
    .poll(() => visibleWindowTitles(pid), { timeout: 15_000 })
    .toContain(prompt);

  clickDialogButton(pid, prompt, 1000);
  let restarted = 0;
  await expect
    .poll(() => {
      restarted =
        childProcesses(pid).find((p) => p.name === basename(appPath))?.pid ?? 0;
      return restarted;
    })
    .toBeGreaterThan(0);
  ws.adopt(restarted);
  expect(await app.waitForExit()).toBe(0);
  await expect
    .poll(() => visibleWindowTitles(restarted), { timeout: 20_000 })
    .toContain("Ly Desktop");
  const logs = ws.logs();
  expect(logs).toContain(`${prompt}：用户选择重启应用`);
  expect(logs.match(/应用启动/g)).toHaveLength(2);
  expect(logs).not.toContain("无法独占数据目录");
});
