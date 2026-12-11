import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import {
  chromium,
  expect,
  test as base,
  type Browser,
  type Page,
  type TestInfo,
} from "@playwright/test";

export const repo = resolve(import.meta.dirname, "..");
const cargoPackage = /^name\s*=\s*"([^"]+)"/m.exec(
  readFileSync(join(repo, "src-tauri", "Cargo.toml"), "utf8"),
)![1];
const targetDir = process.env.CARGO_TARGET_DIR
  ? resolve(process.env.CARGO_TARGET_DIR)
  : join(repo, "src-tauri", "target");
export const appPath = join(targetDir, "debug", `${cargoPackage}.exe`);
const tauriConfig = JSON.parse(
  readFileSync(join(repo, "src-tauri", "tauri.conf.json"), "utf8"),
);
export const appVersion: string = tauriConfig.version;
// 协议链接的 scheme；产品删除 plugins.deep-link 时为 undefined
export const linkScheme: string | undefined =
  tauriConfig.plugins?.["deep-link"]?.desktop?.schemes?.[0];

const DATA_DIR_VARIABLE = "LY_DESKTOP_DATA_DIR";
const BROWSER_ARGS_VARIABLE = "LY_DESKTOP_BROWSER_ARGS";
const STARTUP_TIMEOUT = 30_000;
const EXIT_TIMEOUT = 15_000;

const delay = (ms: number) => new Promise((done) => setTimeout(done, ms));

async function until<T>(
  probe: () => T | undefined | Promise<T | undefined>,
  timeout: number,
  what: string,
): Promise<T> {
  const deadline = Date.now() + timeout;
  for (;;) {
    const value = await probe();
    if (value !== undefined) return value;
    if (Date.now() > deadline) throw new Error(`等待超时：${what}`);
    await delay(100);
  }
}

function exitOf(child: ChildProcess) {
  return new Promise<number | null>((done) => {
    if (child.exitCode !== null || child.signalCode !== null)
      done(child.exitCode);
    else child.once("exit", (code) => done(code));
  });
}

function killTree(pid: number | undefined) {
  if (pid === undefined) return;
  try {
    execFileSync("taskkill", ["/PID", String(pid), "/T", "/F"], {
      stdio: "ignore",
    });
  } catch {
    // 进程已退出
  }
}

function killWebviewProcesses(marker: string) {
  const script =
    "Get-CimInstance Win32_Process -Filter \"Name='msedgewebview2.exe'\" | " +
    "Where-Object { $_.CommandLine -and $_.CommandLine.Contains($env:SMOKE_MARKER) } | " +
    "ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }";
  try {
    execFileSync("powershell.exe", ["-NoProfile", "-Command", script], {
      env: { ...process.env, SMOKE_MARKER: marker },
      stdio: "ignore",
    });
  } catch {
    // 尽力清理
  }
}

function webviewProcesses(marker: string) {
  const script =
    "[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false; " +
    "Get-CimInstance Win32_Process -Filter \"Name='msedgewebview2.exe'\" | " +
    "Where-Object { $_.CommandLine -and $_.CommandLine.Contains($env:SMOKE_MARKER) } | " +
    "ForEach-Object { $_.CommandLine }";
  return execFileSync("powershell.exe", ["-NoProfile", "-Command", script], {
    env: { ...process.env, SMOKE_MARKER: marker },
    encoding: "utf8",
  })
    .split(/\r?\n/)
    .filter(Boolean);
}

type Invoke = (command: string, args?: object) => Promise<unknown>;

export function invoke<T>(page: Page, command: string, args?: object) {
  return page.evaluate(
    ([command, args]) =>
      (
        window as unknown as { __TAURI_INTERNALS__: { invoke: Invoke } }
      ).__TAURI_INTERNALS__.invoke(command, args),
    [command, args] as const,
  ) as Promise<T>;
}

export const windowState = (page: Page, query: "is_visible" | "is_minimized") =>
  invoke<boolean>(page, `plugin:window|${query}`, { label: "main" });

const WINDOW_TITLES = `
Add-Type @"
using System; using System.Text; using System.Runtime.InteropServices;
public static class SmokeWindows {
  public delegate bool Visit(IntPtr window, IntPtr data);
  [DllImport("user32.dll")] public static extern bool EnumWindows(Visit visit, IntPtr data);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr window, StringBuilder text, int size);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr wParam, IntPtr lParam);
}
"@
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false
$target = [uint32]$env:SMOKE_PID
[SmokeWindows]::EnumWindows({ param($window, $data)
  $owner = [uint32]0
  [void][SmokeWindows]::GetWindowThreadProcessId($window, [ref]$owner)
  if ($owner -eq $target -and [SmokeWindows]::IsWindowVisible($window)) {
    $text = New-Object System.Text.StringBuilder 256
    [void][SmokeWindows]::GetWindowText($window, $text, 256)
    [Console]::Out.WriteLine($text.ToString())
    if ($env:SMOKE_MESSAGE -and (-not $env:SMOKE_TITLE -or $env:SMOKE_TITLE -eq $text.ToString())) { [void][SmokeWindows]::PostMessage($window, [uint32]$env:SMOKE_MESSAGE, [IntPtr][int]$env:SMOKE_WPARAM, [IntPtr]::Zero) }
  }
  $true
}, [IntPtr]::Zero) | Out-Null
`;

const WM_CLOSE = 0x10;
const TDM_CLICK_BUTTON = 0x400 + 102;

function windows(
  pid: number,
  message?: { id: number; wParam: number },
  title?: string,
) {
  const env: NodeJS.ProcessEnv = { ...process.env, SMOKE_PID: String(pid) };
  if (message) {
    env.SMOKE_MESSAGE = String(message.id);
    env.SMOKE_WPARAM = String(message.wParam);
  }
  if (title) env.SMOKE_TITLE = title;
  return execFileSync(
    "powershell.exe",
    ["-NoProfile", "-Command", WINDOW_TITLES],
    { env, encoding: "utf8" },
  )
    .split(/\r?\n/)
    .filter(Boolean);
}

export const visibleWindowTitles = (pid: number) => windows(pid);
export const closeWindows = (pid: number) =>
  windows(pid, { id: WM_CLOSE, wParam: 0 });
// 只向指定标题的窗口发送 WM_CLOSE。closeWindows 会连同事件循环的隐藏目标窗口一起关闭，此后应用内跨线程的窗口操作全部失败，只适合直接结束应用
export const closeWindowTitled = (pid: number, title: string) =>
  windows(pid, { id: WM_CLOSE, wParam: 0 }, title);
// 点击原生任务对话框（rfd 的 MessageDialog）上的按钮。rfd 为自定义按钮分配的编号：两个按钮时依次为 1000、1001，三个按钮时依次为 1004、1008、1001
export const clickDialogButton = (pid: number, title: string, button: number) =>
  windows(pid, { id: TDM_CLICK_BUTTON, wParam: button }, title);

export function childProcesses(pid: number) {
  return execFileSync(
    "powershell.exe",
    [
      "-NoProfile",
      "-Command",
      'Get-CimInstance Win32_Process -Filter "ParentProcessId=$env:SMOKE_PID" | ForEach-Object { "$($_.ProcessId) $($_.Name)" }',
    ],
    { env: { ...process.env, SMOKE_PID: String(pid) }, encoding: "utf8" },
  )
    .split(/\r?\n/)
    .filter(Boolean)
    .map((line) => {
      const [id, ...name] = line.split(" ");
      return { pid: Number(id), name: name.join(" ") };
    });
}

async function connect(endpoint: string, timeout: number) {
  const browser = await chromium.connectOverCDP(endpoint);
  try {
    // 主窗口的页面：启动参数中的协议链接可能同时打开辅助窗口，按地址片段区分
    const page = await until(
      () =>
        browser
          .contexts()[0]
          ?.pages()
          .find((p) => !p.url().includes("#/windows/")),
      timeout,
      "应用页面",
    );
    await page.waitForFunction(() => "__TAURI_INTERNALS__" in window, null, {
      timeout,
    });
    return { browser, page };
  } catch (error) {
    await browser.close().catch(() => {});
    throw error;
  }
}

export class DesktopApp {
  readonly exited: Promise<number | null>;
  private readonly stale: Browser[] = [];
  constructor(
    readonly process: ChildProcess,
    public browser: Browser,
    public page: Page,
    readonly output: string[],
    private readonly endpoint: string,
  ) {
    this.exited = exitOf(process);
  }

  // 渲染进程崩溃后 Playwright 的页面对象不再可用，界面重新加载后需要重新连接
  async reconnect(timeout = STARTUP_TIMEOUT) {
    const deadline = Date.now() + timeout;
    for (;;) {
      try {
        const { browser, page } = await connect(this.endpoint, 3_000);
        this.stale.push(this.browser);
        this.browser = browser;
        this.page = page;
        return page;
      } catch (error) {
        if (Date.now() > deadline) throw error;
      }
    }
  }

  pages() {
    return this.browser.contexts().flatMap((c) => c.pages());
  }

  // 等待地址片段以 route 开头的辅助窗口页面出现
  async auxiliary(route: string, timeout = STARTUP_TIMEOUT) {
    const page = await until(
      () =>
        this.pages().find((p) => new URL(p.url()).hash.startsWith(`#${route}`)),
      timeout,
      `辅助窗口 ${route}`,
    );
    await page.waitForFunction(() => "__TAURI_INTERNALS__" in window, null, {
      timeout,
    });
    return page;
  }

  async disconnect() {
    for (const browser of [...this.stale, this.browser])
      await browser.close().catch(() => {});
  }

  get running() {
    return this.process.exitCode === null && this.process.signalCode === null;
  }

  async waitForExit(timeout = EXIT_TIMEOUT) {
    const code = await Promise.race([this.exited, delay(timeout)]);
    if (this.running) throw new Error(`应用在 ${timeout} 毫秒内没有退出`);
    return code;
  }

  async close() {
    await this.page
      .getByRole("button", { name: /^(关闭窗口|Close window)$/ })
      .click();
    return this.waitForExit();
  }
}

export class Workspace {
  readonly dataDir: string;
  // 额外的环境变量，例如用 LY_DESKTOP_TRAY_AUTOSTART 在调试版中开启托盘
  readonly variables: Record<string, string> = {};
  private readonly webviewDir: string;
  private readonly apps: DesktopApp[] = [];
  private readonly others: { child: ChildProcess; output: string[] }[] = [];
  private readonly adopted: number[] = [];

  constructor(readonly root: string) {
    this.dataDir = join(root, "data");
    this.webviewDir = join(root, "webview");
    mkdirSync(this.webviewDir, { recursive: true });
    this.useLanguage("zh-CN");
  }

  /** 界面语言默认跟随 Windows 显示语言；冒烟测试按中文文本定位元素，固定为简体中文，与运行机器的语言无关。 */
  useLanguage(language: string) {
    mkdirSync(this.dataDir, { recursive: true });
    writeFileSync(
      join(this.dataDir, "settings.json"),
      JSON.stringify({ schema: 2, language }),
    );
  }

  private env(debugging: boolean) {
    const env: NodeJS.ProcessEnv = {
      ...process.env,
      [DATA_DIR_VARIABLE]: this.dataDir,
      WEBVIEW2_USER_DATA_FOLDER: this.webviewDir,
      ...this.variables,
    };
    delete env.WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS;
    delete env[BROWSER_ARGS_VARIABLE];
    if (debugging) env[BROWSER_ARGS_VARIABLE] = "--remote-debugging-port=0";
    return env;
  }

  private get browserDir() {
    return join(this.webviewDir, "EBWebView");
  }

  async launch(args: string[] = []): Promise<DesktopApp> {
    if (!existsSync(appPath))
      throw new Error(`找不到 ${appPath}，请先运行 pnpm smoke 构建调试版`);
    await until(
      () => (existsSync(join(this.browserDir, "lockfile")) ? undefined : true),
      EXIT_TIMEOUT,
      "上一次启动的 WebView2 进程退出",
    );
    const portFile = join(this.browserDir, "DevToolsActivePort");
    rmSync(portFile, { force: true });
    const child = spawn(appPath, args, {
      env: this.env(true),
      stdio: ["ignore", "pipe", "pipe"],
    });
    const output: string[] = [];
    child.stdout?.on("data", (chunk) => output.push(String(chunk)));
    child.stderr?.on("data", (chunk) => output.push(String(chunk)));
    try {
      const port = await until(
        () => {
          if (child.exitCode !== null)
            throw new Error(`应用启动后立即退出：${child.exitCode}`);
          if (!existsSync(portFile)) return undefined;
          try {
            return (
              readFileSync(portFile, "utf8").split(/\r?\n/)[0] || undefined
            );
          } catch (error) {
            const code = (error as NodeJS.ErrnoException).code;
            if (code === "EBUSY" || code === "EPERM" || code === "ENOENT")
              return undefined;
            throw error;
          }
        },
        STARTUP_TIMEOUT,
        "WebView2 调试端口",
      );
      const endpoint = `http://127.0.0.1:${port}`;
      const { browser, page } = await connect(endpoint, STARTUP_TIMEOUT);
      const app = new DesktopApp(child, browser, page, output, endpoint);
      this.apps.push(app);
      await page.waitForFunction(() => "__TAURI_INTERNALS__" in window, null, {
        timeout: STARTUP_TIMEOUT,
      });
      const info = await invoke<{ dataDir: string }>(page, "app_info");
      if (resolve(info.dataDir).toLowerCase() !== this.dataDir.toLowerCase())
        throw new Error(`应用没有使用临时数据目录：${info.dataDir}`);
      return app;
    } catch (error) {
      const state = this.launchState(child, output);
      killTree(child.pid);
      throw new Error(`${(error as Error).message}\n${state}`, {
        cause: error,
      });
    }
  }

  private launchState(child: ChildProcess, output: string[]) {
    const attempt = <T>(read: () => T) => {
      try {
        return read();
      } catch (error) {
        return `读取失败：${(error as Error).message}`;
      }
    };
    const files = attempt(() =>
      (readdirSync(this.webviewDir, { recursive: true }) as string[])
        .filter((name) => name.split(/[\\/]/).length <= 2)
        .join("、"),
    );
    const titles = attempt(() =>
      child.pid === undefined || child.exitCode !== null
        ? "进程已退出"
        : visibleWindowTitles(child.pid).join("、"),
    );
    const processes = attempt(() => {
      const all = webviewProcesses(this.root);
      const browser = all.find((line) => !line.includes("--type="));
      return `${all.length} 个，主进程命令行：${browser ?? "无"}`;
    });
    return [
      `可见窗口：${titles || "无"}`,
      `WebView2 数据目录：${files || "空"}`,
      `WebView2 进程：${processes}`,
      `进程输出：${output.join("").trim() || "无"}`,
      `日志：${attempt(() => this.logs()).trim() || "无"}`,
    ].join("\n");
  }

  // 应用自行重启出的进程不是夹具启动的，登记后在用例结束时一并结束
  adopt(pid: number) {
    this.adopted.push(pid);
  }

  start(args: string[] = []) {
    const child = spawn(appPath, args, {
      env: this.env(false),
      stdio: ["ignore", "pipe", "pipe"],
    });
    const output: string[] = [];
    child.stdout?.on("data", (chunk) => output.push(String(chunk)));
    child.stderr?.on("data", (chunk) => output.push(String(chunk)));
    this.others.push({ child, output });
    return { child, output };
  }

  async launchAgain(args: string[] = [], timeout = EXIT_TIMEOUT) {
    const { child } = this.start(args);
    const code = await Promise.race([exitOf(child), delay(timeout)]);
    if (child.exitCode === null) throw new Error("再次启动的进程没有退出");
    return code;
  }

  logs() {
    const dir = join(this.dataDir, "logs");
    if (!existsSync(dir)) return "";
    return readdirSync(dir)
      .sort()
      .map((name) => readFileSync(join(dir, name), "utf8"))
      .join("\n");
  }

  async collect(testInfo: TestInfo, name: string) {
    const save = async (file: string, body: string | Buffer) => {
      const path = testInfo.outputPath(`${name}-${file}`);
      writeFileSync(path, body);
      await testInfo.attach(`${name}-${file}`, { path });
    };
    for (const [index, app] of this.apps.entries()) {
      if (app.running && !app.page.isClosed()) {
        const shot = await app.page.screenshot().catch(() => null);
        if (shot) await save(`窗口${index + 1}.png`, shot);
      }
      if (app.output.length)
        await save(`输出${index + 1}.txt`, app.output.join(""));
    }
    for (const [index, other] of this.others.entries())
      if (other.output.length)
        await save(`其他进程输出${index + 1}.txt`, other.output.join(""));
    const logs = this.logs();
    if (logs) await save("日志.txt", logs);
  }

  async dispose() {
    for (const app of this.apps) {
      await app.disconnect();
      if (app.running) killTree(app.process.pid);
    }
    for (const { child } of this.others)
      if (child.exitCode === null) killTree(child.pid);
    for (const pid of this.adopted) killTree(pid);
    killWebviewProcesses(this.root);
    rmSync(this.root, {
      recursive: true,
      force: true,
      maxRetries: 20,
      retryDelay: 250,
    });
  }
}

export const test = base.extend<{
  workspace: () => Workspace;
}>({
  // eslint-disable-next-line no-empty-pattern -- Playwright 要求以解构形式声明夹具依赖
  workspace: async ({}, provide, testInfo) => {
    const created: Workspace[] = [];
    await provide(() => {
      const workspace = new Workspace(
        mkdtempSync(join(tmpdir(), "ly-desktop-smoke-")),
      );
      created.push(workspace);
      return workspace;
    });
    const failed = testInfo.status !== testInfo.expectedStatus;
    for (const [index, workspace] of created.entries()) {
      if (failed) await workspace.collect(testInfo, `工作区${index + 1}`);
      await workspace.dispose();
    }
  },
});

export { expect };
