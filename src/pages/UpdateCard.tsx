import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { Button, Card, Dialog, Progress, Stack, Text } from "qing-steel";
import { Failure } from "../app/common";
import { useApp } from "../app/state";
import {
  call,
  desktop,
  errorText,
  updateProgressChanged,
  type UpdateProgress,
} from "../desktop";

const size = (bytes: number) => `${(bytes / 1048576).toFixed(1)} MB`;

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
  if (progress?.phase === "downloading") {
    const { version, downloaded, total } = progress;
    const percent = total
      ? Math.min(100, Math.floor((downloaded / total) * 100))
      : null;
    return (
      <Stack direction="column" align="stretch">
        <Progress
          label="更新下载进度"
          value={total ? Math.min(downloaded, total) : undefined}
          max={total ?? undefined}
        />
        <Text as="p" role="status">
          {percent === null
            ? `正在下载 ${version}：已下载 ${size(downloaded)}`
            : `正在下载 ${version}：${percent}%（${size(downloaded)} / ${size(total!)}）`}
        </Text>
      </Stack>
    );
  }
  if (progress?.phase === "installing")
    return (
      <Stack direction="column" align="stretch">
        <Progress label="更新安装进度" />
        <Text as="p" role="status">
          {progress.version}{" "}
          下载完成，正在校验更新包签名。校验通过后应用会自动关闭并运行安装程序，安装完成后重新打开。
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
    <Card title="在线更新">
      <Text as="p">
        {update.value?.status === "available"
          ? "发现新版本 " + update.value.version
          : update.value?.status === "current"
            ? "当前已是最新版本"
            : update.value?.status === "unconfigured"
              ? "此应用尚未配置更新源。"
              : desktop
                ? update.error
                  ? "未取得可用更新。"
                  : "等待更新检查结果。"
                : "在桌面应用中检查更新。"}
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
          text={`${failure.version} 未安装，继续使用当前版本。${failure.error}`}
          retry={
            busy || checking ? undefined : () => void install(failure.version)
          }
        />
      )}
      <Failure text={error === failure.error ? "" : error} />
      <Stack>
        <Button
          disabled={!desktop || checking || busy}
          onClick={() => void check()}
        >
          {checking ? "正在检查…" : "检查更新"}
        </Button>
        {update.value?.status === "available" && (
          <Button
            variant="filled"
            onClick={() => setConfirmVersion(update.value?.version)}
            disabled={busy || checking}
          >
            {busy ? "正在更新…" : "安装更新"}
          </Button>
        )}
      </Stack>
      {confirmVersion && confirmVersion === update.value?.version && (
        <Dialog
          open
          title="下载并安装更新？"
          onOpenChange={(open) => {
            if (!open) setConfirmVersion(undefined);
          }}
          footer={
            <>
              <Button onClick={() => setConfirmVersion(undefined)}>
                稍后
              </Button>
              <Button
                variant="filled"
                disabled={busy}
                onClick={() => {
                  setConfirmVersion(undefined);
                  void install(confirmVersion);
                }}
              >
                下载并安装
              </Button>
            </>
          }
        >
          应用将下载 {confirmVersion}{" "}
          更新包并校验签名，下载期间可以继续使用。校验通过后应用会自动关闭并运行安装程序，安装完成后重新打开，请先保存正在编辑的内容。
        </Dialog>
      )}
    </Card>
  );
}
