import { Suspense, useEffect, useRef, useState } from "react";
import { Alert, Text } from "qing-steel";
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
import { mainWindow, windowLabel } from "./windows";
import { AuxiliaryApp } from "./AuxiliaryApp";
import { CrashPrompt } from "../pages/DiagnosticsUpload";
import { RecoveryNotice } from "./recovery";
import { desktop } from "../desktop";
import { I18nProvider, rememberedLanguage, useI18n } from "../i18n";
import { Sidebar } from "../layout/Sidebar";
import { Frame } from "../layout/Frame";
import { ErrorBoundary } from "../layout/ErrorBoundary";
import { TaskCenter } from "../layout/TaskCenter";
import { ProjectsPage } from "../pages/ProjectsPage";
import {
  lazyPage,
  PageFallback,
  prefetchWhenIdle,
  type LazyPage,
} from "./lazy";

const SettingsPage = lazyPage(() =>
  import("../pages/SettingsPage").then((m) => m.SettingsPage),
);
const LicensePage = lazyPage(() =>
  import("../pages/LicensePage").then((m) => m.LicensePage),
);
const AboutPage = lazyPage(() =>
  import("../pages/AboutPage").then((m) => m.AboutPage),
);
const productPages = modules.map((module) => ({
  path: module.path,
  Page: module.load ? lazyPage(module.load) : module.page,
}));
const prefetched = [
  ...productPages.map(({ Page }) => Page),
  SettingsPage,
  AboutPage,
  LicensePage,
].filter((page): page is LazyPage => "preload" in page);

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
  const { t, text } = useI18n();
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
            {license.value && text(license.value.message)}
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
  useEffect(() => prefetchWhenIdle(prefetched), []);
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
              <Suspense fallback={<PageFallback />}>
                <Routes>
                  <Route path="/" element={<Home />} />
                  <Route path="/projects" element={<ProjectsPage />} />
                  {productPages.map(({ path, Page }) => (
                    <Route key={path} path={path} element={<Page />} />
                  ))}
                  <Route path="/settings" element={<SettingsPage />} />
                  <Route path="/license" element={<LicensePage />} />
                  <Route path="/about" element={<AboutPage />} />
                  <Route path="*" element={<Navigate to="/" replace />} />
                </Routes>
              </Suspense>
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
function MainApp() {
  const [language, setLanguage] = useState(rememberedLanguage);
  return (
    <I18nProvider locale={language === "system" ? undefined : language}>
      <AppProvider onLanguage={setLanguage}>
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

export default function App() {
  return windowLabel() === mainWindow ? <MainApp /> : <AuxiliaryApp />;
}
