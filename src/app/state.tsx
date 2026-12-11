import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { SnackbarProvider, ThemeProvider } from "qing-steel";
import { listen } from "@tauri-apps/api/event";
import {
  call,
  desktop,
  errorText,
  type CommandArgs,
  type CommandResult,
  type CommandWith,
  type Projects,
  type Settings,
  type Theme,
  projectsChanged,
  settingsChanged,
} from "../desktop";
import {
  isLocale,
  loadLocale,
  localeOf,
  rememberLanguage,
  useI18n,
  type Language,
} from "../i18n";

const olderProjects = (next: Projects, current: Projects) =>
  next.revision < current.revision;

function useDesktopResource<K extends CommandWith<{ args: [] }>>(
  command: K,
  clearOnError = false,
  outdated?: (next: CommandResult<K>, current: CommandResult<K>) => boolean,
  enabled = true,
) {
  type T = CommandResult<K>;
  const [value, setValue] = useState<T | null>(null);
  const [error, setError] = useState("");
  const sequence = useRef(0);
  const latest = useRef<T | null>(null);
  const accept = useCallback(
    (next: T) => {
      if (latest.current !== null && outdated?.(next, latest.current)) return;
      latest.current = next;
      sequence.current++;
      setValue(next);
      setError("");
    },
    [outdated],
  );
  const refresh = useCallback(async () => {
    if (!desktop || !enabled) return;
    const current = ++sequence.current;
    try {
      const result = await call(command);
      if (sequence.current === current) accept(result);
    } catch (cause) {
      if (sequence.current === current) {
        if (clearOnError) {
          latest.current = null;
          setValue(null);
        }
        setError(errorText(cause));
      }
    }
  }, [command, accept, clearOnError, enabled]);
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- 挂载与命令变化时拉取最新数据；setState 在异步结果返回后才发生
    void refresh();
    return () => {
      // eslint-disable-next-line react-hooks/exhaustive-deps -- 需要读取卸载时的最新序号，使在途请求作废
      sequence.current++;
    };
  }, [refresh]);
  return { value, error, refresh, accept };
}

const ignoreLanguage = () => {};

export type AppScope = {
  // 辅助窗口不检查授权和更新，这些提示只在主窗口显示
  auxiliary?: boolean;
  // 绑定项目的辅助窗口以该项目为当前项目，不跟随主窗口切换
  project?: string;
  onLanguage?: (language: Language) => void;
};

function useDesktopState({
  auxiliary = false,
  project,
  onLanguage = ignoreLanguage,
}: AppScope) {
  const projects = useDesktopResource("projects_list", false, olderProjects);
  const settings = useDesktopResource("get_settings");
  const license = useDesktopResource(
    "license_status",
    false,
    undefined,
    !auxiliary,
  );
  const update = useDesktopResource(
    "update_check",
    true,
    undefined,
    !auxiliary,
  );
  const info = useDesktopResource("app_info");
  const { t } = useI18n();
  const [projectBusy, setProjectBusy] = useState(false);
  const mutating = useRef(false);
  async function changeProjects<K extends CommandWith<{ result: Projects }>>(
    command: K,
    ...args: CommandArgs<K>
  ) {
    if (mutating.current) throw new Error(t("shell.projectBusy"));
    mutating.current = true;
    setProjectBusy(true);
    try {
      projects.accept(await call(command, ...args));
    } finally {
      mutating.current = false;
      setProjectBusy(false);
    }
  }
  const acceptProjects = projects.accept;
  useEffect(() => {
    if (!desktop) return;
    let live = true;
    let stop: (() => void) | undefined;
    void listen<Projects>(projectsChanged, (event) =>
      acceptProjects(event.payload),
    )
      .then((unlisten) => {
        if (live) stop = unlisten;
        else unlisten();
      })
      .catch((e) => console.error(e));
    return () => {
      live = false;
      stop?.();
    };
  }, [acceptProjects]);
  const acceptSettings = settings.accept;
  useEffect(() => {
    if (!desktop) return;
    let live = true;
    let stop: (() => void) | undefined;
    void listen<Settings>(settingsChanged, (event) =>
      acceptSettings(event.payload),
    )
      .then((unlisten) => {
        if (live) stop = unlisten;
        else unlisten();
      })
      .catch((e) => console.error(e));
    return () => {
      live = false;
      stop?.();
    };
  }, [acceptSettings]);
  const theme = settings.value?.theme ?? "system";
  async function setTheme(next: Theme) {
    settings.accept(
      desktop ? await call("set_theme", { theme: next }) : { theme: next },
    );
  }
  const savedLanguage = settings.value?.language;
  const language: Language =
    savedLanguage && isLocale(savedLanguage) ? savedLanguage : "system";
  useEffect(() => {
    if (savedLanguage === undefined) return;
    rememberLanguage(language);
    onLanguage(language);
  }, [savedLanguage, language, onLanguage]);
  async function setLanguage(next: Language) {
    await loadLocale(localeOf(next)).catch(() => {});
    settings.accept(
      desktop
        ? await call("set_language", { language: next })
        : { ...(settings.value ?? { theme }), language: next },
    );
  }
  const refreshLicense = license.refresh;
  const warningAt = license.value?.warningAt;
  const expiresAt = license.value?.expiresAt;
  useEffect(() => {
    if (!desktop || auxiliary) return;
    const refresh = () => {
      if (document.visibilityState !== "hidden") void refreshLicense();
    };
    const interval = window.setInterval(refresh, 30_000);
    const timers = [warningAt, expiresAt]
      .map((time) => (time ? Date.parse(time) - Date.now() : NaN))
      .filter((delay) => delay > 0 && delay < 2_147_483_647)
      .map((delay) => window.setTimeout(refresh, delay + 50));
    window.addEventListener("focus", refresh);
    document.addEventListener("visibilitychange", refresh);
    return () => {
      window.clearInterval(interval);
      timers.forEach((id) => window.clearTimeout(id));
      window.removeEventListener("focus", refresh);
      document.removeEventListener("visibilitychange", refresh);
    };
  }, [refreshLicense, warningAt, expiresAt, auxiliary]);
  return {
    projects,
    settings,
    info,
    license,
    update,
    theme,
    setTheme,
    language,
    setLanguage,
    projectBusy,
    changeProjects,
    active:
      projects.value?.projects.find(
        (p) => p.id === (project ?? projects.value?.activeId),
      ) ?? null,
  };
}

const Context = createContext<ReturnType<typeof useDesktopState> | null>(null);
export function useApp() {
  const state = useContext(Context);
  // i18n-exempt 开发期断言，缺少上下文属于编码错误
  if (!state) throw new Error("缺少应用上下文");
  return state;
}
export function AppProvider({
  children,
  ...scope
}: { children: ReactNode } & AppScope) {
  const state = useDesktopState(scope);
  return (
    <Context.Provider value={state}>
      <ThemeProvider theme={state.theme} className="app-theme">
        <SnackbarProvider>{children}</SnackbarProvider>
      </ThemeProvider>
    </Context.Provider>
  );
}
