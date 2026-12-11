import {
  combineMessages,
  type BackendMessages,
  type MessageKey,
  type Translation,
} from "./core";
import { app } from "./zh-CN/app.messages";
import { projects } from "./zh-CN/projects.messages";
import { settings } from "./zh-CN/settings.messages";
import { about } from "./zh-CN/about.messages";
import { productMessages } from "../product/messages";

export const sourceLocale = "zh-CN";

export const messages = combineMessages(
  { ...app, ...projects, ...settings, ...about },
  productMessages,
);

export type Messages = typeof messages;
export type Key = MessageKey<Messages>;
export type Dictionary = Translation<Messages>;

/** 一种语言的全部文案：前端消息表与 Rust 消息表的译文。 */
export type LocaleBundle = { messages: Dictionary; backend: BackendMessages };

// 源语言随首屏打包，其他语言按需加载，不增加首屏体积。
const loaders = {
  "en-US": () => import("./en-US"),
} satisfies Record<string, () => Promise<LocaleBundle>>;

export type Locale = typeof sourceLocale | keyof typeof loaders;

/** 已加载的前端消息表。 */
export const locales: Record<string, Dictionary> = {
  [sourceLocale]: messages,
};

const pending = new Map<string, Promise<void>>();

export function registeredLocales(): string[] {
  return [...new Set([...Object.keys(locales), ...Object.keys(loaders)])];
}

export function isLoaded(locale: string) {
  return locale in locales;
}

export function loadLocale(
  locale: string,
  register: (locale: string, bundle: LocaleBundle) => void,
): Promise<void> {
  if (isLoaded(locale) || !(locale in loaders)) return Promise.resolve();
  let task = pending.get(locale);
  if (!task) {
    task = loaders[locale as keyof typeof loaders]().then(
      (bundle) => register(locale, bundle),
      (error: unknown) => {
        pending.delete(locale);
        throw error;
      },
    );
    pending.set(locale, task);
  }
  return task;
}
