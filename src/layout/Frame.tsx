import { useEffect, useState, type ReactNode } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Copy, Minus, Square, X } from "lucide-react";
import { AppBar, IconButton, Stack, Text, useSnackbar } from "qing-steel";
import { useApp } from "../app/state";
import { useUnsaved } from "../app/unsaved";
import { desktop, errorText } from "../desktop";
import { useI18n } from "../i18n";
import { TitlebarSlots } from "./TitlebarContent";
import { SkipLink } from "../app/a11y";

export function Frame({ children }: { children: ReactNode }) {
  const { info } = useApp();
  const { t } = useI18n();
  const { entries: unsaved } = useUnsaved();
  const name = info.value?.name ?? document.title;
  const { show } = useSnackbar();
  const [details, setDetails] = useState<HTMLDivElement | null>(null);
  const [actions, setActions] = useState<HTMLDivElement | null>(null);
  const [maximized, setMaximized] = useState(false);
  const [win] = useState(() => (desktop ? getCurrentWindow() : null));
  useEffect(() => {
    if (!win) return;
    let live = true;
    let seq = 0;
    const refresh = () => {
      const n = ++seq;
      void win
        .isMaximized()
        .then((v) => {
          if (live && n === seq) setMaximized(v);
        })
        .catch((e) => console.error(e));
    };
    refresh();
    let stop: (() => void) | undefined;
    void win
      .onResized(refresh)
      .then((unlisten) => {
        if (live) stop = unlisten;
        else unlisten();
      })
      .catch((e) => console.error(e));
    return () => {
      live = false;
      stop?.();
    };
  }, [win]);
  const run = (p: Promise<unknown>) => {
    void p.catch((e) => show({ tone: "ng", text: errorText(e) }));
  };
  return (
    <TitlebarSlots.Provider value={{ details, actions }}>
      <div className="frame">
        <SkipLink />
        <AppBar
          className="titlebar"
          title={
            <Stack wrap={false} style={{ gap: "var(--space-8)" }}>
              <Text className="titlebar-name" title={name}>
                <strong>{name}</strong>
              </Text>
              {info.value?.version && (
                <Text variant="label" muted>
                  {info.value.version}
                </Text>
              )}
              {unsaved.length > 0 && (
                <Text
                  variant="label"
                  className="unsaved-mark"
                  title={t("unsaved.indicatorHint", {
                    items: unsaved
                      .map((entry) => entry.label)
                      .join(t("common.listSeparator")),
                  })}
                >
                  <span>{t("unsaved.indicator")}</span>
                  <span className="qs-sr-only">
                    {t("a11y.unsavedItems", {
                      items: unsaved
                        .map((entry) => entry.label)
                        .join(t("common.listSeparator")),
                    })}
                  </span>
                </Text>
              )}
              <div data-slot ref={setDetails} />
            </Stack>
          }
          navigation={
            <img
              className="brand-mark"
              src="/app-icon.png"
              alt=""
              draggable={false}
            />
          }
          actions={
            <>
              <div data-slot ref={setActions} />
              {win && (
                <Stack wrap={false}>
                  <IconButton
                    size="sm"
                    aria-label={t("window.minimize")}
                    title={t("window.minimize")}
                    onClick={() => run(win.minimize())}
                  >
                    <Minus className="qs-ic" />
                  </IconButton>
                  <IconButton
                    size="sm"
                    aria-label={t(
                      maximized ? "window.restore" : "window.maximize",
                    )}
                    title={t(maximized ? "window.restore" : "window.maximize")}
                    onClick={() => run(win.toggleMaximize())}
                  >
                    {maximized ? (
                      <Copy className="qs-ic" />
                    ) : (
                      <Square className="qs-ic" />
                    )}
                  </IconButton>
                  <IconButton
                    size="sm"
                    tone="danger"
                    aria-label={t("window.close")}
                    title={t("window.close")}
                    onClick={() => run(win.close())}
                  >
                    <X className="qs-ic" />
                  </IconButton>
                </Stack>
              )}
            </>
          }
          onMouseDown={(e) => {
            if (
              !win ||
              e.button !== 0 ||
              !(e.target instanceof Element) ||
              e.target.closest("[data-slot], button, a")
            )
              return;
            run(e.detail === 2 ? win.toggleMaximize() : win.startDragging());
          }}
        />
        {children}
      </div>
    </TitlebarSlots.Provider>
  );
}
