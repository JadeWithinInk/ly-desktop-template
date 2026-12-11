import type {
  AppInfo,
  License,
  LinkRequest,
  Mcp,
  ModuleName,
  ModuleSettings,
  PackageImport,
  ProjectModuleName,
  ProjectModuleSettings,
  Projects,
  RecoveryNotice,
  Settings,
  Tasks,
  Theme,
  TrayAutostart,
  Update,
  UpdateChannel,
  UploadStatus,
  UpdateProgress,
  WindowParams,
} from "./desktop";
import type { ProductCommands } from "./product/commands";

type Disjoint<F, P extends { [K in keyof F & keyof P]: never }> = F & P;
export type Commands = Disjoint<FrameworkCommands, ProductCommands>;

export type FrameworkCommands = {
  app_info: { result: AppInfo };
  get_settings: { result: Settings };
  set_theme: { args: { theme: Theme }; result: Settings };
  set_update_channel: { args: { channel: UpdateChannel }; result: Settings };
  set_language: { args: { language: string }; result: Settings };
  module_settings_get: {
    args: { module: ModuleName };
    result: ModuleSettings<unknown>;
  };
  module_settings_set: {
    args: { module: ModuleName; value: unknown };
    result: ModuleSettings<unknown>;
  };
  project_settings_get: {
    args: { module: ProjectModuleName };
    result: ProjectModuleSettings<unknown>;
  };
  project_settings_set: {
    args: { projectId: string; module: ProjectModuleName; value: unknown };
    result: ProjectModuleSettings<unknown>;
  };
  open_current_log: { result: null };
  log_frontend_error: {
    args: {
      kind: "render" | "error" | "rejection";
      message: string;
      stack: string | null;
      route: string | null;
    };
    result: null;
  };
  diagnostics_export: { result: string | null };
  diagnostics_upload_status: { result: UploadStatus };
  diagnostics_upload_start: {
    args: { description: string; contact: string; afterCrash: boolean };
    result: number;
  };
  diagnostics_auto_send_set: {
    args: { enabled: boolean };
    result: UploadStatus;
  };
  diagnostics_crash_dismiss: { result: UploadStatus };
  mcp_status: { result: Mcp };
  mcp_configure: { args: { enabled: boolean; port: number }; result: Mcp };
  update_check: { result: Update };
  update_install: { args: { expectedVersion: string }; result: null };
  update_progress: { result: UpdateProgress };
  license_status: { result: License };
  license_activate: {
    args: { licenseId: string; activationSecret: string };
    result: License;
  };
  license_sync: { result: License };
  tasks_list: { result: Tasks };
  tasks_cancel: { args: { id: number }; result: Tasks };
  tasks_clear: { result: Tasks };
  tray_autostart_status: { result: TrayAutostart };
  tray_autostart_set: {
    args: {
      closeToTray: boolean;
      launchAtLogin: boolean;
      startHidden: boolean;
    };
    result: TrayAutostart;
  };
  unsaved_report: { args: { dirty: boolean }; result: null };
  window_close_ack: { args: { request: number }; result: boolean };
  window_close_resolve: {
    args: { request: number; proceed: boolean };
    result: null;
  };
  window_open: {
    args: { kind: string; params: WindowParams };
    result: string;
  };
  links_take: { result: LinkRequest[] };
  webview_heartbeat: { args: { visible: boolean }; result: null };
  webview_recovery_take: { result: RecoveryNotice | null };
  projects_list: { result: Projects };
  projects_create: {
    args: { name: string; description: string };
    result: Projects;
  };
  projects_rename: {
    args: { id: string; name: string; description: string };
    result: Projects;
  };
  projects_switch: { args: { id: string }; result: Projects };
  projects_delete: { args: { id: string }; result: Projects };
  projects_copy: { args: { id: string; name: string }; result: Projects };
  projects_import: { result: Projects };
  projects_export: { args: { id: string }; result: string | null };
  projects_take_imported: { result: PackageImport[] };
};
