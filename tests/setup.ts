import { afterEach } from "vitest";

// 现有测试按简体中文可见文本定位元素：默认让系统语言为中文，英文界面的测试显式指定。
Object.defineProperty(Navigator.prototype, "languages", {
  configurable: true,
  get: () => ["zh-CN"],
});

afterEach(() => {
  try {
    localStorage.clear();
  } catch {
    // jsdom 之外的环境没有 localStorage
  }
});
