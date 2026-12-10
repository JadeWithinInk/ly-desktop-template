import type { Project, Projects } from "../desktop";
import type { I18n } from "../i18n";

export const recentLimit = 5;

export const openedAt = (snapshot: Projects | null, id: string) =>
  snapshot?.openedAt?.[id];

export function byRecent(snapshot: Projects | null): Project[] {
  const rank = (p: Project) => openedAt(snapshot, p.id) ?? -1;
  return [...(snapshot?.projects ?? [])].sort((a, b) => rank(b) - rank(a));
}

export function projectOptions(snapshot: Projects | null, t: I18n["t"]) {
  const option = (p: Project) => ({ value: p.id, label: p.name });
  const all = snapshot?.projects ?? [];
  const recent = byRecent(snapshot)
    .filter((p) => openedAt(snapshot, p.id) !== undefined)
    .slice(0, recentLimit);
  if (!recent.length) return all.map(option);
  const rest = all.filter((p) => !recent.includes(p));
  return [
    { label: t("nav.recent"), options: recent.map(option) },
    ...(rest.length
      ? [{ label: t("nav.others"), options: rest.map(option) }]
      : []),
  ];
}
