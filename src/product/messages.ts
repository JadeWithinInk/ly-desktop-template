import type { Translation } from "../i18n/core";
import { exampleMessages } from "./example.messages";
import { exampleMessagesEnUS } from "./example.en-US.messages";

export const productMessages = {
  example: exampleMessages,
};

export const productMessagesEnUS = {
  example: exampleMessagesEnUS,
} satisfies Translation<typeof productMessages>;
