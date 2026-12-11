import { useEffect, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Alert, Card, EmptyState, Text } from "qing-steel";
import { AppWindow } from "lucide-react";
import {
  createHashRouter,
  Navigate,
  Route,
  RouterProvider,
  Routes,
  useLocation,
} from "react-router-dom";
import { AppProvider, useApp } from "./state";
import { TasksProvider } from "./tasks";
import { ShortcutsProvider } from "./shortcuts";
import { LeavePageGuard, UnsavedProvider } from "./unsaved";
import { ActionLink } from "./common";
import { modules } from "../product/pages";
import { PackageImports } from "./PackageImports";
import { LinkHandler } from "./links";
import {
  mainWindow,
  projectParam,
  windowLabel,
  windowPages,
  windowParams,
} from "./windows";
import { CrashPrompt } from "../pages/DiagnosticsUpload";
import { RecoveryNotice } from "./recovery";
import { desktop } from "../desktop";
import { I18nProvider, useI18n } from "../i18n";
import { Sidebar } from "../layout/Sidebar";
import { Frame } from "../layout/Frame";
import { ErrorBoundary } from "../layout/ErrorBoundary";
import { TaskCenter } from "../layout/TaskCenter";
import { ProjectsPage } from "../pages/ProjectsPage";
import { SettingsPage } from "../pages/SettingsPage";
import { LicensePage } from "../pages/LicensePage";
import { AboutPage } from "../pages/AboutPage";

function Home() {
  const { projects, active } = useApp();
  const { t } = useI18n();
  if (desktop && !projects.value && !projects.error)
    return (
      <Text as="p" role="status">
        {t("shell.openingWorkspace")}
      </Text>
    );
  return (
    <Navigate
      replace
      to={active && modules.length ? modules[0].path : "/projects"}
    />
  );
}
function Messages() {
  const { license, update, settings } = useApp();
  const { t } = useI18n();
  const { pathname } = useLocation();
  const [dismissedUpdate, dismiss] = useState<string>();
  const state = license.value?.state;
  return (
    <>
      {!desktop && <Alert tone="info">{t("shell.browserPreview")}</Alert>}
      {settings.error && pathname !== "/settings" && (
        <Alert
          tone="warn"
          action={<ActionLink to="/settings">{t("shell.settings")}</ActionLink>}
        >
          {settings.error}
        </Alert>
      )}
      {license.error && pathname !== "/license" && (
        <Alert
          tone="warn"
          action={
            <ActionLink to="/license">{t("shell.viewLicense")}</ActionLink>
          }
        >
          {t("shell.licenseUnreadable", { error: license.error })}
        </Alert>
      )}
      {state &&
        state !== "valid" &&
        state !== "unconfigured" &&
        pathname !== "/license" && (
          <Alert
            tone="warn"
            action={
              <ActionLink to="/license">{t("shell.viewLicense")}</ActionLink>
            }
          >
            {license.value?.message}
          </Alert>
        )}
      {update.value?.status === "available" &&
        dismissedUpdate !== update.value.version &&
        pathname !== "/about" && (
          <Alert
            tone="info"
            action={
              <ActionLink to="/about">{t("shell.viewUpdate")}</ActionLink>
            }
            onClose={() => dismiss(update.value?.version)}
          >
            {t("update.available", { version: update.value.version ?? "" })}
          </Alert>
        )}
    </>
  );
}
function Shell() {
  const location = useLocation();
  const contentRef = useRef<HTMLElement>(null);
  return (
    <Frame>
      <LeavePageGuard />
      <LinkHandler />
      <TaskCenter />
      <div className="shell">
        <Sidebar contentRef={contentRef} />
        <main id="main-content" className="main-content" ref={contentRef}>
          <div className="page-content">
            <Messages />
            <PackageImports />
            <CrashPrompt />
            <RecoveryNotice />
            <ErrorBoundary key={location.pathname}>
              <Routes>
                <Route path="/" element={<Home />} />
                <Route path="/projects" element={<ProjectsPage />} />
                {modules.map(({ path, page: Page }) => (
                  <Route key={path} path={path} element={<Page />} />
                ))}
                <Route path="/settings" element={<SettingsPage />} />
                <Route path="/license" element={<LicensePage />} />
                <Route path="/about" element={<AboutPage />} />
                <Route path="*" element={<Navigate to="/" replace />} />
              </Routes>
            </ErrorBoundary>
          </div>
        </main>
      </div>
    </Frame>
  );
}
function Router() {
  const [router] = useState(() =>
    createHashRouter([{ path: "*", element: <Shell /> }]),
  );
  return <RouterProvider router={router} />;
}
function MissingWindow({ message }: { message: string }) {
  return (
    <Card>
      <EmptyState icon={<AppWindow />} title={message} />
    </Card>
  );
}

function AuxiliaryShell() {
  const location = useLocation();
  const { t } = useI18n();
  const { projects, active } = useApp();
  const entry = windowPages.find((w) => w.path === location.pathname);
  const params = windowParams(location.search);
  const bound = params[projectParam] !== undefined;
  const [title, setTitle] = useState(document.title);
  useEffect(() => {
    if (!desktop) return;
    let live = true;
    getCurrentWindow()
      .title()
      .then((text) => {
        if (live) setTitle(text.replace(/^\*/, ""));
      })
      .catch((e) => console.error(e));
    return () => {
      live = false;
    };
  }, []);
  let content;
  if (!entry) content = <MissingWindow message={t("window.unknown")} />;
  else if (bound && projects.value && !active)
    content = <MissingWindow message={t("window.projectGone")} />;
  else if (bound && !active) content = null;
  else content = <entry.page />;
  return (
    <Frame title={title}>
      <main id="main-content" className="main-content">
        <div className="page-content">
          <RecoveryNotice />
          <ErrorBoundary key={location.pathname}>{content}</ErrorBoundary>
        </div>
      </main>
    </Frame>
  );
}

function AuxiliaryRouter() {
  const [router] = useState(() =>
    createHashRouter([{ path: "*", element: <AuxiliaryShell /> }]),
  );
  return <RouterProvider router={router} />;
}

// 辅助窗口：只渲染所属类型登记的页面，没有侧栏和主窗口的提示；绑定项目时以该项目为当前项目
function AuxiliaryApp() {
  const [project] = useState(() => {
    const search = window.location.hash.split("?")[1] ?? "";
    return windowParams(search)[projectParam];
  });
  return (
    <I18nProvider>
      <AppProvider auxiliary project={project}>
        <TasksProvider>
          <ShortcutsProvider>
            <UnsavedProvider>
              <AuxiliaryRouter />
            </UnsavedProvider>
          </ShortcutsProvider>
        </TasksProvider>
      </AppProvider>
    </I18nProvider>
  );
}

export default function App() {
  if (windowLabel() !== mainWindow) return <AuxiliaryApp />;
  return (
    <I18nProvider>
      <AppProvider>
        <TasksProvider>
          <ShortcutsProvider>
            <UnsavedProvider>
              <Router />
            </UnsavedProvider>
          </ShortcutsProvider>
        </TasksProvider>
      </AppProvider>
    </I18nProvider>
  );
}
