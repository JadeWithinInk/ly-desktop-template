import {
  createContext,
  createElement,
  Fragment,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useReducer,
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
  isLoaded,
  loadLocale as loadBundle,
  locales as registered,
  messages,
  registeredLocales,
  sourceLocale,
  type Dictionary,
  type Key,
  type Locale,
  type Messages,
} from "./locales";
import { sourceBackend } from "./backend";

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

const backends: Record<string, BackendMessages> = {
  [sourceLocale]: sourceBackend,
};

/** 加载一种语言的前端与 Rust 消息表；未注册的语言直接返回。 */
export function loadLocale(locale: string) {
  return loadBundle(locale, (id, bundle) => {
    registered[id] = bundle.messages;
    backends[id] = bundle.backend;
  });
}

const systemLanguages = () =>
  typeof navigator === "undefined" ? [] : navigator.languages;

/** 界面语言设置实际对应的语言：`system` 按系统语言匹配，不支持时为简体中文。 */
export function localeOf(language: string) {
  return resolveLocale(
    registeredLocales(),
    language === "system" ? systemLanguages() : [language],
    sourceLocale,
  );
}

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
    messages: backends[locale] ?? sourceBackend,
    fallback: { locale: sourceLocale, messages: sourceBackend },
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
    locales:
      available === registered ? registeredLocales() : Object.keys(available),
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

export const isLocale = (value: string): value is Locale =>
  registeredLocales().includes(value);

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
  locales,
  children,
}: {
  locale?: string;
  locales?: Record<string, Dictionary>;
  children: ReactNode;
}) {
  const current = resolveLocale(
    locales ? Object.keys(locales) : registeredLocales(),
    locale ? [locale] : systemLanguages(),
    sourceLocale,
  );
  const [, loaded] = useReducer((n: number) => n + 1, 0);
  const shown = locales || isLoaded(current) ? current : sourceLocale;
  useEffect(() => {
    if (shown === current) return;
    let live = true;
    loadLocale(current).then(
      () => live && loaded(),
      () => {},
    );
    return () => {
      live = false;
    };
  }, [current, shown]);
  const value = useMemo(
    () => createI18n(shown, locales ?? registered),
    [shown, locales],
  );
  useLayoutEffect(() => {
    active = value;
  }, [value]);
  useEffect(() => {
    document.documentElement.lang = shown;
  }, [shown]);
  return <Context.Provider value={value}>{children}</Context.Provider>;
}

export const useI18n = () => useContext(Context);
