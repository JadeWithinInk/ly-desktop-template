import { useCallback, useState, type RefObject } from "react";
import { useApp } from "./state";
import { useShortcut } from "./shortcuts";
import { useI18n } from "../i18n";
import {
  canRedo,
  canUndo,
  createHistory,
  isDirty,
  markSaved,
  record,
  redo,
  reset,
  undo,
  type History,
  type HistoryOptions,
} from "./history";

type Scoped<T> = { project: string | null; history: History<T> };

export function useUndoHistory<T>(initial: T, options?: HistoryOptions) {
  const { active } = useApp();
  const project = active?.id ?? null;
  const [state, setState] = useState<Scoped<T>>(() => ({
    project,
    history: createHistory(initial, options),
  }));
  const current =
    state.project === project
      ? state
      : { project, history: reset(state.history, initial) };
  if (current !== state) setState(current);
  const update = useCallback(
    (change: (history: History<T>) => History<T>) =>
      setState((s) =>
        s.project === project ? { project, history: change(s.history) } : s,
      ),
    [project],
  );
  const { history } = current;
  return {
    value: history.present.value,
    version: history.present.id,
    dirty: isDirty(history),
    canUndo: canUndo(history),
    canRedo: canRedo(history),
    set: useCallback(
      (value: T, merge?: string) => update((h) => record(h, value, { merge })),
      [update],
    ),
    undo: useCallback(() => update(undo), [update]),
    redo: useCallback(() => update(redo), [update]),
    markSaved: useCallback(
      (version?: number) => update((h) => markSaved(h, version)),
      [update],
    ),
    reset: useCallback((value: T) => update((h) => reset(h, value)), [update]),
  };
}

export type UndoHistory = ReturnType<typeof useUndoHistory>;

export function useUndoShortcuts(
  target: { undo: () => void; redo: () => void },
  options: {
    inInput?: boolean | RefObject<HTMLElement | null>;
    enabled?: boolean;
  } = {},
) {
  const { t } = useI18n();
  const shortcut = { scope: "page" as const, ...options };
  const undo = { ...shortcut, label: t("history.undo") };
  const redo = { ...shortcut, label: t("history.redo") };
  useShortcut("Ctrl+Z", target.undo, undo);
  useShortcut("Ctrl+Y", target.redo, redo);
  useShortcut("Ctrl+Shift+Z", target.redo, redo);
}
