import type { ComponentType } from "react";
import { LayoutDashboard, type LucideIcon } from "lucide-react";
import { ExamplePage } from "../pages/ExamplePage";
import type { Key } from "../i18n";

export interface PageModule {
  path: string;
  title: Key;
  icon: LucideIcon;
  page: ComponentType;
}
export const modules: PageModule[] = [
  {
    path: "/workspace",
    title: "example.title",
    icon: LayoutDashboard,
    page: ExamplePage,
  },
];
