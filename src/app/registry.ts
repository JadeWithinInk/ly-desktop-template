import type { ComponentType } from "react";
import type { LucideIcon } from "lucide-react";
import type { Key } from "../i18n";

export interface PageModule {
  path: string;
  title: Key;
  icon: LucideIcon;
  page: ComponentType;
}
export type SettingsCard = ComponentType;
export type ProjectSettingsForm = ComponentType<{ projectId: string }>;
