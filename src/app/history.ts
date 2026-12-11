export type HistoryOptions = {
  limit?: number;
  mergeWindow?: number;
};

type Entry<T> = { id: number; value: T };

export type History<T> = {
  readonly past: readonly Entry<T>[];
  readonly present: Entry<T>;
  readonly future: readonly Entry<T>[];
  readonly savedId: number | null;
  readonly limit: number;
  readonly mergeWindow: number;
  readonly lastMerge: { key: string; at: number } | null;
  readonly nextId: number;
};

export const DEFAULT_LIMIT = 100;
export const DEFAULT_MERGE_WINDOW = 1000;

export function createHistory<T>(
  value: T,
  {
    limit = DEFAULT_LIMIT,
    mergeWindow = DEFAULT_MERGE_WINDOW,
  }: HistoryOptions = {},
): History<T> {
  return {
    past: [],
    present: { id: 0, value },
    future: [],
    savedId: 0,
    limit: Math.max(1, limit),
    mergeWindow,
    lastMerge: null,
    nextId: 1,
  };
}

export function record<T>(
  history: History<T>,
  value: T,
  { merge, now = Date.now() }: { merge?: string; now?: number } = {},
): History<T> {
  if (Object.is(value, history.present.value)) return history;
  const entry = { id: history.nextId, value };
  const last = history.lastMerge;
  const merging =
    merge !== undefined &&
    last?.key === merge &&
    now - last.at <= history.mergeWindow &&
    history.past.length > 0 &&
    history.present.id !== history.savedId;
  const past = merging ? history.past : [...history.past, history.present];
  return {
    ...history,
    past: past.slice(Math.max(0, past.length - history.limit)),
    present: entry,
    future: [],
    lastMerge: merge === undefined ? null : { key: merge, at: now },
    nextId: history.nextId + 1,
  };
}

export function undo<T>(history: History<T>): History<T> {
  const previous = history.past.at(-1);
  if (!previous) return history;
  return {
    ...history,
    past: history.past.slice(0, -1),
    present: previous,
    future: [history.present, ...history.future],
    lastMerge: null,
  };
}

export function redo<T>(history: History<T>): History<T> {
  const [next, ...future] = history.future;
  if (!next) return history;
  return {
    ...history,
    past: [...history.past, history.present],
    present: next,
    future,
    lastMerge: null,
  };
}

export const markSaved = <T>(
  history: History<T>,
  version = history.present.id,
): History<T> => ({
  ...history,
  savedId: version,
  lastMerge: version === history.present.id ? null : history.lastMerge,
});

export const reset = <T>(history: History<T>, value: T): History<T> =>
  createHistory(value, history);

export const canUndo = (history: History<unknown>) => history.past.length > 0;
export const canRedo = (history: History<unknown>) => history.future.length > 0;
export const isDirty = (history: History<unknown>) =>
  history.present.id !== history.savedId;
