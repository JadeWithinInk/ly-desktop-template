import { ListChecks, LoaderCircle } from "lucide-react";
import {
  Button,
  Popover,
  Progress,
  Stack,
  StatusBadge,
  Text,
  type StatusBadgeTone,
} from "qing-steel";
import { useApp } from "../app/state";
import { useTasks } from "../app/tasks";
import type { Task, TaskStatus } from "../desktop";
import { useI18n, type Key } from "../i18n";
import { TitlebarContent } from "./TitlebarContent";

const ended = {
  succeeded: { label: "tasks.succeeded", tone: "ok" },
  failed: { label: "tasks.failed", tone: "ng" },
  cancelled: { label: "tasks.cancelled", tone: "off" },
} satisfies Record<
  Exclude<TaskStatus, "running">,
  { label: Key; tone: StatusBadgeTone }
>;

function TaskRow({ task }: { task: Task }) {
  const { projects } = useApp();
  const { cancel } = useTasks();
  const { t, text } = useI18n();
  const live = projects.value?.projects.find((p) => p.id === task.projectId);
  const title = text(task.title);
  const message = task.message === null ? null : text(task.message);
  const removed = task.projectName
    ? t("tasks.removedProject", { name: task.projectName })
    : t("tasks.removedUnnamed");
  const project =
    task.projectId === null ? t("tasks.noProject") : (live?.name ?? removed);
  const status = task.status === "running" ? null : ended[task.status];
  const label = status && t(status.label);
  const detail = status ? message !== label && message : text(task.step);
  return (
    <li className="task-row">
      <Stack justify="space-between" wrap={false}>
        <Text className="task-title">
          <strong>{title}</strong>
        </Text>
        {status ? (
          <StatusBadge tone={status.tone}>{label}</StatusBadge>
        ) : (
          <Button
            size="sm"
            variant="text"
            disabled={task.cancelRequested}
            aria-label={t("tasks.cancelTask", { title })}
            onClick={() => void cancel(task.id)}
          >
            {t(task.cancelRequested ? "tasks.cancelling" : "tasks.cancel")}
          </Button>
        )}
      </Stack>
      <Text variant="label" muted>
        {t("tasks.project", { project })}
      </Text>
      {!status && (
        <Progress
          label={t("tasks.progress", { title })}
          value={
            task.progress === null ? undefined : Math.round(task.progress * 100)
          }
        />
      )}
      {detail && (
        <Text as="p" variant="label" muted={task.status !== "failed"}>
          {detail}
        </Text>
      )}
    </li>
  );
}

export function TaskCenter() {
  const { tasks, clear } = useTasks();
  const { t } = useI18n();
  if (!tasks.length) return null;
  const running = tasks.filter((task) => task.status === "running").length;
  const Icon = running ? LoaderCircle : ListChecks;
  return (
    <TitlebarContent slot="actions">
      <Popover
        title={t("tasks.title")}
        align="end"
        className="task-center"
        trigger={
          <Button
            size="sm"
            variant="text"
            leadingIcon={
              <Icon className={running ? "qs-ic task-spin" : "qs-ic"} />
            }
          >
            {running
              ? t("tasks.running", { count: running })
              : t("tasks.title")}
          </Button>
        }
      >
        <ul className="task-list">
          {tasks.map((task) => (
            <TaskRow key={task.id} task={task} />
          ))}
        </ul>
        <Stack justify="flex-end">
          <Button
            size="sm"
            variant="text"
            disabled={running === tasks.length}
            onClick={() => void clear()}
          >
            {t("tasks.clear")}
          </Button>
        </Stack>
      </Popover>
    </TitlebarContent>
  );
}
