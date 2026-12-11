import { combineMessages, type MessageKey, type Translation } from "./core";
import { app } from "./zh-CN/app.messages";
import { projects } from "./zh-CN/projects.messages";
import { settings } from "./zh-CN/settings.messages";
import { about } from "./zh-CN/about.messages";
import { a11y } from "./zh-CN/a11y.messages";
import { productMessages } from "../product/messages";

export const sourceLocale = "zh-CN";

export const messages = combineMessages(
  { ...app, ...projects, ...settings, ...about, ...a11y },
  productMessages,
);

export type Messages = typeof messages;
export type Key = MessageKey<Messages>;
export type Dictionary = Translation<Messages>;

export const locales: Record<string, Dictionary> = {
  [sourceLocale]: messages,
};
