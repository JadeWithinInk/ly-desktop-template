import type { Project, Projects } from "../desktop";

export const recentLimit = 5;

const openedTime = new Intl.DateTimeFormat("zh-CN", {
  dateStyle: "medium",
  timeStyle: "short",
});

export const openedAt = (snapshot: Projects | null, id: string) =>
  snapshot?.openedAt?.[id];

export const formatOpened = (time: number) => openedTime.format(time);

export function byRecent(snapshot: Projects | null): Project[] {
  const rank = (p: Project) => openedAt(snapshot, p.id) ?? -1;
  return [...(snapshot?.projects ?? [])].sort((a, b) => rank(b) - rank(a));
}

export function projectOptions(snapshot: Projects | null) {
  const option = (p: Project) => ({ value: p.id, label: p.name });
  const all = snapshot?.projects ?? [];
  const recent = byRecent(snapshot)
    .filter((p) => openedAt(snapshot, p.id) !== undefined)
    .slice(0, recentLimit);
  if (!recent.length) return all.map(option);
  const rest = all.filter((p) => !recent.includes(p));
  return [
    { label: "最近打开", options: recent.map(option) },
    ...(rest.length ? [{ label: "其他项目", options: rest.map(option) }] : []),
  ];
}
