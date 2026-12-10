import { useEffect, useState } from "react";
import { FolderOpen } from "lucide-react";
import {
  Button,
  Card,
  EmptyState,
  Progress,
  Stack,
  Text,
  TextArea,
} from "qing-steel";
import { useApp } from "../app/state";
import { useTasks } from "../app/tasks";
import { Failure, PageHeading, ProjectLink } from "../app/common";
import { call, desktop, errorText, type ExampleNote } from "../desktop";
import { useI18n } from "../i18n";

function ProjectNote({ projectId }: { projectId: string }) {
  const [note, setNote] = useState<ExampleNote | null>(null);
  const [draft, setDraft] = useState("");
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const [retry, setRetry] = useState(0);
  const { t, date } = useI18n();
  useEffect(() => {
    if (!desktop) return;
    let active = true;
    call("example_note_read")
      .then((loaded) => {
        if (active && loaded?.projectId === projectId) {
          setNote(loaded);
          setDraft(loaded.text);
          setError("");
        }
      })
      .catch((cause) => {
        if (active) setError(errorText(cause));
      });
    return () => {
      active = false;
    };
  }, [projectId, retry]);
  async function save() {
    if (!note) return;
    setSaving(true);
    setError("");
    try {
      setNote(
        await call("example_note_write", {
          projectId: note.projectId,
          text: draft,
        }),
      );
    } catch (cause) {
      setError(errorText(cause));
    } finally {
      setSaving(false);
    }
  }
  return (
    <Card
      title={t("example.note.title")}
      description={t("example.note.description")}
    >
      <Stack direction="column" align="stretch" wrap={false}>
        <TextArea
          label={t("example.note.label")}
          rows={4}
          maxLength={2000}
          value={draft}
          disabled={!note || saving}
          onChange={(event) => setDraft(event.target.value)}
        />
        <Text as="p" variant="label" muted>
          {note?.savedHereAt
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
            disabled={!note || saving || draft === note.text}
            onClick={() => void save()}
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
  const { t } = useI18n();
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
                : running.step}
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
