import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { listen } from "@tauri-apps/api/event";
import { useSnackbar } from "qing-steel";
import {
  call,
  desktop,
  errorText,
  tasksChanged,
  type Task,
  type Tasks,
} from "../desktop";
import { useI18n } from "../i18n";

function useTaskState() {
  const [tasks, setTasks] = useState<Task[]>([]);
  const latest = useRef<Tasks | null>(null);
  const announced = useRef<Set<number> | null>(null);
  const { show } = useSnackbar();
  const i18n = useI18n();
  const notify = useRef(show);
  const words = useRef(i18n);
  useEffect(() => {
    notify.current = show;
    words.current = i18n;
  }, [show, i18n]);
  const accept = useCallback((next: Tasks) => {
    if (latest.current && next.revision < latest.current.revision) return;
    latest.current = next;
    setTasks(next.tasks);
    const ended = next.tasks.filter((task) => task.status !== "running");
    const seen = announced.current;
    if (!seen) {
      announced.current = new Set(ended.map((task) => task.id));
      return;
    }
    for (const task of ended) {
      if (seen.has(task.id)) continue;
      seen.add(task.id);
      const { t, text } = words.current;
      const title = text(task.title);
      if (task.status === "succeeded")
        notify.current({
          tone: "ok",
          text: t("tasks.doneNotice", {
            title,
            message:
              (task.message && text(task.message)) || t("tasks.succeeded"),
          }),
        });
      else if (task.status === "failed")
        notify.current({
          tone: "ng",
          text: t("tasks.failedNotice", {
            title,
            reason: task.message
              ? text(task.message)
              : t("tasks.unknownReason"),
          }),
        });
    }
  }, []);
  useEffect(() => {
    if (!desktop) return;
    let live = true;
    let stop: (() => void) | undefined;
    void listen<Tasks>(tasksChanged, (event) => accept(event.payload))
      .then((unlisten) => {
        if (!live) return unlisten();
        stop = unlisten;
        return call("tasks_list").then((snapshot) => {
          if (live) accept(snapshot);
        });
      })
      .catch((e) => console.error(e));
    return () => {
      live = false;
      stop?.();
    };
  }, [accept]);
  const run = useCallback(
    (request: Promise<Tasks>) =>
      request
        .then(accept)
        .catch((e) => notify.current({ tone: "ng", text: errorText(e) })),
    [accept],
  );
  const cancel = useCallback(
    (id: number) => run(call("tasks_cancel", { id })),
    [run],
  );
  const clear = useCallback(() => run(call("tasks_clear")), [run]);
  return { tasks, cancel, clear };
}

const Context = createContext<ReturnType<typeof useTaskState> | null>(null);
export function useTasks() {
  const state = useContext(Context);
  // i18n-exempt 开发期断言，缺少上下文属于编码错误
  if (!state) throw new Error("缺少后台任务上下文");
  return state;
}
export function TasksProvider({ children }: { children: ReactNode }) {
  return <Context.Provider value={useTaskState()}>{children}</Context.Provider>;
}
