import {
  createContext,
  createElement,
  Fragment,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  type ReactNode,
} from "react";
import {
  formatDate,
  formatNumber,
  interpolate,
  isText,
  resolveBackend,
  resolveLocale,
  resolveMessage,
  type BackendMessages,
  type DatePreset,
  type MessageArgs,
  type MessageAt,
  type Text,
} from "./core";
import {
  locales as registered,
  messages,
  sourceLocale,
  type Dictionary,
  type Key,
  type Locale,
  type Messages,
} from "./locales";
import { backendMessages } from "./backend";

export { defineMessages, isText, plural, type Translation } from "./core";
export {
  sourceLocale,
  type Dictionary,
  type Key,
  type Locale,
  type Messages,
  type Text,
};

type Args<K extends Key, V> = MessageArgs<MessageAt<Messages, K>, V>;
type Params = Record<string, unknown>;

export type I18n = {
  locale: string;
  locales: readonly string[];
  t: <K extends Key>(key: K, ...args: Args<K, string | number>) => string;
  rich: <K extends Key>(key: K, ...args: Args<K, ReactNode>) => ReactNode;
  number: (value: number, options?: Intl.NumberFormatOptions) => string;
  date: (value: Date | number | string, preset?: DatePreset) => string;
  bytes: (bytes: number) => string;
  /** Rust 返回的文案：消息键与参数，或原样显示的文本。 */
  text: (value: Text) => string;
  /** 捕获到的错误：Rust 命令返回的文案、`Error` 或其他值。 */
  error: (error: unknown) => string;
};

const warned = new Set<string>();
function warnMissing(key: string, locale: string) {
  if (!import.meta.env.DEV || warned.has(`${locale}|${key}`)) return;
  warned.add(`${locale}|${key}`);
  // i18n-exempt 开发期控制台提示，不显示在界面
  console.warn(`[i18n] ${locale} 缺少 ${key}，回退到 ${sourceLocale}`);
}

const backendFallback = backendMessages[sourceLocale];

export function createI18n(
  locale: string,
  available: Record<string, Dictionary> = registered,
): I18n {
  const catalog = {
    locale,
    messages: available[locale] ?? messages,
    fallback: { locale: sourceLocale, messages },
    onMissing: warnMissing,
  };
  const backend = {
    locale,
    messages:
      (backendMessages as Record<string, BackendMessages>)[locale] ??
      backendFallback,
    fallback: { locale: sourceLocale, messages: backendFallback },
    onMissing: warnMissing,
  };
  const parts = (key: string, params?: Params) =>
    interpolate(
      locale,
      resolveMessage(
        catalog,
        key,
        typeof params?.count === "number" ? params.count : undefined,
      ),
      params,
    );
  const number = (value: number, options?: Intl.NumberFormatOptions) =>
    formatNumber(locale, value, options);
  const t = (key: string, params?: Params) => parts(key, params).join("");
  const text = (value: Text): string => {
    if (typeof value === "string") return value;
    const params = Object.fromEntries(
      Object.entries(value.params ?? {}).map(([name, arg]) => [
        name,
        typeof arg === "number" ? arg : text(arg),
      ]),
    );
    const count = typeof params.count === "number" ? params.count : undefined;
    return interpolate(
      locale,
      resolveBackend(backend, value.key, count),
      params,
    ).join("");
  };
  return {
    locale,
    locales: Object.keys(available),
    t: t as I18n["t"],
    rich: ((key: string, params?: Params) =>
      createElement(
        Fragment,
        null,
        ...(parts(key, params) as ReactNode[]),
      )) as I18n["rich"],
    number,
    date: (value, preset) => formatDate(locale, value, preset),
    bytes: (bytes) =>
      t("common.megabytes", {
        value: number(bytes / 1048576, {
          minimumFractionDigits: 1,
          maximumFractionDigits: 1,
          useGrouping: false,
        }),
      }),
    text,
    error: (error) =>
      isText(error)
        ? text(error)
        : error instanceof Error
          ? error.message
          : String(error),
  };
}

const initial = createI18n(sourceLocale);
const Context = createContext<I18n>(initial);
let active = initial;

/** 当前界面语言的取词函数，供组件之外的代码（例如 `errorText`）使用。 */
export const currentI18n = () => active;

const storageKey = "ly-desktop:language";

/** 界面语言设置：`system` 或已注册的语言。 */
export type Language = "system" | Locale;

export const isLocale = (value: string): value is Locale => value in registered;

/** 上次使用的界面语言，在设置读取完成前使用，避免启动时先显示另一种语言。 */
export function rememberedLanguage(): Language {
  try {
    const value = localStorage.getItem(storageKey);
    return value && isLocale(value) ? value : "system";
  } catch {
    return "system";
  }
}

export function rememberLanguage(language: string) {
  try {
    localStorage.setItem(storageKey, language);
  } catch {
    // 存储不可用时只影响下次启动的首屏语言
  }
}

export function I18nProvider({
  locale,
  locales = registered,
  children,
}: {
  locale?: string;
  locales?: Record<string, Dictionary>;
  children: ReactNode;
}) {
  const preferred = locale
    ? [locale]
    : typeof navigator === "undefined"
      ? []
      : navigator.languages;
  const current = resolveLocale(Object.keys(locales), preferred, sourceLocale);
  const value = useMemo(() => createI18n(current, locales), [current, locales]);
  useLayoutEffect(() => {
    active = value;
  }, [value]);
  useEffect(() => {
    document.documentElement.lang = current;
  }, [current]);
  return <Context.Provider value={value}>{children}</Context.Provider>;
}

export const useI18n = () => useContext(Context);
