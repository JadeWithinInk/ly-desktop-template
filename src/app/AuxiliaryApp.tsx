import { Suspense, useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Card, EmptyState } from "qing-steel";
import { AppWindow } from "lucide-react";
import {
  createHashRouter,
  RouterProvider,
  useLocation,
} from "react-router-dom";
import { AppProvider, useApp } from "./state";
import { TasksProvider } from "./tasks";
import { ShortcutsProvider } from "./shortcuts";
import { UnsavedProvider } from "./unsaved";
import { RecoveryNotice } from "./recovery";
import { lazyPage, PageFallback } from "./lazy";
import { projectParam, windowPages, windowParams } from "./windows";
import { desktop } from "../desktop";
import { I18nProvider, rememberedLanguage, useI18n } from "../i18n";
import { Frame } from "../layout/Frame";
import { ErrorBoundary } from "../layout/ErrorBoundary";

const pages = windowPages.map(({ path, load, page }) => ({
  path,
  Page: load ? lazyPage(load) : page,
}));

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
  const entry = pages.find((w) => w.path === location.pathname);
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
  else content = <entry.Page />;
  return (
    <Frame title={title}>
      <main id="main-content" className="main-content">
        <div className="page-content">
          <RecoveryNotice />
          <ErrorBoundary key={location.pathname}>
            <Suspense fallback={<PageFallback />}>{content}</Suspense>
          </ErrorBoundary>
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
export function AuxiliaryApp() {
  const [language, setLanguage] = useState(rememberedLanguage);
  const [project] = useState(() => {
    const search = window.location.hash.split("?")[1] ?? "";
    return windowParams(search)[projectParam];
  });
  return (
    <I18nProvider locale={language === "system" ? undefined : language}>
      <AppProvider auxiliary project={project} onLanguage={setLanguage}>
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
