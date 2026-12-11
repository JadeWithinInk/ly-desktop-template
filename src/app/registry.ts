import type { ComponentType } from "react";
import type { LucideIcon } from "lucide-react";
import type { Key } from "../i18n";
import type { PageLoader } from "./lazy";

export type { PageLoader };

export type PageModule = {
  path: string;
  title: Key;
  icon: LucideIcon;
} & (
  { load: PageLoader; page?: never } | { page: ComponentType; load?: never }
);
export type SettingsCard = ComponentType;
export type ProjectSettingsForm = ComponentType<{ projectId: string }>;
