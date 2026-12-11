import type { ExampleNote } from "./types";

export type ProductCommands = {
  example_note_read: { result: ExampleNote | null };
  example_note_load: { args: { projectId: string }; result: ExampleNote };
  example_note_write: {
    args: { projectId: string; text: string };
    result: ExampleNote;
  };
  example_report_start: { args: { projectId: string }; result: number };
};
