import { combineMessages, type MessageKey, type Translation } from "./core";
import { app } from "./zh-CN/app.messages";
import { projects } from "./zh-CN/projects.messages";
import { settings } from "./zh-CN/settings.messages";
import { about } from "./zh-CN/about.messages";
import { app as appEnUS } from "./en-US/app.messages";
import { projects as projectsEnUS } from "./en-US/projects.messages";
import { settings as settingsEnUS } from "./en-US/settings.messages";
import { about as aboutEnUS } from "./en-US/about.messages";
import { productMessages, productMessagesEnUS } from "../product/messages";

export const sourceLocale = "zh-CN";

export const messages = combineMessages(
  { ...app, ...projects, ...settings, ...about },
  productMessages,
);

export type Messages = typeof messages;
export type Key = MessageKey<Messages>;
export type Dictionary = Translation<Messages>;

const registered = {
  [sourceLocale]: messages,
  "en-US": combineMessages(
    { ...appEnUS, ...projectsEnUS, ...settingsEnUS, ...aboutEnUS },
    productMessagesEnUS,
  ),
} satisfies Record<string, Dictionary>;

export type Locale = keyof typeof registered;
export const locales: Record<string, Dictionary> = registered;
