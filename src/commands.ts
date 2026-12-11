import type {
  AppInfo,
  License,
  ExampleNote,
  Mcp,
  ModuleName,
  ModuleSettings,
  PackageImport,
  ProjectModuleName,
  ProjectModuleSettings,
  Projects,
  Settings,
  Tasks,
  Theme,
  Update,
  UploadStatus,
  UpdateProgress,
} from "./desktop";

export type Commands = {
  app_info: { result: AppInfo };
  get_settings: { result: Settings };
  set_theme: { args: { theme: Theme }; result: Settings };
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
  example_note_read: { result: ExampleNote | null };
  example_note_write: {
    args: { projectId: string; text: string };
    result: ExampleNote;
  };
  example_report_start: { args: { projectId: string }; result: number };
  tasks_list: { result: Tasks };
  tasks_cancel: { args: { id: number }; result: Tasks };
  tasks_clear: { result: Tasks };
  unsaved_report: { args: { dirty: boolean }; result: null };
  window_close_ack: { args: { request: number }; result: boolean };
  window_close_resolve: {
    args: { request: number; proceed: boolean };
    result: null;
  };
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
