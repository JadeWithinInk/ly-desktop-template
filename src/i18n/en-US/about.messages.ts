import type { Translation } from "../core";
import type { about as source } from "../zh-CN/about.messages";

export const about = {
  about: {
    title: "About",
    fallbackName: "Desktop app",
    version: "Version",
    commit: "Source revision",
    builtAt: "Built",
    dataDir: "Data folder",
    logDir: "Log folder",
    openLog: "Open current log",
  },
  diagnostics: {
    title: "Diagnostics",
    description:
      "Packages run logs, app and settings information, a license status summary, and a project overview into a zip file for technical support to troubleshoot issues. The diagnostics package doesn’t include license secrets, device keys, or project content.",
    running:
      "Generating the diagnostics package. You can keep using other features…",
    saved: "Diagnostics package saved to {path}",
    exporting: "Exporting…",
    export: "Export diagnostics package",
    send: "Send to technical support",
    sending: "Sending…",
    sendTitle: "Send the diagnostics package to technical support?",
    sendIntro:
      "The diagnostics package will be sent to {destination} over HTTPS. It has the same contents as “Export diagnostics package”:",
    contentItem: "{path}: {description}",
    sendExtra:
      "Also included are the app name, version, source revision, build time, a randomly generated anonymous installation ID, and the problem description and contact details you enter below.",
    excludedTitle: "Not sent:",
    descriptionLabel: "Problem description (optional)",
    descriptionPlaceholder: "What happened, and at which step",
    contactLabel: "Contact details (optional)",
    contactHint:
      "Helps technical support reach you, for example a name with a phone number or email",
    cancel: "Cancel",
    confirmSend: "Agree and send",
    autoSend: "Automatically send a diagnostics package after an abnormal exit",
    autoSendHint:
      "When on, if the app finds at startup that the last run exited abnormally, it automatically sends a diagnostics package (without a problem description or contact details). When off, you decide whether to send it.",
    uploadProgress: "Diagnostics package upload progress",
    uploadCancelled: "Sending the diagnostics package was cancelled.",
    misconfigured:
      "Diagnostics upload is misconfigured and can’t be sent: {problem}",
    crashTitle: "The last run exited abnormally",
    crashBody:
      "The last run (version {version}, started {time}) didn’t end normally. Send the diagnostics package to technical support to help find the cause?",
    crashPanicBody:
      "A program error occurred during the last run (version {version}, started {time}). Send the diagnostics package to technical support to help find the cause?",
    crashUnknownBody:
      "The last run didn’t end normally. Send the diagnostics package to technical support to help find the cause?",
    crashDecline: "Don’t send",
    crashReview: "Review and send",
  },
  update: {
    title: "Updates",
    available: "New version {version} available",
    current: "You’re up to date",
    unconfigured: "No update source is configured for this app.",
    unavailable: "No update is available.",
    waiting: "Waiting for the update check result.",
    browser: "Check for updates in the desktop app.",
    downloadProgress: "Update download progress",
    downloaded: "Downloading {version}: {downloaded} downloaded",
    downloading: "Downloading {version}: {percent} ({downloaded} / {total})",
    installProgress: "Update installation progress",
    installing:
      "{version} has been downloaded and the update package signature is being verified. Once verified, the app will close automatically and run the installer. Reopen the app after installation finishes.",
    failed:
      "{version} was not installed. Continuing with the current version. {error}",
    checking: "Checking…",
    check: "Check for updates",
    updating: "Updating…",
    install: "Install update",
    confirmTitle: "Download and install the update?",
    later: "Later",
    confirm: "Download and install",
    confirmBody:
      "The app will download the {version} update package and verify its signature. You can keep using the app while it downloads. Once verified, the app will close automatically and run the installer. Reopen the app after installation finishes. Save any work in progress first.",
    channel: "Update channel",
    channelStable: "Stable",
    channelBeta: "Beta",
    channelStableHint:
      "Receive Stable releases only. Switching back from Beta doesn’t downgrade: if the current version is newer than the latest Stable release, updates resume once a Stable release surpasses it.",
    channelBetaHint:
      "Get Beta releases early. New features may be less stable. Stable releases are also delivered on the Beta channel.",
    channelFallback:
      "This app has no Beta channel, so updates are checked against Stable.",
    rollbackAvailable:
      "The current version has been withdrawn by the publisher. Rolling back to {version} is recommended.",
    rollback: "Roll back to this version",
    rollbackTitle: "Roll back to {version}?",
    rollbackBody:
      "The publisher has withdrawn the current version. The app will download {version} and verify its signature. Once verified, it will close automatically and run the installer. Reopen the app after installation finishes. Save any work in progress first. If settings or projects can’t be opened after the rollback, contact technical support to restore from the backup created automatically during the upgrade.",
  },
} as const satisfies Translation<typeof source>;
