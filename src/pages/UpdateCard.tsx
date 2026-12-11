import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { Button, Card, Dialog, Progress, Stack, Text } from "qing-steel";
import { Failure } from "../app/common";
import { useApp } from "../app/state";
import { useUnsaved } from "../app/unsaved";
import {
  call,
  desktop,
  errorText,
  updateProgressChanged,
  type UpdateProgress,
} from "../desktop";
import { useI18n } from "../i18n";

function useUpdateProgress() {
  const [progress, setProgress] = useState<UpdateProgress>();
  const revision = useRef(-1);
  const accept = useCallback((next: UpdateProgress | null) => {
    if (!next || next.revision <= revision.current) return;
    revision.current = next.revision;
    setProgress(next);
  }, []);
  useEffect(() => {
    if (!desktop) return;
    let live = true;
    let stop: (() => void) | undefined;
    const subscribe = async () => {
      const unlisten = await listen<UpdateProgress>(
        updateProgressChanged,
        (event) => accept(event.payload),
      );
      if (!live) return unlisten();
      stop = unlisten;
      const snapshot = await call("update_progress");
      if (live) accept(snapshot);
    };
    subscribe().catch((e) => console.error(e));
    return () => {
      live = false;
      stop?.();
    };
  }, [accept]);
  return progress;
}

function InstallProgress({ progress }: { progress?: UpdateProgress }) {
  const { t, number, bytes } = useI18n();
  if (progress?.phase === "downloading") {
    const { version, downloaded, total } = progress;
    const percent = total
      ? Math.min(100, Math.floor((downloaded / total) * 100))
      : null;
    return (
      <Stack direction="column" align="stretch">
        <Progress
          label={t("update.downloadProgress")}
          value={total ? Math.min(downloaded, total) : undefined}
          max={total ?? undefined}
        />
        <Text as="p" role="status">
          {percent === null
            ? t("update.downloaded", { version, downloaded: bytes(downloaded) })
            : t("update.downloading", {
                version,
                percent: number(percent / 100, { style: "percent" }),
                downloaded: bytes(downloaded),
                total: bytes(total!),
              })}
        </Text>
      </Stack>
    );
  }
  if (progress?.phase === "installing")
    return (
      <Stack direction="column" align="stretch">
        <Progress label={t("update.installProgress")} />
        <Text as="p" role="status">
          {t("update.installing", { version: progress.version })}
        </Text>
      </Stack>
    );
  return null;
}

export function UpdateCard() {
  const { update } = useApp();
  const progress = useUpdateProgress();
  const [checking, setChecking] = useState(false);
  const [starting, setStarting] = useState(false);
  const [confirmVersion, setConfirmVersion] = useState<string>();
  const [error, setError] = useState("");
  const { t } = useI18n();
  const { guard } = useUnsaved();
  const busy =
    starting ||
    progress?.phase === "downloading" ||
    progress?.phase === "installing";
  const failure =
    progress?.phase === "failed" ? progress : { version: "", error: "" };
  const check = async () => {
    setChecking(true);
    setError("");
    await update.refresh();
    setChecking(false);
  };
  const install = async (expectedVersion: string) => {
    if (busy) return;
    setStarting(true);
    setError("");
    try {
      await call("update_install", { expectedVersion });
    } catch (e) {
      setError(errorText(e));
    } finally {
      setStarting(false);
    }
  };
  return (
    <Card title={t("update.title")}>
      <Text as="p">
        {update.value?.status === "available"
          ? t("update.available", { version: update.value.version ?? "" })
          : t(
              update.value?.status === "current"
                ? "update.current"
                : update.value?.status === "unconfigured"
                  ? "update.unconfigured"
                  : desktop
                    ? update.error
                      ? "update.unavailable"
                      : "update.waiting"
                    : "update.browser",
            )}
      </Text>
      {update.value?.notes && (
        <Text as="p" className="release-notes">
          {update.value.notes}
        </Text>
      )}
      <InstallProgress progress={progress} />
      <Failure text={update.error} />
      {failure.error && (
        <Failure
          text={t("update.failed", {
            version: failure.version,
            error: failure.error,
          })}
          retry={
            busy || checking
              ? undefined
              : () => void guard("update", () => install(failure.version))
          }
        />
      )}
      <Failure text={error === failure.error ? "" : error} />
      <Stack>
        <Button
          disabled={!desktop || checking || busy}
          onClick={() => void check()}
        >
          {t(checking ? "update.checking" : "update.check")}
        </Button>
        {update.value?.status === "available" && (
          <Button
            variant="filled"
            onClick={() => setConfirmVersion(update.value?.version)}
            disabled={busy || checking}
          >
            {t(busy ? "update.updating" : "update.install")}
          </Button>
        )}
      </Stack>
      {confirmVersion && confirmVersion === update.value?.version && (
        <Dialog
          open
          title={t("update.confirmTitle")}
          onOpenChange={(open) => {
            if (!open) setConfirmVersion(undefined);
          }}
          footer={
            <>
              <Button onClick={() => setConfirmVersion(undefined)}>
                {t("update.later")}
              </Button>
              <Button
                variant="filled"
                disabled={busy}
                onClick={() => {
                  setConfirmVersion(undefined);
                  void guard("update", () => install(confirmVersion));
                }}
              >
                {t("update.confirm")}
              </Button>
            </>
          }
        >
          {t("update.confirmBody", { version: confirmVersion })}
        </Dialog>
      )}
    </Card>
  );
}
