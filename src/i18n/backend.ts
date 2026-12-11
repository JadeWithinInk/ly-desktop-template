import framework from "../../src-tauri/src/i18n/zh-CN.json";
import product from "../../src-tauri/src/product/messages/zh-CN.json";
import type { BackendMessages } from "./core";

// Rust 产出的文案：与 src-tauri/src/i18n/mod.rs 读取同一批 JSON 消息表。其他语言随各自的语言包加载。
export const sourceBackend = {
  ...framework,
  ...product,
} satisfies BackendMessages;
