import type { ProjectSettingsForm, SettingsCard } from "../app/registry";
import {
  ExampleModuleSettings,
  ExampleProjectSettingsForm,
} from "./ExampleSettings";

export const settingsCards: SettingsCard[] = [ExampleModuleSettings];
export const projectSettingsForms: ProjectSettingsForm[] = [
  ExampleProjectSettingsForm,
];
