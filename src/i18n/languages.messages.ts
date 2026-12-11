import type { Locale } from "./locales";

// 语言选项以该语言自身的写法显示，不随界面语言翻译。
export const languageNames = {
  "zh-CN": "简体中文",
  "en-US": "English",
} as const satisfies Record<Locale, string>;
