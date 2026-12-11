import { LayoutDashboard } from "lucide-react";
import { ExamplePage } from "./ExamplePage";
import type { PageModule } from "../app/registry";

export const modules: PageModule[] = [
  {
    path: "/workspace",
    title: "example.title",
    icon: LayoutDashboard,
    page: ExamplePage,
  },
];
