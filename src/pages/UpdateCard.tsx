import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  Button,
  Card,
  Dialog,
  Progress,
  SegmentedControl,
  Stack,
  Text,
} from "qing-steel";
import { Failure } from "../app/common";
import { useApp } from "../app/state";
import { useUnsaved } from "../app/unsaved";
import {
  call,
  desktop,
  errorText,
  updateProgressChanged,
  type UpdateChannel,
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

const channelOptions = [
  { value: "stable", label: "update.channelStable" },
  { value: "beta", label: "update.channelBeta" },
] as const;

function ChannelPicker({ disabled }: { disabled: boolean }) {
  const { update, settings } = useApp();
  const { t } = useI18n();
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const selected = settings.value?.updateChannel ?? "stable";
  const offered = update.value?.channels ?? [];
  if (selected === "beta" && update.value?.channel === "stable")
    return <Text as="p">{t("update.channelFallback")}</Text>;
  if (!offered.includes("beta")) return null;
  const choose = async (channel: UpdateChannel) => {
    setSaving(true);
    setError("");
    try {
      settings.accept(await call("set_update_channel", { channel }));
      await update.refresh();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setSaving(false);
    }
  };
  return (
    <Stack direction="column" align="stretch" wrap={false}>
      <SegmentedControl
        label={t("update.channel")}
        value={selected}
        options={channelOptions.map(({ value, label }) => ({
          value,
          label: t(label),
        }))}
        disabled={disabled || saving}
        onValueChange={(value) => {
          const option = channelOptions.find((o) => o.value === value);
          if (option && option.value !== selected) void choose(option.value);
        }}
      />
      <Text as="p">
        {t(
          selected === "beta"
            ? "update.channelBetaHint"
            : "update.channelStableHint",
        )}
      </Text>
      <Failure text={error} />
    </Stack>
  );
}

export function UpdateCard() {
  const { update } = useApp();
  const progress = useUpdateProgress();
  const [checking, setChecking] = useState(false);
  const [starting, setStarting] = useState(false);
  const [confirmVersion, setConfirmVersion] = useState<string>();
  const [error, setError] = useState("");
  const { t, text } = useI18n();
  const { guard } = useUnsaved();
  const busy =
    starting ||
    progress?.phase === "downloading" ||
    progress?.phase === "installing";
  const failure =
    progress?.phase === "failed"
      ? { version: progress.version, error: text(progress.error) }
      : { version: "", error: "" };
  const rollback = update.value?.rollback === true;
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
          ? t(rollback ? "update.rollbackAvailable" : "update.available", {
              version: update.value.version ?? "",
            })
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
      <ChannelPicker disabled={!desktop || checking || busy} />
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
            {t(
              busy
                ? "update.updating"
                : rollback
                  ? "update.rollback"
                  : "update.install",
            )}
          </Button>
        )}
      </Stack>
      {confirmVersion && confirmVersion === update.value?.version && (
        <Dialog
          open
          title={
            rollback
              ? t("update.rollbackTitle", { version: confirmVersion })
              : t("update.confirmTitle")
          }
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
          {t(rollback ? "update.rollbackBody" : "update.confirmBody", {
            version: confirmVersion,
          })}
        </Dialog>
      )}
    </Card>
  );
}
