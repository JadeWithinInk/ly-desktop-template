import type { Translation } from "../i18n/core";
import type { exampleMessages as source } from "./example.messages";

export const exampleMessagesEnUS = {
  title: "Overview",
  project: {
    title: "Current project",
    name: "Name",
    id: "ID",
    description: "Description",
    noDescription: "Not provided",
  },
  empty: {
    title: "No project open",
    description: "Select or create a project to view its contents here.",
  },
  note: {
    title: "Project note",
    description:
      "The note is saved in the project and is copied and exported with it. The save time is recorded only on this device.",
    label: "Note",
    savedAt: "Last saved on this device: {time}",
    neverSaved: "Not yet saved on this device",
    unsaved: "Unsaved changes",
    save: "Save note",
  },
  report: {
    title: "Sample report",
    description:
      "Generates a report step by step in the background and writes it to the project it was started from. You can cancel while it runs, and if you switch to another project the report is still written back to the original one.",
    progress: "Report generation progress",
    cancelling: "Cancelling…",
    empty: "No report generated yet",
    start: "Generate report",
    cancel: "Cancel generation",
  },
  settings: {
    title: "Sample module",
    description: "Business modules save their own options in app settings.",
    pageSize: "Items per page",
    save: "Save",
  },
  projectSettings: {
    reportTitle: "Sample report title",
    save: "Save project settings",
  },
} as const satisfies Translation<typeof source>;
