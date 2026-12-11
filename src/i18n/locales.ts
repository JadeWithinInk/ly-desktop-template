import type { MessageKey, Translation } from "./core";
import { app } from "./zh-CN/app.messages";
import { projects } from "./zh-CN/projects.messages";
import { settings } from "./zh-CN/settings.messages";
import { about } from "./zh-CN/about.messages";
import { exampleMessages } from "../product/example.messages";

export const sourceLocale = "zh-CN";

export const messages = {
  example: exampleMessages,
  ...app,
  ...projects,
  ...settings,
  ...about,
};

export type Messages = typeof messages;
export type Key = MessageKey<Messages>;
export type Dictionary = Translation<Messages>;

export const locales: Record<string, Dictionary> = {
  [sourceLocale]: messages,
};
