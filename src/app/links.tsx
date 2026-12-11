import { useEffect, useRef } from "react";
import { useNavigate } from "react-router-dom";
import { useSnackbar } from "qing-steel";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { useApp } from "./state";
import { useUnsaved } from "./unsaved";
import { modules } from "../product/pages";
import {
  call,
  desktop,
  errorText,
  linksReceived,
  type LinkRequest,
} from "../desktop";
import { useI18n } from "../i18n";

const framePages = ["/projects", "/settings", "/license", "/about"];
export const linkPages = () => [
  ...framePages,
  ...modules.map((module) => module.path),
];

// Rust 已按白名单校验动作与参数，这里只实现交给界面的内置动作，并按已知页面核对路径
export function LinkHandler() {
  const navigate = useNavigate();
  const { show } = useSnackbar();
  const { t } = useI18n();
  const { active, changeProjects } = useApp();
  const { guard } = useUnsaved();
  const latest = useRef({ navigate, show, t, active, changeProjects, guard });
  useEffect(() => {
    latest.current = { navigate, show, t, active, changeProjects, guard };
  });
  useEffect(() => {
    if (!desktop) return;
    let live = true;
    let stop: (() => void) | undefined;
    let queue = Promise.resolve();
    const handle = async ({ action, params }: LinkRequest) => {
      const { navigate, show, t, active, changeProjects, guard } =
        latest.current;
      try {
        if (action === "open-project") {
          const id = params.project;
          if (active?.id !== id) {
            const switched = await guard("switchProject", () =>
              changeProjects("projects_switch", { id }),
            );
            if (!switched) return;
          }
          await navigate("/");
        } else if (action === "open-page") {
          if (linkPages().includes(params.path)) await navigate(params.path);
          else
            show({
              tone: "warn",
              text: t("links.unknownPage", { path: params.path }),
            });
        } else {
          // i18n-exempt 开发期诊断，Rust 登记了界面未实现的动作
          console.warn("界面未实现的链接动作", action);
        }
      } catch (cause) {
        show({
          tone: "ng",
          text: t("links.failed", { error: errorText(cause) }),
        });
      }
    };
    const take = () => {
      queue = queue.then(async () => {
        try {
          for (const link of await call("links_take"))
            if (live) await handle(link);
        } catch (e) {
          console.error(e);
        }
      });
    };
    void getCurrentWebviewWindow()
      .listen(linksReceived, take)
      .then((unlisten) => {
        if (!live) return unlisten();
        stop = unlisten;
        take();
      })
      .catch((e) => console.error(e));
    return () => {
      live = false;
      stop?.();
    };
  }, []);
  return null;
}
