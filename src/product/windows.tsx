import type { WindowPage } from "../app/windows";
import { ExampleNoteWindow } from "./ExampleNoteWindow";

// 辅助窗口的页面。kind 与 Rust 侧 WindowKind 的类型名一致，path 与其路由一致。
// 不需要辅助窗口的产品可以删除本文件。
export const windowPages: WindowPage[] = [
  { kind: "note", path: "/windows/note", page: ExampleNoteWindow },
];
