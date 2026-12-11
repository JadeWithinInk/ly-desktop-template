import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { act, cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import "@testing-library/jest-dom/vitest";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { Suspense, type ReactNode } from "react";

let lazy: typeof import("../src/app/lazy");
let ErrorBoundary: typeof import("../src/layout/ErrorBoundary").ErrorBoundary;
let I18nProvider: typeof import("../src/i18n").I18nProvider;
beforeAll(async () => {
  vi.stubGlobal("isTauri", true);
  lazy = await import("../src/app/lazy");
  ({ ErrorBoundary } = await import("../src/layout/ErrorBoundary"));
  ({ I18nProvider } = await import("../src/i18n"));
});
afterEach(() => {
  cleanup();
  clearMocks();
});

const Report = () => <h1>示例报告</h1>;

function Host({ children }: { children: ReactNode }) {
  return (
    <I18nProvider locale="zh-CN">
      <ErrorBoundary>
        <Suspense fallback={<lazy.PageFallback />}>{children}</Suspense>
      </ErrorBoundary>
    </I18nProvider>
  );
}

const show = (page: ReactNode) =>
  act(async () => {
    render(<Host>{page}</Host>);
  });

test("页面文件加载失败 → 提示加载失败并上报，重试后显示页面", async () => {
  const logged: Record<string, unknown>[] = [];
  mockIPC((command, payload) => {
    if (command === "log_frontend_error")
      logged.push(payload as Record<string, unknown>);
    return null;
  });
  vi.spyOn(console, "error").mockImplementation(() => {});
  const load = vi
    .fn<() => Promise<typeof Report>>()
    .mockRejectedValueOnce(
      new TypeError("Failed to fetch dynamically imported module"),
    )
    .mockResolvedValueOnce(Report);
  const Page = lazy.lazyPage(load);
  const user = userEvent.setup();
  await show(<Page />);

  expect(await screen.findByText("页面加载失败")).toBeVisible();
  expect(screen.getByRole("alert")).toHaveTextContent("页面文件未能载入");
  expect(logged).toEqual([
    expect.objectContaining({
      kind: "render",
      message: "Failed to fetch dynamically imported module",
      stack: expect.stringContaining("PageLoadError"),
    }),
  ]);

  await user.click(screen.getByRole("button", { name: "重试" }));
  expect(
    await screen.findByRole("heading", { name: "示例报告" }),
  ).toBeVisible();
  expect(load).toHaveBeenCalledTimes(2);
  vi.mocked(console.error).mockRestore();
});

test("已预取的页面 → 直接显示，不出现加载提示", async () => {
  const Page = lazy.lazyPage(async () => ({ default: Report }));
  await Page.preload();
  await show(<Page />);
  expect(screen.getByRole("heading", { name: "示例报告" })).toBeVisible();
  expect(screen.queryByRole("status")).toBeNull();
});

test("加载较慢 → 短暂延迟后显示加载提示", async () => {
  let resolve!: (page: typeof Report) => void;
  const Page = lazy.lazyPage(
    () => new Promise<typeof Report>((r) => (resolve = r)),
  );
  await show(<Page />);
  expect(screen.queryByRole("status")).toBeNull();
  expect(await screen.findByRole("status")).toHaveTextContent("正在加载页面");
  resolve(Report);
  expect(
    await screen.findByRole("heading", { name: "示例报告" }),
  ).toBeVisible();
});
