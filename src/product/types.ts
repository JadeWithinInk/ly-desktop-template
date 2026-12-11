export type ExampleNote = {
  projectId: string;
  text: string;
  savedHereAt: string | null;
  report: string | null;
};
export type ExampleSettings = { pageSize: number };
export type ExampleProjectSettings = { reportTitle: string };

export type ProductModuleSettings = { example: ExampleSettings };
export type ProductProjectSettings = {
  "example-report": ExampleProjectSettings;
};
