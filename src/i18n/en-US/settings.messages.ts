import type { Translation } from "../core";
import type { settings as source } from "../zh-CN/settings.messages";

export const settings = {
  settings: {
    title: "Settings",
    appearance: "Appearance",
    theme: "Theme",
    system: "System",
    light: "Light",
    dark: "Dark",
    language: "Language",
    languageHint:
      "With System, the language follows your Windows display language. Unsupported languages fall back to Simplified Chinese. Changes take effect immediately.",
    project: {
      title: "Project settings",
      description:
        "Saved in the current project, “{name}”, and copied, exported, and imported with it. Switching projects shows that project’s settings.",
      empty:
        "No project is open. Open or create a project to change project settings.",
    },
  },
  mcp: {
    title: "Local MCP",
    description:
      "When enabled, local clients can connect to the tools registered by this app.",
    running: "Running",
    stopped: "Off",
    enable: "Enable local service",
    port: "Listening port",
    apply: "Apply settings",
  },
  license: {
    title: "License",
    local: "Local license",
    unconfigured: "Not configured",
    unactivated: "Not activated",
    valid: "Valid",
    expiring: "Expiring soon",
    expired: "Expired",
    invalid: "Invalid certificate",
    recovery: "Action required",
    id: "License ID",
    expiresAt: "Expires",
    sync: "Update license",
    secret: "Activation secret",
    activate: "Activate license",
  },
} as const satisfies Translation<typeof source>;
