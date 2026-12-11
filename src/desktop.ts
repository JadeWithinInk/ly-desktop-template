import { invoke, isTauri } from "@tauri-apps/api/core";
import type { Commands } from "./commands";
import { currentI18n, type Text } from "./i18n";
import type {
  ProductModuleSettings,
  ProductProjectSettings,
} from "./product/types";

type Resolved = {
  [K in keyof Commands]: {
    args: Commands[K] extends { args: infer A } ? [args: A] : [];
    result: Commands[K]["result"];
  };
};
// 接口把映射结果固化为具体成员，泛型封装（如 changeProjects）才能按约束解析参数。
// eslint-disable-next-line @typescript-eslint/no-empty-object-type -- 不能改为类型别名，见上一行说明
interface Signatures extends Resolved {}
export type Command = keyof Commands;
export type CommandArgs<K extends Command> = Signatures[K]["args"];
export type CommandResult<K extends Command> = Signatures[K]["result"];
export type CommandWith<Shape> = {
  [K in Command]: Signatures[K] extends Shape ? K : never;
}[Command];

export const desktop = isTauri();
export const call = <K extends Command>(command: K, ...args: CommandArgs<K>) =>
  invoke<CommandResult<K>>(command, ...args);
/** 错误的显示文本：Rust 命令返回的文案按当前语言取词。 */
export const errorText = (error: unknown) => currentI18n().error(error);
export type { Text };

export type Theme = "system" | "light" | "dark";
export type Project = { id: string; name: string; description: string };
export type DataProblem =
  | { kind: "newer"; version: number; supported: number }
  | { kind: "damaged" | "failed"; reason: Text };
export type UnavailableProject = {
  id: string;
  name: string | null;
} & DataProblem;
export type ModuleProblem = { module: string } & DataProblem;
export type Projects = {
  projects: Project[];
  unavailable: UnavailableProject[];
  problems: Record<string, ModuleProblem[]>;
  activeId: string | null;
  openedAt: Record<string, number>;
  revision: number;
};
export const projectsChanged = "projects:changed";
export const projectsImported = "projects:imported";
export type PackageImport =
  | { status: "imported"; file: string; project: Project }
  | { status: "failed"; file: string; error: Text };
export type AppInfo = {
  name: string;
  version: string;
  commit: string;
  builtAt: string;
  dataDir: string;
  logDir: string;
};
export type PreviousRun = {
  ending: "abnormal" | "panicked";
  startedAt: string;
  version: string;
};
export type UploadStatus = {
  configured: boolean;
  problem: Text | null;
  destination: string | null;
  maxBytes: number;
  autoSend: boolean;
  sending: boolean;
  pendingCrash: PreviousRun | null;
  contents: { path: string; description: Text }[];
  excluded: Text[];
  descriptionLimit: number;
  contactLimit: number;
};
export const diagnosticsUploadModule = "diagnostics-upload";
export type Mcp = { enabled: boolean; port: number; url: string | null };
export type TrayAutostart = {
  tray: boolean;
  autostart: boolean;
  closeToTray: boolean;
  launchAtLogin: boolean;
  startHidden: boolean;
  notice: "enabledElsewhere" | "removedElsewhere" | "disabledBySystem" | null;
};
export type UpdateChannel = "stable" | "beta";
export type Update = {
  status: "unconfigured" | "current" | "available";
  version?: string;
  notes?: string;
  rollback?: boolean;
  channel?: UpdateChannel;
  channels?: UpdateChannel[];
};
export const updateProgressChanged = "updates:progress";
export type UpdateProgress = { revision: number } & (
  | { phase: "idle" }
  | {
      phase: "downloading";
      version: string;
      downloaded: number;
      total: number | null;
    }
  | { phase: "installing"; version: string }
  | { phase: "failed"; version: string; error: Text }
);
export type License = {
  state:
    | "unconfigured"
    | "unactivated"
    | "valid"
    | "expiring"
    | "expired"
    | "invalid"
    | "recovery";
  message: Text;
  configured: boolean;
  expiresAt: string | null;
  warningAt: string | null;
  licenseId: string | null;
};
export type Settings = {
  theme: Theme;
  updateChannel?: UpdateChannel;
  language?: string;
  problem?: Text | null;
};
export type ModuleSettings<T> = { value: T; problem: Text | null };
export type ModuleSettingsTable = ProductModuleSettings;
export type ModuleName = keyof ModuleSettingsTable;
export const moduleSettings = <M extends ModuleName>(module: M) =>
  call("module_settings_get", { module }) as Promise<
    ModuleSettings<ModuleSettingsTable[M]>
  >;
export const saveModuleSettings = <M extends ModuleName>(
  module: M,
  value: ModuleSettingsTable[M],
) =>
  call("module_settings_set", { module, value }) as Promise<
    ModuleSettings<ModuleSettingsTable[M]>
  >;
export type ProjectModuleSettings<T> = ModuleSettings<T> & {
  projectId: string;
};
export type ProjectSettingsTable = ProductProjectSettings;
export type ProjectModuleName = keyof ProjectSettingsTable;
export const projectSettings = <M extends ProjectModuleName>(module: M) =>
  call("project_settings_get", { module }) as Promise<
    ProjectModuleSettings<ProjectSettingsTable[M]>
  >;
export const saveProjectSettings = <M extends ProjectModuleName>(
  projectId: string,
  module: M,
  value: ProjectSettingsTable[M],
) =>
  call("project_settings_set", { projectId, module, value }) as Promise<
    ProjectModuleSettings<ProjectSettingsTable[M]>
  >;
export type TaskStatus = "running" | "succeeded" | "failed" | "cancelled";
export type Task = {
  id: number;
  title: Text;
  module: string;
  projectId: string | null;
  projectName: string | null;
  status: TaskStatus;
  progress: number | null;
  step: Text;
  message: Text | null;
  cancelRequested: boolean;
  startedAt: string;
  finishedAt: string | null;
};
export type Tasks = { tasks: Task[]; revision: number };
export const tasksChanged = "tasks:changed";
export const windowCloseRequested = "window:close-requested";
export const settingsChanged = "settings:changed";
export const linksReceived = "links:received";
export type LinkRequest = { action: string; params: Record<string, string> };
export type WindowParams = Record<string, string>;
export type CloseRequest = { request: number };
export type RecoveryNotice = {
  reason: "crashed" | "unresponsive";
  lostUnsaved: boolean;
};
