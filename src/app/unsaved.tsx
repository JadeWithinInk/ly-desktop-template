import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { useBlocker } from "react-router-dom";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { Button, Dialog, Text, useSnackbar } from "qing-steel";
import { Failure } from "./common";
import { useShortcut } from "./shortcuts";
import {
  call,
  desktop,
  errorText,
  windowCloseRequested,
  type CloseRequest,
} from "../desktop";
import { useI18n } from "../i18n";

export type UnsavedReason =
  "close" | "switchProject" | "deleteProject" | "update" | "leavePage";

export type UnsavedOptions = {
  label: string;
  save?: () => Promise<unknown> | unknown;
  discard?: () => void;
  persistent?: boolean;
};

export type UnsavedEntry = UnsavedOptions & { key: string };

type Prompt = {
  reason: UnsavedReason;
  entries: UnsavedEntry[];
  promise: Promise<boolean>;
  resolve: (proceed: boolean) => void;
};

type Unsaved = {
  dirty: boolean;
  entries: readonly UnsavedEntry[];
  register: (key: string, entry: UnsavedOptions | null) => void;
  confirm: (reason: UnsavedReason) => Promise<boolean>;
  guard: (
    reason: UnsavedReason,
    action: () => Promise<unknown> | unknown,
  ) => Promise<boolean>;
  saveAll: () => Promise<boolean>;
  bypassing: () => boolean;
};

const affected = (entries: Iterable<UnsavedEntry>, reason: UnsavedReason) =>
  [...entries].filter((entry) => reason !== "leavePage" || !entry.persistent);

async function saveEntries(entries: readonly UnsavedEntry[]) {
  for (const entry of entries) await entry.save?.();
}

const Context = createContext<Unsaved | null>(null);

export function useUnsaved() {
  const state = useContext(Context);
  // i18n-exempt 开发期断言，缺少上下文属于编码错误
  if (!state) throw new Error("缺少未保存状态上下文");
  return state;
}

export function useUnsavedChanges(
  key: string,
  dirty: boolean,
  options: UnsavedOptions,
) {
  const { register } = useUnsaved();
  const latest = useRef(options);
  useEffect(() => {
    latest.current = options;
  });
  const persistent = options.persistent ?? false;
  const hasSave = !!options.save;
  const hasDiscard = !!options.discard;
  useEffect(() => {
    if (!dirty) return;
    register(key, {
      get label() {
        return latest.current.label;
      },
      save: hasSave ? () => latest.current.save?.() : undefined,
      discard: hasDiscard ? () => latest.current.discard?.() : undefined,
      persistent,
    });
    return () => register(key, null);
  }, [register, key, dirty, persistent, hasSave, hasDiscard]);
}

function UnsavedDialog({
  prompt,
  finish,
}: {
  prompt: Prompt;
  finish: (proceed: boolean) => void;
}) {
  const { t } = useI18n();
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const savable = prompt.entries.every((entry) => entry.save);
  const labels = prompt.entries
    .map((entry) => entry.label)
    .join(t("common.listSeparator"));
  async function save() {
    setSaving(true);
    setError("");
    try {
      await saveEntries(prompt.entries);
      finish(true);
    } catch (cause) {
      setError(errorText(cause));
      setSaving(false);
    }
  }
  return (
    <Dialog
      open
      size="sm"
      title={t(`unsaved.title.${prompt.reason}`)}
      closeDisabled={saving}
      onOpenChange={(open) => {
        if (!open && !saving) finish(false);
      }}
      footer={
        <>
          <Button disabled={saving} onClick={() => finish(false)}>
            {t("unsaved.cancel")}
          </Button>
          <Button
            danger
            disabled={saving}
            onClick={() => {
              for (const entry of prompt.entries) entry.discard?.();
              finish(true);
            }}
          >
            {t("unsaved.discard")}
          </Button>
          {savable && (
            <Button
              variant="filled"
              disabled={saving}
              onClick={() => void save()}
            >
              {t(saving ? "unsaved.saving" : "unsaved.save")}
            </Button>
          )}
        </>
      }
    >
      <Text as="p">{t("unsaved.body", { items: labels })}</Text>
      {!savable && (
        <Text as="p" variant="label" muted>
          {t("unsaved.saveElsewhere")}
        </Text>
      )}
      {error && <Failure text={t("unsaved.saveFailed", { error })} />}
    </Dialog>
  );
}

function useCloseRequests(
  confirm: (reason: UnsavedReason) => Promise<boolean>,
  dirty: boolean,
) {
  const latest = useRef(confirm);
  useEffect(() => {
    latest.current = confirm;
  });
  useEffect(() => {
    if (!desktop) return;
    void call("unsaved_report", { dirty }).catch((e) => console.error(e));
  }, [dirty]);
  useEffect(() => {
    if (!desktop) return;
    return () => {
      void call("unsaved_report", { dirty: false }).catch(() => {});
    };
  }, []);
  useEffect(() => {
    if (!desktop) return;
    let live = true;
    let stop: (() => void) | undefined;
    const handled = new Set<number>();
    const answer = async ({ request }: CloseRequest) => {
      if (handled.has(request)) return;
      handled.add(request);
      if (!(await call("window_close_ack", { request }))) return;
      const proceed = await latest.current("close");
      await call("window_close_resolve", { request, proceed });
    };
    // 关闭请求只发给对应窗口，按当前窗口监听，避免收到其他窗口的请求
    void getCurrentWebviewWindow()
      .listen<CloseRequest>(windowCloseRequested, (event) => {
        answer(event.payload).catch((e) => console.error(e));
      })
      .then((unlisten) => {
        if (live) stop = unlisten;
        else unlisten();
      })
      .catch((e) => console.error(e));
    return () => {
      live = false;
      stop?.();
    };
  }, []);
}

export function UnsavedProvider({ children }: { children: ReactNode }) {
  const registry = useRef(new Map<string, UnsavedEntry>());
  const [entries, setEntries] = useState<readonly UnsavedEntry[]>([]);
  const [prompt, setPrompt] = useState<Prompt | null>(null);
  const pending = useRef<Prompt | null>(null);
  const bypass = useRef(0);
  const { show } = useSnackbar();
  const { t } = useI18n();
  const register = useCallback((key: string, entry: UnsavedOptions | null) => {
    if (entry) registry.current.set(key, { ...entry, key });
    else registry.current.delete(key);
    setEntries([...registry.current.values()]);
  }, []);
  const confirm = useCallback((reason: UnsavedReason) => {
    if (pending.current) return pending.current.promise;
    const targets = affected(registry.current.values(), reason);
    if (!targets.length) return Promise.resolve(true);
    let resolve!: (proceed: boolean) => void;
    const promise = new Promise<boolean>((done) => (resolve = done));
    const next: Prompt = { reason, entries: targets, promise, resolve };
    pending.current = next;
    setPrompt(next);
    return promise;
  }, []);
  const finish = useCallback((proceed: boolean) => {
    const current = pending.current;
    pending.current = null;
    setPrompt(null);
    current?.resolve(proceed);
  }, []);
  const guard = useCallback(
    async (reason: UnsavedReason, action: () => Promise<unknown> | unknown) => {
      if (!(await confirm(reason))) return false;
      bypass.current++;
      try {
        await action();
      } finally {
        bypass.current--;
      }
      return true;
    },
    [confirm],
  );
  const saveAll = useCallback(async () => {
    const targets = [...registry.current.values()].filter((e) => e.save);
    if (!targets.length) return true;
    try {
      await saveEntries(targets);
      return true;
    } catch (cause) {
      show({
        tone: "ng",
        text: t("unsaved.saveFailed", { error: errorText(cause) }),
      });
      return false;
    }
  }, [show, t]);
  const dirty = entries.length > 0;
  useCloseRequests(confirm, dirty);
  useShortcut("Ctrl+S", () => void saveAll(), {
    scope: "global",
    inInput: true,
  });
  const value = useMemo<Unsaved>(
    () => ({
      dirty,
      entries,
      register,
      confirm,
      guard,
      saveAll,
      bypassing: () => bypass.current > 0,
    }),
    [dirty, entries, register, confirm, guard, saveAll],
  );
  return (
    <Context.Provider value={value}>
      {children}
      {prompt && (
        <UnsavedDialog key={prompt.reason} prompt={prompt} finish={finish} />
      )}
    </Context.Provider>
  );
}

export function LeavePageGuard() {
  const { entries, confirm, bypassing } = useUnsaved();
  const blocking = affected(entries, "leavePage").length > 0;
  const blocker = useBlocker(
    ({ currentLocation, nextLocation }) =>
      blocking &&
      !bypassing() &&
      currentLocation.pathname !== nextLocation.pathname,
  );
  useEffect(() => {
    if (blocker.state !== "blocked") return;
    let live = true;
    void confirm("leavePage").then((proceed) => {
      if (!live) return;
      if (proceed) blocker.proceed();
      else blocker.reset();
    });
    return () => {
      live = false;
    };
  }, [blocker, confirm]);
  return null;
}
