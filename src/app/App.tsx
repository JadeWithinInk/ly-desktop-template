import { useRef, useState } from "react";
import { Alert, Text } from "qing-steel";
import {
  HashRouter,
  Navigate,
  Route,
  Routes,
  useLocation,
} from "react-router-dom";
import { AppProvider, useApp } from "./state";
import { TasksProvider } from "./tasks";
import { ActionLink } from "./common";
import { modules } from "./modules";
import { PackageImports } from "./PackageImports";
import { desktop } from "../desktop";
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
  if (desktop && !projects.value && !projects.error)
    return (
      <Text as="p" role="status">
        正在打开工作区…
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
  const { pathname } = useLocation();
  const [dismissedUpdate, dismiss] = useState<string>();
  const state = license.value?.state;
  return (
    <>
      {!desktop && (
        <Alert tone="info">
          浏览器预览 · 项目文件、本机授权及系统服务需要桌面应用。
        </Alert>
      )}
      {settings.error && pathname !== "/settings" && (
        <Alert
          tone="warn"
          action={<ActionLink to="/settings">设置</ActionLink>}
        >
          {settings.error}
        </Alert>
      )}
      {license.error && pathname !== "/license" && (
        <Alert
          tone="warn"
          action={<ActionLink to="/license">查看授权</ActionLink>}
        >
          无法读取授权状态：{license.error}
        </Alert>
      )}
      {state &&
        state !== "valid" &&
        state !== "unconfigured" &&
        pathname !== "/license" && (
          <Alert
            tone="warn"
            action={<ActionLink to="/license">查看授权</ActionLink>}
          >
            {license.value?.message}
          </Alert>
        )}
      {update.value?.status === "available" &&
        dismissedUpdate !== update.value.version &&
        pathname !== "/about" && (
          <Alert
            tone="info"
            action={<ActionLink to="/about">查看更新</ActionLink>}
            onClose={() => dismiss(update.value?.version)}
          >
            发现新版本 {update.value.version}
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
      <TaskCenter />
      <div className="shell">
        <Sidebar contentRef={contentRef} />
        <main id="main-content" className="main-content" ref={contentRef}>
          <div className="page-content">
            <Messages />
            <PackageImports />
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
export default function App() {
  return (
    <AppProvider>
      <TasksProvider>
        <HashRouter>
          <Shell />
        </HashRouter>
      </TasksProvider>
    </AppProvider>
  );
}
