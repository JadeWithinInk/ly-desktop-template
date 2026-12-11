import type { ComponentType } from "react";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { useLocation } from "react-router-dom";
import { call, desktop, type WindowParams } from "../desktop";

export const mainWindow = "main";
export const projectParam = "project";

export interface WindowPage {
  kind: string;
  path: string;
  page: ComponentType;
}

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
