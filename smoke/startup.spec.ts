import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { closeWindows, expect, test, visibleWindowTitles } from "./desktop";

test("启动阶段出错 → 原因写入日志，只弹出“无法启动应用”对话框，关闭后以 1 退出", async ({
  workspace,
}) => {
  const ws = workspace();
  mkdirSync(ws.dataDir, { recursive: true });
  writeFileSync(join(ws.dataDir, "settings.json"), '{ "schema": 99 }');
  const { child, output } = ws.start();
  await expect
    .poll(() => output.join(""), { timeout: 30_000 })
    .toContain("无法启动应用：设置版本 99 高于本应用支持的版本");
  // 设置无法读取时界面语言跟随 Windows 显示语言
  await expect
    .poll(() => visibleWindowTitles(child.pid!), { timeout: 15_000 })
    .toEqual([
      expect.stringMatching(/^(无法启动应用|Unable to start the app)$/),
    ]);
  expect(ws.logs()).toMatch(
    /ERROR .*panic:.*设置版本 99 高于本应用支持的版本/s,
  );
  closeWindows(child.pid!);
  await expect.poll(() => child.exitCode, { timeout: 10_000 }).toBe(1);
});
