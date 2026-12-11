import { useEffect, useRef, useState } from "react";
import { AppWindow, FolderOpen, Redo2, Undo2 } from "lucide-react";
import {
  Button,
  Card,
  EmptyState,
  IconButton,
  Progress,
  Stack,
  Text,
  TextArea,
  useSnackbar,
} from "qing-steel";
import { useApp } from "../app/state";
import { useTasks } from "../app/tasks";
import { Failure, PageHeading, ProjectLink } from "../app/common";
import { useUndoHistory, useUndoShortcuts } from "../app/editing";
import { formatShortcut } from "../app/shortcuts";
import { useUnsavedChanges } from "../app/unsaved";
import { openWindow, projectParam } from "../app/windows";
import { call, desktop, errorText } from "../desktop";
import type { ExampleNote } from "./types";
import { useI18n } from "../i18n";

// inWindow：在绑定项目的备注窗口中，按项目编号读取，不提供再开新窗口的按钮
export function ProjectNote({
  projectId,
  inWindow = false,
}: {
  projectId: string;
  inWindow?: boolean;
}) {
  const [note, setNote] = useState<ExampleNote | null>(null);
  const draft = useUndoHistory("");
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const [retry, setRetry] = useState(0);
  const editor = useRef<HTMLDivElement>(null);
  const { t, date } = useI18n();
  const { show } = useSnackbar();
  const { reset } = draft;
  const shown = useRef<string | null>(null);
  const dirty = useRef(false);
  useEffect(() => {
    dirty.current = draft.dirty;
  });
  useEffect(() => {
    // 回到窗口时重新读取，另一个窗口保存的备注随之显示；有未保存的修改时不覆盖
    const refresh = () => {
      if (!dirty.current) setRetry((n) => n + 1);
    };
    window.addEventListener("focus", refresh);
    return () => window.removeEventListener("focus", refresh);
  }, []);
  useEffect(() => {
    if (!desktop) return;
    let active = true;
    const read = inWindow
      ? call("example_note_load", { projectId })
      : call("example_note_read");
    read
      .then((loaded) => {
        if (active && loaded?.projectId === projectId) {
          setNote(loaded);
          if (shown.current !== loaded.text && !dirty.current) {
            shown.current = loaded.text;
            reset(loaded.text);
          }
          setError("");
        }
      })
      .catch((cause) => {
        if (active) setError(errorText(cause));
      });
    return () => {
      active = false;
    };
  }, [projectId, retry, reset, inWindow]);
  async function save() {
    if (!note) return;
    const { value: text, version } = draft;
    setSaving(true);
    setError("");
    try {
      const saved = await call("example_note_write", {
        projectId: note.projectId,
        text,
      });
      shown.current = saved.text;
      setNote(saved);
      draft.markSaved(version);
    } catch (cause) {
      setError(errorText(cause));
      throw cause;
    } finally {
      setSaving(false);
    }
  }
  useUnsavedChanges(`example-note:${projectId}`, !!note && draft.dirty, {
    label: t("example.note.title"),
    save,
    discard: () => note && reset(note.text),
  });
  useUndoShortcuts(draft, { inInput: editor, enabled: !!note && !saving });
  const hint = (action: string, keys: string) =>
    t("shortcuts.hint", { action, keys: formatShortcut(keys, t) });
  return (
    <Card
      title={t("example.note.title")}
      description={t("example.note.description")}
      actions={
        <Stack wrap={false}>
          {!inWindow && (
            <IconButton
              size="sm"
              aria-label={t("window.openInNewWindow")}
              title={t("window.openInNewWindow")}
              disabled={!desktop}
              onClick={() =>
                void openWindow("note", { [projectParam]: projectId }).catch(
                  (cause) =>
                    show({
                      tone: "ng",
                      text: t("window.openFailed", {
                        error: errorText(cause),
                      }),
                    }),
                )
              }
            >
              <AppWindow className="qs-ic" />
            </IconButton>
          )}
          <IconButton
            size="sm"
            aria-label={t("history.undo")}
            title={hint(t("history.undo"), "Ctrl+Z")}
            disabled={!note || saving || !draft.canUndo}
            onClick={draft.undo}
          >
            <Undo2 className="qs-ic" />
          </IconButton>
          <IconButton
            size="sm"
            aria-label={t("history.redo")}
            title={hint(t("history.redo"), "Ctrl+Y")}
            disabled={!note || saving || !draft.canRedo}
            onClick={draft.redo}
          >
            <Redo2 className="qs-ic" />
          </IconButton>
        </Stack>
      }
    >
      <Stack direction="column" align="stretch" wrap={false}>
        <div ref={editor}>
          <TextArea
            label={t("example.note.label")}
            rows={4}
            maxLength={2000}
            value={draft.value}
            disabled={!note || saving}
            onChange={(event) => draft.set(event.target.value, "typing")}
          />
        </div>
        <Text as="p" variant="label" muted>
          {draft.dirty && note
            ? t("example.note.unsaved")
            : note?.savedHereAt
              ? t("example.note.savedAt", {
                  time: date(note.savedHereAt, "timestamp"),
                })
              : t("example.note.neverSaved")}
        </Text>
        <Failure
          text={error}
          retry={!note ? () => setRetry((n) => n + 1) : undefined}
        />
        <div>
          <Button
            variant="tonal"
            title={hint(t("example.note.save"), "Ctrl+S")}
            disabled={!note || saving || !draft.dirty}
            onClick={() => void save().catch(() => {})}
          >
            {t("example.note.save")}
          </Button>
        </div>
      </Stack>
    </Card>
  );
}

function ExampleReport({ projectId }: { projectId: string }) {
  const { tasks, cancel } = useTasks();
  const [report, setReport] = useState<string | null>(null);
  const [error, setError] = useState("");
  const [starting, setStarting] = useState(false);
  const { t, text } = useI18n();
  const task = tasks.find(
    (t) => t.module === "example-note" && t.projectId === projectId,
  );
  const running = task?.status === "running" ? task : null;
  const finished = task?.status === "succeeded" ? task.id : null;
  useEffect(() => {
    if (!desktop) return;
    let active = true;
    call("example_note_read")
      .then((loaded) => {
        if (active && loaded?.projectId === projectId) setReport(loaded.report);
      })
      .catch((cause) => {
        if (active) setError(errorText(cause));
      });
    return () => {
      active = false;
    };
  }, [projectId, finished]);
  async function start() {
    setStarting(true);
    setError("");
    try {
      await call("example_report_start", { projectId });
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setStarting(false);
    }
  }
  return (
    <Card
      title={t("example.report.title")}
      description={t("example.report.description")}
    >
      <Stack direction="column" align="stretch" wrap={false}>
        {running ? (
          <>
            <Progress
              label={t("example.report.progress")}
              value={
                running.progress === null
                  ? undefined
                  : Math.round(running.progress * 100)
              }
            />
            <Text as="p" variant="label" muted>
              {running.cancelRequested
                ? t("example.report.cancelling")
                : text(running.step)}
            </Text>
          </>
        ) : report ? (
          <pre className="report-text">{report}</pre>
        ) : (
          <Text as="p" variant="label" muted>
            {t("example.report.empty")}
          </Text>
        )}
        <Failure text={error} />
        <Stack>
          <Button
            variant="tonal"
            disabled={!desktop || !!running || starting}
            onClick={() => void start()}
          >
            {t("example.report.start")}
          </Button>
          {running && (
            <Button
              variant="text"
              disabled={running.cancelRequested}
              onClick={() => void cancel(running.id)}
            >
              {t("example.report.cancel")}
            </Button>
          )}
        </Stack>
      </Stack>
    </Card>
  );
}

export function ExamplePage() {
  const { active } = useApp();
  const { t } = useI18n();
  return (
    <>
      <PageHeading title={t("example.title")} />
      {active ? (
        <>
          <Card title={t("example.project.title")}>
            <dl className="detail-list">
              <dt>{t("example.project.name")}</dt>
              <dd>{active.name}</dd>
              <dt>{t("example.project.id")}</dt>
              <dd>
                <Text variant="data">{active.id}</Text>
              </dd>
              <dt>{t("example.project.description")}</dt>
              <dd>
                {active.description || t("example.project.noDescription")}
              </dd>
            </dl>
            <ProjectLink />
          </Card>
          <ProjectNote key={active.id} projectId={active.id} />
          <ExampleReport key={`report-${active.id}`} projectId={active.id} />
        </>
      ) : (
        <Card>
          <EmptyState
            icon={<FolderOpen />}
            title={t("example.empty.title")}
            description={t("example.empty.description")}
            action={<ProjectLink />}
          />
        </Card>
      )}
    </>
  );
}
