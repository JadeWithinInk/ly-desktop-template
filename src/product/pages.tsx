import { LayoutDashboard } from "lucide-react";
import type { PageModule } from "../app/registry";

export const modules: PageModule[] = [
  {
    path: "/workspace",
    title: "example.title",
    icon: LayoutDashboard,
    load: () => import("./ExamplePage").then((m) => m.ExamplePage),
  },
];
