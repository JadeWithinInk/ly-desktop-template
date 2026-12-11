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
  tray: {
    title: "Background and startup",
    description:
      "Keep running in the notification area after the window is closed, or start automatically when you sign in to Windows.",
    closeToTray: "Minimize to tray when closing the window",
    closeToTrayHint:
      "When on, the close button only hides the window and background tasks keep running. Click the tray icon to restore the window, or right-click it and choose “Quit” to exit completely.",
    launchAtLogin: "Start automatically when I sign in to Windows",
    startHidden: "Start minimized to tray",
    startHiddenHint:
      "Applies only when the app starts automatically at sign-in. Opening the app yourself still shows the window.",
    enabledElsewhere:
      "Start at sign-in was turned on outside the app (for example, by reinstalling or another tool). Settings were updated to match.",
    removedElsewhere:
      "The startup entry was removed outside the app. Settings were updated to Off.",
    disabledBySystem:
      "Start at sign-in was disabled under Startup apps in Task Manager or Windows Settings. Settings were updated to Off; turning it on here also re-enables it in Windows.",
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
