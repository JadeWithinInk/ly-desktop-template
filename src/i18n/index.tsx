import {
  createContext,
  createElement,
  Fragment,
  useContext,
  useEffect,
  useMemo,
  type ReactNode,
} from "react";
import {
  formatDate,
  formatNumber,
  interpolate,
  resolveLocale,
  resolveMessage,
  type DatePreset,
  type MessageArgs,
  type MessageAt,
} from "./core";
import {
  locales as registered,
  messages,
  sourceLocale,
  type Dictionary,
  type Key,
  type Messages,
} from "./locales";

export { defineMessages, plural, type Translation } from "./core";
export { sourceLocale, type Dictionary, type Key, type Messages };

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
};

const warned = new Set<string>();
function warnMissing(key: string, locale: string) {
  if (!import.meta.env.DEV || warned.has(`${locale}|${key}`)) return;
  warned.add(`${locale}|${key}`);
  // i18n-exempt 开发期控制台提示，不显示在界面
  console.warn(`[i18n] ${locale} 缺少 ${key}，回退到 ${sourceLocale}`);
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
  };
}

const Context = createContext<I18n>(createI18n(sourceLocale));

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
  useEffect(() => {
    document.documentElement.lang = current;
  }, [current]);
  return <Context.Provider value={value}>{children}</Context.Provider>;
}

export const useI18n = () => useContext(Context);
