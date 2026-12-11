import { useCallback, useEffect, useState } from "react";
import {
  Alert,
  Button,
  Checkbox,
  Dialog,
  Progress,
  Stack,
  Text,
  TextArea,
  TextField,
} from "qing-steel";
import { Send } from "lucide-react";
import { Failure } from "../app/common";
import { useTasks } from "../app/tasks";
import {
  call,
  desktop,
  diagnosticsUploadModule,
  errorText,
  type UploadStatus,
} from "../desktop";
import { useI18n } from "../i18n";

export function useUploadStatus() {
  const [status, setStatus] = useState<UploadStatus | null>(null);
  const [error, setError] = useState("");
  const refresh = useCallback(async () => {
    if (!desktop) return;
    try {
      setStatus(await call("diagnostics_upload_status"));
      setError("");
    } catch (e) {
      setError(errorText(e));
    }
  }, []);
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- 挂载时拉取回传状态；setState 在异步结果返回后才发生
    void refresh();
  }, [refresh]);
  return { status, setStatus, error, refresh };
}

export function SendDialog({
  status,
  afterCrash,
  onClose,
  onStarted,
}: {
  status: UploadStatus;
  afterCrash: boolean;
  onClose: () => void;
  onStarted?: () => void;
}) {
  const [description, setDescription] = useState("");
  const [contact, setContact] = useState("");
  const [starting, setStarting] = useState(false);
  const [error, setError] = useState("");
  const { t, rich, text } = useI18n();
  const send = async () => {
    setStarting(true);
    setError("");
    try {
      await call("diagnostics_upload_start", {
        description,
        contact,
        afterCrash,
      });
      onStarted?.();
      onClose();
    } catch (e) {
      setError(errorText(e));
      setStarting(false);
    }
  };
  return (
    <Dialog
      open
      size="lg"
      title={t("diagnostics.sendTitle")}
      onOpenChange={(open) => {
        if (!open && !starting) onClose();
      }}
      footer={
        <>
          <Button disabled={starting} onClick={onClose}>
            {t("diagnostics.cancel")}
          </Button>
          <Button
            variant="filled"
            disabled={starting}
            onClick={() => void send()}
          >
            {t(starting ? "diagnostics.sending" : "diagnostics.confirmSend")}
          </Button>
        </>
      }
    >
      <Stack direction="column" align="stretch" wrap={false}>
        <Text as="p">
          {t("diagnostics.sendIntro", {
            destination: status.destination ?? "",
          })}
        </Text>
        <ul>
          {status.contents.map((item) => (
            <li key={item.path}>
              {rich("diagnostics.contentItem", {
                path: <Text variant="data">{item.path}</Text>,
                description: text(item.description),
              })}
            </li>
          ))}
        </ul>
        <Text as="p">{t("diagnostics.sendExtra")}</Text>
        <Text as="p">{t("diagnostics.excludedTitle")}</Text>
        <ul>
          {status.excluded
            .map((item) => text(item))
            .map((item) => (
              <li key={item}>{item}</li>
            ))}
        </ul>
        <TextArea
          label={t("diagnostics.descriptionLabel")}
          placeholder={t("diagnostics.descriptionPlaceholder")}
          maxLength={status.descriptionLimit}
          rows={4}
          value={description}
          disabled={starting}
          onChange={(e) => setDescription(e.target.value)}
        />
        <TextField
          label={t("diagnostics.contactLabel")}
          description={t("diagnostics.contactHint")}
          autoComplete="off"
          maxLength={status.contactLimit}
          value={contact}
          disabled={starting}
          onChange={(e) => setContact(e.target.value)}
        />
        <Failure text={error} />
      </Stack>
    </Dialog>
  );
}

function LatestUpload() {
  const { tasks } = useTasks();
  const { t, text } = useI18n();
  const task = tasks.find((task) => task.module === diagnosticsUploadModule);
  if (!task) return null;
  if (task.status === "running")
    return (
      <Stack direction="column" align="stretch">
        <Progress
          label={t("diagnostics.uploadProgress")}
          value={
            task.progress === null ? undefined : Math.round(task.progress * 100)
          }
        />
        {text(task.step) && (
          <Text as="p" role="status">
            {text(task.step)}
          </Text>
        )}
      </Stack>
    );
  if (task.status === "succeeded")
    return <Alert tone="ok">{task.message && text(task.message)}</Alert>;
  if (task.status === "failed")
    return <Failure text={task.message ? text(task.message) : ""} />;
  return (
    <Text as="p" muted>
      {t("diagnostics.uploadCancelled")}
    </Text>
  );
}

export function UploadSection() {
  const { status, setStatus, error, refresh } = useUploadStatus();
  const { tasks } = useTasks();
  const [composing, setComposing] = useState(false);
  const [saving, setSaving] = useState(false);
  const [settingError, setSettingError] = useState("");
  const { t, text } = useI18n();
  if (!status?.configured) return <Failure text={error} />;
  if (status.problem)
    return (
      <Alert tone="warn">
        {t("diagnostics.misconfigured", { problem: text(status.problem) })}
      </Alert>
    );
  const sending = tasks.some(
    (task) =>
      task.module === diagnosticsUploadModule && task.status === "running",
  );
  const toggle = async (enabled: boolean) => {
    setSaving(true);
    setSettingError("");
    try {
      setStatus(await call("diagnostics_auto_send_set", { enabled }));
    } catch (e) {
      setSettingError(errorText(e));
    } finally {
      setSaving(false);
    }
  };
  return (
    <Stack direction="column" align="stretch" wrap={false}>
      <LatestUpload />
      <Checkbox
        label={t("diagnostics.autoSend")}
        checked={status.autoSend}
        disabled={saving}
        onCheckedChange={(enabled) => void toggle(enabled)}
      />
      <Text as="p" variant="label" muted>
        {t("diagnostics.autoSendHint")}
      </Text>
      <Failure text={settingError} />
      <div>
        <Button
          variant="outlined"
          leadingIcon={<Send className="qs-ic" />}
          disabled={sending}
          onClick={() => setComposing(true)}
        >
          {t(sending ? "diagnostics.sending" : "diagnostics.send")}
        </Button>
      </div>
      {composing && (
        <SendDialog
          status={status}
          afterCrash={false}
          onClose={() => setComposing(false)}
          onStarted={() => void refresh()}
        />
      )}
    </Stack>
  );
}

export function CrashPrompt() {
  const { status, setStatus } = useUploadStatus();
  const [reviewing, setReviewing] = useState(false);
  const [error, setError] = useState("");
  const { t, date } = useI18n();
  const crash = status?.configured && !status.problem && status.pendingCrash;
  if (!status || !crash) return null;
  const dismiss = async () => {
    setError("");
    try {
      setStatus(await call("diagnostics_crash_dismiss"));
    } catch (e) {
      setError(errorText(e));
    }
  };
  if (reviewing)
    return (
      <SendDialog status={status} afterCrash onClose={() => void dismiss()} />
    );
  const facts = crash.startedAt
    ? { version: crash.version, time: date(crash.startedAt) }
    : null;
  return (
    <Dialog
      open
      title={t("diagnostics.crashTitle")}
      onOpenChange={(open) => {
        if (!open) void dismiss();
      }}
      footer={
        <>
          <Button onClick={() => void dismiss()}>
            {t("diagnostics.crashDecline")}
          </Button>
          <Button variant="filled" onClick={() => setReviewing(true)}>
            {t("diagnostics.crashReview")}
          </Button>
        </>
      }
    >
      <Text as="p">
        {facts
          ? t(
              crash.ending === "panicked"
                ? "diagnostics.crashPanicBody"
                : "diagnostics.crashBody",
              facts,
            )
          : t("diagnostics.crashUnknownBody")}
      </Text>
      <Failure text={error} />
    </Dialog>
  );
}
