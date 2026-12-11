import {
  createContext,
  useContext,
  useEffect,
  useId,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import type { I18n } from "../i18n";

export type ShortcutScope = "global" | "page";

export type ShortcutOptions = {
  scope?: ShortcutScope;
  inInput?: boolean | RefObject<HTMLElement | null>;
  enabled?: boolean;
  label?: string;
};

export type Binding = {
  id: string;
  keys: string;
  scope: ShortcutScope;
  inInput: boolean | RefObject<HTMLElement | null>;
  label?: string;
  handler: (event: KeyboardEvent) => void;
};

const modifiers = ["ctrl", "alt", "shift", "meta"] as const;
const aliases: Record<string, string> = {
  control: "ctrl",
  cmd: "meta",
  win: "meta",
  esc: "escape",
  del: "delete",
  space: " ",
};

export function normalizeKeys(keys: string) {
  const parts = keys
    .toLowerCase()
    .split("+")
    .map((part) => part.trim())
    .map((part) => aliases[part] ?? part);
  const key = parts.filter(
    (part) => !(modifiers as readonly string[]).includes(part),
  );
  if (key.length !== 1 || !key[0])
    // i18n-exempt 开发期断言，快捷键写错属于编码错误
    throw new Error(`快捷键格式无效：${keys}`);
  return [...modifiers.filter((m) => parts.includes(m)), key[0]].join("+");
}

export function eventKeys(event: KeyboardEvent) {
  const code = /^Key([A-Z])$|^Digit(\d)$/.exec(event.code);
  const key = code
    ? (code[1] ?? code[2]).toLowerCase()
    : event.key.toLowerCase();
  const pressed = {
    ctrl: event.ctrlKey,
    alt: event.altKey,
    shift: event.shiftKey,
    meta: event.metaKey,
  };
  return [...modifiers.filter((m) => pressed[m]), key].join("+");
}

export function findConflicts(bindings: readonly Binding[]) {
  const seen = new Map<string, Binding>();
  const conflicts: [Binding, Binding][] = [];
  for (const binding of bindings) {
    const slot = `${binding.scope}|${binding.keys}`;
    const other = seen.get(slot);
    if (other) conflicts.push([other, binding]);
    else seen.set(slot, binding);
  }
  return conflicts;
}

export type ShortcutEntry = {
  label: string;
  scope: ShortcutScope;
  keys: string[];
  inInput: boolean;
};

export function describeShortcuts(bindings: readonly Binding[]) {
  const effective = bindings.filter(
    (binding, index) =>
      !bindings
        .slice(index + 1)
        .some((b) => b.scope === binding.scope && b.keys === binding.keys) &&
      !(
        binding.scope === "global" &&
        bindings.some((b) => b.scope === "page" && b.keys === binding.keys)
      ),
  );
  const entries: ShortcutEntry[] = [];
  for (const binding of effective) {
    if (!binding.label) continue;
    const entry = entries.find(
      (e) => e.scope === binding.scope && e.label === binding.label,
    );
    if (entry) {
      if (!entry.keys.includes(binding.keys)) entry.keys.push(binding.keys);
    } else
      entries.push({
        label: binding.label,
        scope: binding.scope,
        keys: [binding.keys],
        inInput: binding.inInput !== false,
      });
  }
  return entries;
}

const editable = (target: EventTarget | null): target is HTMLElement =>
  target instanceof HTMLElement &&
  (target.isContentEditable ||
    target instanceof HTMLTextAreaElement ||
    target instanceof HTMLSelectElement ||
    (target instanceof HTMLInputElement &&
      !["button", "checkbox", "radio", "range", "submit", "reset"].includes(
        target.type,
      )));

function appliesInInput(binding: Binding, target: HTMLElement) {
  if (typeof binding.inInput === "boolean") return binding.inInput;
  const owner = binding.inInput.current;
  return !!owner && owner.contains(target);
}

export function dispatch(bindings: readonly Binding[], event: KeyboardEvent) {
  if (event.defaultPrevented || event.isComposing) return false;
  if (document.querySelector(".qs-modal-content")) return false;
  const keys = eventKeys(event);
  const target = event.target;
  const candidates = bindings
    .filter((b) => b.keys === keys)
    .filter((b) => !editable(target) || appliesInInput(b, target));
  const latest = (scope: ShortcutScope) =>
    candidates.filter((b) => b.scope === scope).at(-1);
  const chosen = latest("page") ?? latest("global");
  if (!chosen) return false;
  event.preventDefault();
  chosen.handler(event);
  return true;
}

type Registry = {
  add: (binding: Binding) => () => void;
  list: () => readonly Binding[];
};

const Context = createContext<Registry | null>(null);

function createRegistry(): Registry {
  let bindings: Binding[] = [];
  return {
    add(binding) {
      const conflict = bindings.find(
        (b) => b.scope === binding.scope && b.keys === binding.keys,
      );
      if (conflict && import.meta.env.DEV)
        console.error(
          // i18n-exempt 开发期控制台提示，不显示在界面
          `[shortcuts] ${binding.keys} 在 ${binding.scope} 作用域重复注册，后注册的生效`,
        );
      bindings = [...bindings, binding];
      return () => {
        bindings = bindings.filter((b) => b !== binding);
      };
    },
    list: () => bindings,
  };
}

export function ShortcutsProvider({ children }: { children: ReactNode }) {
  const [registry] = useState(createRegistry);
  useEffect(() => {
    const listener = (event: KeyboardEvent) =>
      void dispatch(registry.list(), event);
    window.addEventListener("keydown", listener);
    return () => window.removeEventListener("keydown", listener);
  }, [registry]);
  return <Context.Provider value={registry}>{children}</Context.Provider>;
}

export function useShortcutRegistry() {
  const registry = useContext(Context);
  // i18n-exempt 开发期断言，缺少上下文属于编码错误
  if (!registry) throw new Error("缺少快捷键上下文");
  return registry;
}

export function useShortcut(
  keys: string,
  handler: (event: KeyboardEvent) => void,
  {
    scope = "page",
    inInput = false,
    enabled = true,
    label,
  }: ShortcutOptions = {},
) {
  const registry = useShortcutRegistry();
  const id = useId();
  const latest = useRef(handler);
  useEffect(() => {
    latest.current = handler;
  });
  const normalized = normalizeKeys(keys);
  useEffect(() => {
    if (!enabled) return;
    return registry.add({
      id,
      keys: normalized,
      scope,
      inInput,
      label,
      handler: (event) => latest.current(event),
    });
  }, [registry, id, normalized, scope, inInput, enabled, label]);
}

const keyNames = {
  ctrl: "shortcuts.ctrl",
  alt: "shortcuts.alt",
  shift: "shortcuts.shift",
  meta: "shortcuts.meta",
} as const;

export function formatShortcut(keys: string, t: I18n["t"]) {
  return normalizeKeys(keys)
    .split("+")
    .map((part) =>
      part in keyNames
        ? t(keyNames[part as keyof typeof keyNames])
        : part.length === 1
          ? part.toUpperCase()
          : part[0].toUpperCase() + part.slice(1),
    )
    .join(t("shortcuts.separator"));
}
