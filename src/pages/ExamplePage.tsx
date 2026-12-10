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

function ProjectNote({ projectId }: { projectId: string }) {
  const [note, setNote] = useState<ExampleNote | null>(null);
  const [draft, setDraft] = useState("");
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const [retry, setRetry] = useState(0);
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
      title="项目备注"
      description="备注保存在项目内，随项目复制和导出；保存时间只记录在本机。"
    >
      <Stack direction="column" align="stretch" wrap={false}>
        <TextArea
          label="备注"
          rows={4}
          maxLength={2000}
          value={draft}
          disabled={!note || saving}
          onChange={(event) => setDraft(event.target.value)}
        />
        <Text as="p" variant="label" muted>
          {note?.savedHereAt
            ? "本机上次保存：" + new Date(note.savedHereAt).toLocaleString()
            : "尚未在本机保存"}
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
            保存备注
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
      title="示例报告"
      description="后台分步生成报告，写入启动时所属的项目。生成中可以取消，切换到其他项目后报告仍写回原项目。"
    >
      <Stack direction="column" align="stretch" wrap={false}>
        {running ? (
          <>
            <Progress
              label="报告生成进度"
              value={
                running.progress === null
                  ? undefined
                  : Math.round(running.progress * 100)
              }
            />
            <Text as="p" variant="label" muted>
              {running.cancelRequested ? "正在取消…" : running.step}
            </Text>
          </>
        ) : report ? (
          <pre className="report-text">{report}</pre>
        ) : (
          <Text as="p" variant="label" muted>
            尚未生成报告
          </Text>
        )}
        <Failure text={error} />
        <Stack>
          <Button
            variant="tonal"
            disabled={!desktop || !!running || starting}
            onClick={() => void start()}
          >
            生成报告
          </Button>
          {running && (
            <Button
              variant="text"
              disabled={running.cancelRequested}
              onClick={() => void cancel(running.id)}
            >
              取消生成
            </Button>
          )}
        </Stack>
      </Stack>
    </Card>
  );
}

export function ExamplePage() {
  const { active } = useApp();
  return (
    <>
      <PageHeading title="工作台" />
      {active ? (
        <>
          <Card title="当前项目">
            <dl className="detail-list">
              <dt>名称</dt>
              <dd>{active.name}</dd>
              <dt>编号</dt>
              <dd>
                <Text variant="data">{active.id}</Text>
              </dd>
              <dt>描述</dt>
              <dd>{active.description || "未填写"}</dd>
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
            title="尚未打开项目"
            description="选择或新建一个项目后，可在这里查看项目内容。"
            action={<ProjectLink />}
          />
        </Card>
      )}
    </>
  );
}
