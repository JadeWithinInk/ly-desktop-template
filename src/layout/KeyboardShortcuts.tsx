import { useRef, useState, type KeyboardEvent } from "react";
import { useNavigate } from "react-router-dom";
import { Button, Chip, Dialog, Text, TextField, useSnackbar } from "qing-steel";
import { focusMain, mainContentId } from "../app/a11y";
import { byRecent } from "../app/recent";
import {
  describeShortcuts,
  formatShortcut,
  useShortcut,
  useShortcutRegistry,
  type ShortcutScope,
} from "../app/shortcuts";
import { useApp } from "../app/state";
import { useUnsaved } from "../app/unsaved";
import { errorText } from "../desktop";
import { useI18n } from "../i18n";
import { modules } from "../product/pages";
import { navItems } from "./Sidebar";

const focusable =
  "a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex='-1'])";

function regions() {
  return [
    document.querySelector<HTMLElement>(".titlebar"),
    document.querySelector<HTMLElement>(".qs-navigation"),
    document.getElementById(mainContentId),
  ].filter(
    (region): region is HTMLElement =>
      !!region &&
      (region.id === mainContentId || !!region.querySelector(focusable)),
  );
}

function cycleRegion(step: 1 | -1) {
  const all = regions();
  if (!all.length) return;
  const current = all.findIndex((r) => r.contains(document.activeElement));
  const next =
    current < 0
      ? step > 0
        ? 0
        : all.length - 1
      : (current + step + all.length) % all.length;
  const region = all[next];
  if (region.id === mainContentId) return focusMain();
  (
    region.querySelector<HTMLElement>("[aria-current='page']") ??
    region.querySelector<HTMLElement>(focusable)
  )?.focus();
}

const scopes: { scope: ShortcutScope; label: "page" | "global" }[] = [
  { scope: "page", label: "page" },
  { scope: "global", label: "global" },
];

function ShortcutHelp({ onClose }: { onClose: () => void }) {
  const registry = useShortcutRegistry();
  const { t } = useI18n();
  const [entries] = useState(() => describeShortcuts(registry.list()));
  return (
    <Dialog
      open
      size="md"
      title={t("keyboard.help.title")}
      description={t("keyboard.help.intro")}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      {entries.length === 0 && <Text as="p">{t("keyboard.help.empty")}</Text>}
      {scopes.map(({ scope, label }) => {
        const rows = entries.filter((entry) => entry.scope === scope);
        if (!rows.length) return null;
        return (
          <table key={scope} className="shortcut-table">
            <caption>{t(`keyboard.help.${label}`)}</caption>
            <thead>
              <tr>
                <th scope="col">{t("keyboard.help.action")}</th>
                <th scope="col">{t("keyboard.help.keys")}</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((entry) => (
                <tr key={entry.label}>
                  <td>
                    {entry.label}
                    {entry.inInput && (
                      <Text as="span" variant="label" muted>
                        {" "}
                        {t("keyboard.help.inInput")}
                      </Text>
                    )}
                  </td>
                  <td>
                    {entry.keys.map((keys, index) => (
                      <span key={keys}>
                        {index > 0 && t("keyboard.help.or")}
                        <kbd>{formatShortcut(keys, t)}</kbd>
                      </span>
                    ))}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        );
      })}
    </Dialog>
  );
}

function ProjectSwitcher({ onClose }: { onClose: () => void }) {
  const { projects, active, changeProjects } = useApp();
  const { guard } = useUnsaved();
  const navigate = useNavigate();
  const { show } = useSnackbar();
  const { t } = useI18n();
  const [query, setQuery] = useState("");
  const list = useRef<HTMLUListElement>(null);
  const all = byRecent(projects.value);
  const needle = query.trim().toLocaleLowerCase();
  const matches = all.filter(
    (p) =>
      !needle ||
      p.name.toLocaleLowerCase().includes(needle) ||
      p.description.toLocaleLowerCase().includes(needle),
  );
  const choose = (id: string) => {
    onClose();
    if (id === active?.id) return;
    void guard("switchProject", async () => {
      await changeProjects("projects_switch", { id });
      await navigate(modules[0]?.path ?? "/projects");
    }).catch((e) => show({ text: errorText(e), tone: "ng" }));
  };
  const items = () => [
    ...(list.current?.querySelectorAll<HTMLElement>("button") ?? []),
  ];
  const move = (event: KeyboardEvent, from: number) => {
    const targets = items();
    const to =
      event.key === "ArrowDown"
        ? Math.min(from + 1, targets.length - 1)
        : event.key === "ArrowUp"
          ? from - 1
          : event.key === "Home"
            ? 0
            : event.key === "End"
              ? targets.length - 1
              : null;
    if (to === null) return;
    event.preventDefault();
    if (to < 0)
      event.currentTarget
        .closest(".qs-dialog")
        ?.querySelector<HTMLElement>("input")
        ?.focus();
    else targets[to]?.focus();
  };
  return (
    <Dialog
      open
      size="sm"
      title={t("keyboard.switcher.title")}
      description={t("keyboard.switcher.hint")}
      initialFocus="first-field"
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      <form
        className="form-stack"
        onSubmit={(event) => {
          event.preventDefault();
          if (matches[0]) choose(matches[0].id);
        }}
      >
        <TextField
          label={t("keyboard.switcher.search")}
          autoComplete="off"
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          onKeyDown={(event) => {
            if (event.key !== "ArrowDown") return;
            event.preventDefault();
            items()[0]?.focus();
          }}
        />
        {matches.length ? (
          <ul
            ref={list}
            className="switcher-list"
            aria-label={t("keyboard.switcher.results")}
          >
            {matches.map((project, index) => {
              const current = project.id === active?.id;
              return (
                <li key={project.id}>
                  <Button
                    variant="text"
                    className="switcher-item"
                    aria-current={current || undefined}
                    onKeyDown={(event) => move(event, index)}
                    onClick={() => choose(project.id)}
                  >
                    <span className="switcher-name">{project.name}</span>
                    {current && (
                      <Chip size="sm">{t("keyboard.switcher.current")}</Chip>
                    )}
                  </Button>
                </li>
              );
            })}
          </ul>
        ) : (
          <Text as="p" role="status">
            {t(
              all.length
                ? "keyboard.switcher.empty"
                : "keyboard.switcher.noProjects",
            )}
          </Text>
        )}
      </form>
    </Dialog>
  );
}

function NavigationShortcut({ index }: { index: number }) {
  const item = navItems[index];
  const navigate = useNavigate();
  const { t } = useI18n();
  useShortcut(
    `Ctrl+${index + 1}`,
    () => {
      void Promise.resolve(navigate(item.path)).then(focusMain);
    },
    {
      scope: "global",
      inInput: true,
      label: t("keyboard.goTo", { page: t(item.title) }),
    },
  );
  return null;
}

export function KeyboardShortcuts() {
  const [open, setOpen] = useState<"help" | "switcher" | null>(null);
  const navigate = useNavigate();
  const { t } = useI18n();
  const help = () => setOpen("help");
  const global = { scope: "global", inInput: true } as const;
  useShortcut("F1", help, { ...global, label: t("keyboard.showHelp") });
  useShortcut("Ctrl+/", help, { ...global, label: t("keyboard.showHelp") });
  useShortcut("Ctrl+K", () => setOpen("switcher"), {
    ...global,
    label: t("keyboard.switchProject"),
  });
  useShortcut(
    "Ctrl+,",
    () => void Promise.resolve(navigate("/settings")).then(focusMain),
    { ...global, label: t("keyboard.openSettings") },
  );
  useShortcut("F6", () => cycleRegion(1), {
    ...global,
    label: t("keyboard.nextRegion"),
  });
  useShortcut("Shift+F6", () => cycleRegion(-1), {
    ...global,
    label: t("keyboard.previousRegion"),
  });
  return (
    <>
      {navItems.slice(0, 9).map((item, index) => (
        <NavigationShortcut key={item.path} index={index} />
      ))}
      {open === "help" && <ShortcutHelp onClose={() => setOpen(null)} />}
      {open === "switcher" && <ProjectSwitcher onClose={() => setOpen(null)} />}
    </>
  );
}
