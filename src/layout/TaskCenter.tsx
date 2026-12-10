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
import { TitlebarContent } from "./TitlebarContent";

const ended = {
  succeeded: { label: "已完成", tone: "ok" },
  failed: { label: "失败", tone: "ng" },
  cancelled: { label: "已取消", tone: "off" },
} satisfies Record<
  Exclude<TaskStatus, "running">,
  { label: string; tone: StatusBadgeTone }
>;

function TaskRow({ task }: { task: Task }) {
  const { projects } = useApp();
  const { cancel } = useTasks();
  const live = projects.value?.projects.find((p) => p.id === task.projectId);
  const removed = task.projectName
    ? `${task.projectName}（已删除）`
    : "已删除的项目";
  const project =
    task.projectId === null ? "不属于项目" : (live?.name ?? removed);
  const status = task.status === "running" ? null : ended[task.status];
  const detail = status
    ? task.message !== status.label && task.message
    : task.step;
  return (
    <li className="task-row">
      <Stack justify="space-between" wrap={false}>
        <Text className="task-title">
          <strong>{task.title}</strong>
        </Text>
        {status ? (
          <StatusBadge tone={status.tone}>{status.label}</StatusBadge>
        ) : (
          <Button
            size="sm"
            variant="text"
            disabled={task.cancelRequested}
            aria-label={`取消${task.title}`}
            onClick={() => void cancel(task.id)}
          >
            {task.cancelRequested ? "正在取消" : "取消"}
          </Button>
        )}
      </Stack>
      <Text variant="label" muted>
        项目：{project}
      </Text>
      {!status && (
        <Progress
          label={`${task.title}进度`}
          value={
            task.progress === null
              ? undefined
              : Math.round(task.progress * 100)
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
  if (!tasks.length) return null;
  const running = tasks.filter((task) => task.status === "running").length;
  const Icon = running ? LoaderCircle : ListChecks;
  return (
    <TitlebarContent slot="actions">
      <Popover
        title="后台任务"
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
            {running ? `${running} 个任务进行中` : "后台任务"}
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
            清除已结束
          </Button>
        </Stack>
      </Popover>
    </TitlebarContent>
  );
}
