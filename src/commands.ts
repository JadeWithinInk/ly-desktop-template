import type {
  AppInfo,
  License,
  Mcp,
  Projects,
  Theme,
  Update,
} from "./desktop";

export type Commands = {
  app_info: { result: AppInfo };
  get_settings: { result: { theme: Theme } };
  set_theme: { args: { theme: Theme }; result: { theme: Theme } };
  open_current_log: { result: null };
  mcp_status: { result: Mcp };
  mcp_configure: { args: { enabled: boolean; port: number }; result: Mcp };
  update_check: { result: Update };
  update_install: { args: { expectedVersion: string }; result: null };
  license_status: { result: License };
  license_activate: {
    args: { licenseId: string; activationSecret: string };
    result: License;
  };
  license_sync: { result: License };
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
};
