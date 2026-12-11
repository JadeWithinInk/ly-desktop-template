import { useEffect, useRef } from "react";
import { useSnackbar } from "qing-steel";
import { call, desktop } from "../desktop";
import { useI18n } from "../i18n";

const HEARTBEAT_MS = 5_000;

export function installHeartbeat() {
  if (!desktop) return;
  const beat = () => {
    call("webview_heartbeat", {
      visible: document.visibilityState === "visible",
    }).catch(() => {});
  };
  beat();
  window.setInterval(beat, HEARTBEAT_MS);
  document.addEventListener("visibilitychange", beat);
}

export function RecoveryNotice() {
  const { show } = useSnackbar();
  const { t } = useI18n();
  const latest = useRef({ show, t });
  useEffect(() => {
    latest.current = { show, t };
  });
  useEffect(() => {
    if (!desktop) return;
    call("webview_recovery_take")
      .then((notice) => {
        if (!notice) return;
        const { show, t } = latest.current;
        show({
          tone: "warn",
          text: t(
            notice.lostUnsaved
              ? `recovery.${notice.reason}Lost`
              : `recovery.${notice.reason}`,
          ),
          duration: notice.lostUnsaved ? 0 : undefined,
        });
      })
      .catch((e) => console.error(e));
  }, []);
  return null;
}
