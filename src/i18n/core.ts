const pluralForms: unique symbol = Symbol("plural");

export type PluralCategory = Intl.LDMLPluralRule;
export type PluralForms = { readonly other: string } & {
  readonly [C in Exclude<PluralCategory, "other">]?: string;
};
export type Plural<F extends PluralForms = PluralForms> = {
  readonly [pluralForms]: F;
};
export type Message = string | Plural;
export type MessageTree = { readonly [key: string]: Message | MessageTree };

export const plural = <const F extends PluralForms>(forms: F): Plural<F> => ({
  [pluralForms]: forms,
});

export const defineMessages = <const T extends MessageTree>(messages: T) =>
  messages;

export const combineMessages = <
  F extends MessageTree,
  P extends MessageTree & { [K in keyof F & keyof P]: never },
>(
  framework: F,
  product: P,
) => ({ ...framework, ...product }) as F & P;

export type MessageKey<T, P extends string = ""> = {
  [K in keyof T & string]: T[K] extends Message
    ? `${P}${K}`
    : MessageKey<T[K], `${P}${K}.`>;
}[keyof T & string];

export type MessageAt<T, K extends string> = K extends `${infer H}.${infer R}`
  ? H extends keyof T
    ? MessageAt<T[H], R>
    : never
  : K extends keyof T
    ? T[K]
    : never;

type Names<S> = S extends `${string}{${infer N}}${infer R}`
  ? N | Names<R>
  : never;
type FormNames<F> = { [C in keyof F]: Names<F[C]> }[keyof F];

export type MessageParams<M, V> =
  M extends Plural<infer F>
    ? { count: number } & { [N in Exclude<FormNames<F>, "count">]: V }
    : { [N in Names<M>]: V };

export type MessageArgs<M, V> = [keyof MessageParams<M, V>] extends [never]
  ? []
  : [params: MessageParams<M, V>];

type Contains<N> = N extends string
  ? (pattern: `${string}{${N}}${string}`) => void
  : never;
type Translated<S> = [Names<S>] extends [never]
  ? string
  : Contains<Names<S>> extends (pattern: infer P) => void
    ? P
    : never;

export type Translation<T> = {
  [K in keyof T]: T[K] extends string
    ? Translated<T[K]>
    : T[K] extends Plural
      ? Plural
      : Translation<T[K]>;
};

export const datePresets = {
  dateTime: { dateStyle: "medium", timeStyle: "short" },
  timestamp: {
    year: "numeric",
    month: "numeric",
    day: "numeric",
    hour: "numeric",
    minute: "numeric",
    second: "numeric",
  },
} satisfies Record<string, Intl.DateTimeFormatOptions>;
export type DatePreset = keyof typeof datePresets;

const cache = new Map<string, unknown>();
function cached<T>(key: string, create: () => T): T {
  if (!cache.has(key)) cache.set(key, create());
  return cache.get(key) as T;
}
const numberFormat = (locale: string, options: Intl.NumberFormatOptions = {}) =>
  cached(
    `n|${locale}|${JSON.stringify(options)}`,
    () => new Intl.NumberFormat(locale, options),
  );
const dateFormat = (locale: string, preset: DatePreset) =>
  cached(
    `d|${locale}|${preset}`,
    () => new Intl.DateTimeFormat(locale, datePresets[preset]),
  );
const pluralRules = (locale: string) =>
  cached(`p|${locale}`, () => new Intl.PluralRules(locale));

export const formatNumber = (
  locale: string,
  value: number,
  options?: Intl.NumberFormatOptions,
) => numberFormat(locale, options).format(value);

export const formatDate = (
  locale: string,
  value: Date | number | string,
  preset: DatePreset = "dateTime",
) =>
  dateFormat(locale, preset).format(
    typeof value === "string" ? new Date(value) : value,
  );

function lookup(tree: MessageTree | undefined, key: string) {
  let node: unknown = tree;
  for (const part of key.split(".")) {
    if (!node || typeof node !== "object" || pluralForms in node) return;
    node = (node as Record<string, unknown>)[part];
  }
  return typeof node === "string" ||
    (node && typeof node === "object" && pluralForms in node)
    ? (node as Message)
    : undefined;
}

export type Catalog = {
  locale: string;
  messages: MessageTree;
  fallback: { locale: string; messages: MessageTree };
  onMissing?: (key: string, locale: string) => void;
};

export function resolveMessage(catalog: Catalog, key: string, count?: number) {
  let locale = catalog.locale;
  let message = lookup(catalog.messages, key);
  if (message === undefined) {
    catalog.onMissing?.(key, catalog.locale);
    locale = catalog.fallback.locale;
    message = lookup(catalog.fallback.messages, key);
  }
  if (message === undefined) return key;
  if (typeof message === "string") return message;
  const forms = message[pluralForms];
  const category = pluralRules(locale).select(count ?? 0);
  return forms[category] ?? forms.other;
}

export function interpolate<V>(
  locale: string,
  message: string,
  params: Record<string, V | string | number> = {},
) {
  const parts: (string | V)[] = [];
  let last = 0;
  for (const match of message.matchAll(/\{(\w+)\}/g)) {
    if (!(match[1] in params)) continue;
    const value = params[match[1]];
    parts.push(
      message.slice(last, match.index),
      typeof value === "number" ? formatNumber(locale, value) : value,
    );
    last = match.index + match[0].length;
  }
  parts.push(message.slice(last));
  return parts.filter((part) => part !== "");
}

export function resolveLocale(
  available: readonly string[],
  preferred: readonly string[],
  fallback: string,
) {
  const lower = available.map((id) => id.toLowerCase());
  for (const wanted of preferred.map((id) => id.toLowerCase())) {
    const exact = lower.indexOf(wanted);
    if (exact >= 0) return available[exact];
    const language = wanted.split("-")[0];
    const near = lower.findIndex((id) => id.split("-")[0] === language);
    if (near >= 0) return available[near];
  }
  return fallback;
}

export type Text =
  string | { key: string; params?: { [name: string]: TextArg } };
export type TextArg = number | Text;
export type BackendForms = { readonly other: string } & {
  readonly [C in Exclude<PluralCategory, "other">]?: string;
};
export type BackendMessages = {
  readonly [key: string]: string | BackendForms | BackendMessages;
};

export const isText = (value: unknown): value is Text =>
  typeof value === "string" ||
  (!!value &&
    typeof value === "object" &&
    typeof (value as { key?: unknown }).key === "string");

const isForms = (node: object): node is BackendForms =>
  typeof (node as { other?: unknown }).other === "string" &&
  Object.values(node).every((form) => typeof form === "string");

function lookupBackend(tree: BackendMessages | undefined, key: string) {
  let node: unknown = tree;
  for (const part of key.split(".")) {
    if (!node || typeof node !== "object") return;
    node = (node as Record<string, unknown>)[part];
  }
  if (typeof node === "string") return node;
  if (node && typeof node === "object" && isForms(node)) return node;
}

export type BackendCatalog = {
  locale: string;
  messages: BackendMessages;
  fallback: { locale: string; messages: BackendMessages };
  onMissing?: (key: string, locale: string) => void;
};

export function resolveBackend(
  catalog: BackendCatalog,
  key: string,
  count?: number,
) {
  let locale = catalog.locale;
  let message = lookupBackend(catalog.messages, key);
  if (message === undefined) {
    catalog.onMissing?.(key, catalog.locale);
    locale = catalog.fallback.locale;
    message = lookupBackend(catalog.fallback.messages, key);
  }
  if (message === undefined) return key;
  if (typeof message === "string") return message;
  return message[pluralRules(locale).select(count ?? 0)] ?? message.other;
}
