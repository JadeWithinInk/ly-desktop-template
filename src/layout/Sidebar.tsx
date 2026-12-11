import { useState, type RefObject } from "react";
import { Link, matchPath, useLocation, useNavigate } from "react-router-dom";
import {
  FolderKanban,
  Info,
  KeyRound,
  Settings,
  type LucideIcon,
} from "lucide-react";
import { NavigationDrawer, Select, useSnackbar } from "qing-steel";
import { useApp } from "../app/state";
import { useUnsaved } from "../app/unsaved";
import { modules } from "../product/pages";
import { projectOptions } from "../app/recent";
import { errorText } from "../desktop";
import { useI18n, type Key } from "../i18n";

export const navItems: {
  path: string;
  title: Key;
  icon: LucideIcon;
  group: Key;
}[] = [
  {
    path: "/projects",
    title: "nav.projects",
    icon: FolderKanban,
    group: "nav.workspace",
  },
  ...modules.map((module) => ({ ...module, group: "nav.workspace" as const })),
  {
    path: "/settings",
    title: "nav.settings",
    icon: Settings,
    group: "nav.app",
  },
  { path: "/license", title: "nav.license", icon: KeyRound, group: "nav.app" },
  { path: "/about", title: "nav.about", icon: Info, group: "nav.app" },
];

export function Sidebar({
  contentRef,
}: {
  contentRef: RefObject<HTMLElement | null>;
}) {
  const { projects: snapshot, active, changeProjects, projectBusy } = useApp();
  const [collapsed, setCollapsed] = useState(false);
  const navigate = useNavigate();
  const { pathname } = useLocation();
  const { t } = useI18n();
  const current =
    navItems.find(({ path }) => matchPath(path, pathname))?.path ?? "";
  const { show } = useSnackbar();
  const { guard } = useUnsaved();
  return (
    <NavigationDrawer
      label={t("nav.label")}
      items={navItems.map(({ path, title, icon: Icon, group }) => ({
        value: path,
        href: path,
        label: t(title),
        icon: <Icon className="qs-ic" />,
        group: t(group),
      }))}
      value={current}
      collapsed={collapsed}
      onCollapsedChange={setCollapsed}
      contentRef={contentRef}
      expandLabel={t("nav.expand")}
      collapseLabel={t("nav.collapse")}
      renderLink={({ href, ...props }) => <Link to={href} {...props} />}
      header={
        !collapsed && (
          <div className="project-switch">
            <Select
              label={t("nav.currentProject")}
              placeholder={t("nav.noProject")}
              value={active?.id ?? ""}
              disabled={!snapshot.value?.projects.length || projectBusy}
              options={projectOptions(snapshot.value, t)}
              onValueChange={(id) => {
                if (id !== active?.id)
                  void guard("switchProject", async () => {
                    await changeProjects("projects_switch", { id });
                    await navigate(modules[0]?.path ?? "/projects");
                  }).catch((e) => show({ text: errorText(e), tone: "ng" }));
              }}
            />
          </div>
        )
      }
    />
  );
}
