import type { ComponentType } from "react";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { useLocation } from "react-router-dom";
import { call, desktop, type WindowParams } from "../desktop";
import type { PageLoader } from "./lazy";

export const mainWindow = "main";
export const projectParam = "project";

// load 按需加载页面，不计入首屏；page 直接引入，随首屏打包
export type WindowPage = {
  kind: string;
  path: string;
} & (
  { load: PageLoader; page?: never } | { page: ComponentType; load?: never }
);

type ProductWindows = { windowPages?: WindowPage[] };

// 产品可选的登记文件：没有 src/product/windows.tsx 时为空，应用只有主窗口
const registered = import.meta.glob<ProductWindows>("../product/windows.tsx", {
  eager: true,
});
export const windowPages: WindowPage[] = Object.values(registered).flatMap(
  (module) => module.windowPages ?? [],
);

export const windowLabel = () =>
  desktop ? getCurrentWebviewWindow().label : mainWindow;

export const openWindow = (kind: string, params: WindowParams = {}) =>
  call("window_open", { kind, params });

export function windowParams(search: string): WindowParams {
  return Object.fromEntries(new URLSearchParams(search));
}

export function useWindowParams() {
  return windowParams(useLocation().search);
}
