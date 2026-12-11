import { useEffect, useRef } from "react";
import { useNavigate } from "react-router-dom";
import { useSnackbar, type SnackbarMessage } from "qing-steel";
import { listen } from "@tauri-apps/api/event";
import { useApp } from "./state";
import {
  call,
  desktop,
  projectsImported,
  type PackageImport,
} from "../desktop";
import { useI18n, type I18n } from "../i18n";

function message(
  results: PackageImport[],
  view: () => void,
  { t, text }: I18n,
): SnackbarMessage {
  const parts: string[] = [];
  const imported = results.flatMap((r) =>
    r.status === "imported" ? [r.project.name] : [],
  );
  if (imported.length === 1)
    parts.push(t("imports.one", { name: imported[0] }));
  else if (imported.length)
    parts.push(
      t("imports.many", {
        count: imported.length,
        names: imported.join(t("common.listSeparator")),
      }),
    );
  for (const r of results)
    if (r.status === "failed")
      parts.push(t("imports.failed", { file: r.file, error: text(r.error) }));
  const failed = results.some((r) => r.status === "failed");
  return {
    text: parts.join(t("common.sentenceSeparator")),
    tone: failed ? "ng" : "ok",
    duration: failed ? 0 : undefined,
    action: imported.length
      ? { label: t("imports.view"), onClick: view }
      : undefined,
  };
}

export function PackageImports() {
  const { show } = useSnackbar();
  const navigate = useNavigate();
  const { projects } = useApp();
  const i18n = useI18n();
  const latest = useRef({ show, navigate, refresh: projects.refresh, i18n });
  useEffect(() => {
    latest.current = { show, navigate, refresh: projects.refresh, i18n };
  });
  useEffect(() => {
    if (!desktop) return;
    let live = true;
    let stop: (() => void) | undefined;
    const take = () =>
      call("projects_take_imported")
        .then((results) => {
          if (!results.length) return;
          const { show, refresh, i18n } = latest.current;
          if (results.some((r) => r.status === "imported")) void refresh();
          show(
            message(results, () => latest.current.navigate("/projects"), i18n),
          );
        })
        .catch((e) => console.error(e));
    void listen(projectsImported, () => void take())
      .then((unlisten) => {
        if (!live) return unlisten();
        stop = unlisten;
        void take();
      })
      .catch((e) => console.error(e));
    return () => {
      live = false;
      stop?.();
    };
  }, []);
  return null;
}
