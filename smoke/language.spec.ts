import type { Page } from "@playwright/test";
import { expect, test } from "./desktop";

const cjk =
  /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}\u3000-\u303f\uff00-\uffef]/u;

const nav = (page: Page, name: string) =>
  page.getByRole("navigation").getByRole("link", { name, exact: true });

const heading = (page: Page, name: string) =>
  page.getByRole("heading", { level: 1, name, exact: true });

async function untranslated(page: Page) {
  const text = await page.locator("body").innerText();
  return text
    .replaceAll("简体中文", "")
    .split("\n")
    .filter((line) => cjk.test(line));
}

test("在设置页切换到 English 立即生效；重启后主要页面与后台任务为英文", async ({
  workspace,
}) => {
  const ws = workspace();
  let app = await ws.launch();
  let page = app.page;
  await expect(heading(page, "项目")).toBeVisible();
  await nav(page, "设置").click();
  await page
    .getByRole("group", { name: "界面语言" })
    .getByRole("button", { name: "English" })
    .click();
  await expect(heading(page, "Settings")).toBeVisible();
  await expect(
    page
      .getByRole("group", { name: "Language" })
      .getByRole("button", { name: "English", pressed: true }),
  ).toBeVisible();
  expect(await app.close()).toBe(0);

  app = await ws.launch();
  page = app.page;
  await expect(heading(page, "Projects")).toBeVisible();
  await expect(page.locator("html")).toHaveAttribute("lang", "en-US");
  await expect(page.getByText("No projects yet")).toBeVisible();
  expect(await untranslated(page)).toEqual([]);

  await page.getByRole("button", { name: "New project" }).click();
  const dialog = page.getByRole("dialog", { name: "New project" });
  await dialog.getByRole("textbox", { name: "Project name" }).fill("Line A");
  await dialog.getByRole("button", { name: "New project" }).click();
  await expect(dialog).toBeHidden();

  await nav(page, "Overview").click();
  await expect(heading(page, "Overview")).toBeVisible();
  await page.getByRole("button", { name: "Generate report" }).click();
  await expect(page.getByText(/Compiling part \d of 5/).first()).toBeVisible();
  expect(await untranslated(page)).toEqual([]);

  for (const [link, title] of [
    ["Settings", "Settings"],
    ["License", "License"],
    ["About", "About"],
  ]) {
    await nav(page, link).click();
    await expect(heading(page, title)).toBeVisible();
    expect(await untranslated(page)).toEqual([]);
  }
  expect(await app.close()).toBe(0);
});
