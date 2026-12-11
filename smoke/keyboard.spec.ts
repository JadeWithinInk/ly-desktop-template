import type { Locator, Page } from "@playwright/test";
import { expect, test } from "./desktop";

const heading = (page: Page, name: string) =>
  page.getByRole("heading", { level: 1, name, exact: true });

async function tabTo(page: Page, target: Locator, limit = 40) {
  for (let i = 0; i < limit; i++) {
    if (await target.evaluate((el) => el === document.activeElement)) return;
    await page.keyboard.press("Tab");
  }
  throw new Error(`按 ${limit} 次 Tab 仍未到达目标元素`);
}

async function createProject(page: Page, name: string) {
  const create = page.getByRole("button", { name: "新建项目" });
  await tabTo(page, create);
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("dialog", { name: "新建项目" });
  await expect(dialog.getByRole("textbox", { name: "项目名称" })).toBeFocused();
  await page.keyboard.type(name);
  await page.keyboard.press("Enter");
  await expect(dialog).toBeHidden();
  await expect(create).toBeFocused();
  await expect(
    page.getByRole("listitem").filter({ hasText: name }),
  ).toBeVisible();
}

test("只用键盘：跳到主内容、新建两个项目、切换项目、打开设置与快捷键一览", async ({
  workspace,
}) => {
  const app = await workspace().launch();
  const { page } = app;
  await expect(heading(page, "项目")).toBeVisible();

  await page.keyboard.press("Tab");
  const skip = page.getByRole("link", { name: "跳到主内容" });
  await expect(skip).toBeFocused();
  await expect(skip).toBeInViewport();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("main")).toBeFocused();

  await createProject(page, "键盘项目甲");
  await createProject(page, "键盘项目乙");
  const current = page.getByRole("combobox", { name: "当前项目" });
  await expect(current).toContainText("键盘项目甲");

  await page.keyboard.press("Control+K");
  const switcher = page.getByRole("dialog", { name: "切换项目" });
  await expect(
    switcher.getByRole("textbox", { name: "搜索项目" }),
  ).toBeFocused();
  await page.keyboard.type("乙");
  await page.keyboard.press("Enter");
  await expect(switcher).toBeHidden();
  await expect(heading(page, "工作台")).toBeVisible();
  await expect(current).toContainText("键盘项目乙");

  await page.keyboard.press("Control+,");
  await expect(heading(page, "设置")).toBeVisible();
  await expect(page.getByRole("main")).toBeFocused();
  const light = page
    .getByRole("group", { name: "主题" })
    .getByRole("button", { name: "浅色" });
  await tabTo(page, light);
  await page.keyboard.press("Space");
  await expect(light).toHaveAttribute("aria-pressed", "true");

  await page.keyboard.press("F1");
  const help = page.getByRole("dialog", { name: "快捷键一览" });
  await expect(help.getByRole("table", { name: "全局" })).toContainText(
    "打开设置",
  );
  await page.keyboard.press("Escape");
  await expect(help).toBeHidden();
  await expect(light).toBeFocused();

  expect(await app.close()).toBe(0);
});
