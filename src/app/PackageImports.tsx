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

function message(results: PackageImport[], view: () => void): SnackbarMessage {
  const parts: string[] = [];
  const imported = results.flatMap((r) =>
    r.status === "imported" ? [r.project.name] : [],
  );
  if (imported.length === 1) parts.push(`已导入项目“${imported[0]}”`);
  else if (imported.length)
    parts.push(`已导入 ${imported.length} 个项目：${imported.join("、")}`);
  for (const r of results)
    if (r.status === "failed") parts.push(`无法导入 ${r.file}：${r.error}`);
  const failed = results.some((r) => r.status === "failed");
  return {
    text: parts.join("；"),
    tone: failed ? "ng" : "ok",
    duration: failed ? 0 : undefined,
    action: imported.length ? { label: "查看项目", onClick: view } : undefined,
  };
}

export function PackageImports() {
  const { show } = useSnackbar();
  const navigate = useNavigate();
  const { projects } = useApp();
  const latest = useRef({ show, navigate, refresh: projects.refresh });
  useEffect(() => {
    latest.current = { show, navigate, refresh: projects.refresh };
  });
  useEffect(() => {
    if (!desktop) return;
    let live = true;
    let stop: (() => void) | undefined;
    const take = () =>
      call("projects_take_imported")
        .then((results) => {
          if (!results.length) return;
          const { show, refresh } = latest.current;
          if (results.some((r) => r.status === "imported")) void refresh();
          show(message(results, () => latest.current.navigate("/projects")));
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
