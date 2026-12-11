import frameworkZhCN from "../../src-tauri/src/i18n/zh-CN.json";
import frameworkEnUS from "../../src-tauri/src/i18n/en-US.json";
import productZhCN from "../../src-tauri/src/product/messages/zh-CN.json";
import productEnUS from "../../src-tauri/src/product/messages/en-US.json";
import type { BackendMessages } from "./core";
import type { Locale } from "./locales";

// Rust 产出的文案：与 src-tauri/src/i18n/mod.rs 读取同一批 JSON 消息表。
export const backendMessages = {
  "zh-CN": { ...frameworkZhCN, ...productZhCN },
  "en-US": { ...frameworkEnUS, ...productEnUS },
} satisfies Record<Locale, BackendMessages>;
