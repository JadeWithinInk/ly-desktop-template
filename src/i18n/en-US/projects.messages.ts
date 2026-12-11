import { plural, type Translation } from "../core";
import type { projects as source } from "../zh-CN/projects.messages";

export const projects = {
  projects: {
    title: "Projects",
    import: "Import project",
    create: "New project",
    local: "Local projects",
    order: "Sort",
    byName: "Name",
    byRecent: "Recently opened",
    count: plural({ one: "{count} project", other: "{count} projects" }),
    preview: "Desktop preview",
    previewHint: "Create, open, or import projects in the desktop app.",
    unavailable: "Project list unavailable",
    loading: "Loading projects…",
    empty: "No projects yet",
    emptyHint:
      "Create a project, or import one from an existing project package.",
    current: "Current project",
    neverOpened: "Not yet opened on this device",
    lastOpened: "Last opened {time}",
    switch: "Switch",
    rename: "Edit",
    renameProject: "Edit {name}",
    copy: "Duplicate",
    copyProject: "Duplicate {name}",
    export: "Export",
    exportProject: "Export {name}",
    delete: "Delete",
    deleteProject: "Delete {name}",
    exported: "Exported to {path}",
    dataIssue: "Some data is unavailable",
    moduleNewer:
      "Data for module {module} comes from a newer version of the app (data version {version}; this app supports {supported}) and is unavailable in this version.",
    moduleDamaged:
      "The data version record for module {module} can’t be read, so it is unavailable: {reason}",
    moduleFailed:
      "Data migration failed for module {module}. The original data has been kept, but it is unavailable: {reason}",
    unavailableTitle: "Projects that can’t be opened",
    unavailableHint:
      "The files of these projects are left as they are, and this app won’t modify them. Upgrade the app or repair the files, then restart to open them. You can delete a project if you no longer need it.",
    unnamed: "Untitled project",
    needsNewer: "Newer version required",
    migrationFailed: "Migration failed",
    damaged: "Damaged",
    projectNewer:
      "This project comes from a newer version of the app (format version {version}; this app supports {supported}).",
    projectDamaged: "The project file can’t be read: {reason}",
    projectFailed: "Project format migration failed: {reason}",
  },
  projectDialog: {
    create: "New project",
    rename: "Edit project",
    copy: "Duplicate project",
    delete: "Delete project",
    cancel: "Cancel",
    confirmDelete: "Delete",
    deletePrompt: "Delete “{name}” and its local data? This can’t be undone.",
    deleteUnopenablePrompt:
      "Delete all files of “{name}”? This app can’t open this project, and upgrading the app won’t recover it after deletion. This can’t be undone.",
    name: "Project name",
    description: "Project description",
    copyName: "{name} copy",
  },
} as const satisfies Translation<typeof source>;
