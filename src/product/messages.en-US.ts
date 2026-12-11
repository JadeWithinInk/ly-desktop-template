import type { Translation } from "../i18n/core";
import type { productMessages } from "./messages";
import { exampleMessagesEnUS } from "./example.en-US.messages";

export const productMessagesEnUS = {
  example: exampleMessagesEnUS,
} satisfies Translation<typeof productMessages>;
