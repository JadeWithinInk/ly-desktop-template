import { useId, useState, type FormEvent } from "react";
import {
  Button,
  Card,
  Chip,
  Dialog,
  EmptyState,
  IconButton,
  List,
  ListItem,
  SegmentedControl,
  Stack,
  Text,
  TextField,
  useSnackbar,
} from "qing-steel";
import {
  Copy,
  Download,
  Folder,
  FolderOpen,
  Pencil,
  Plus,
  Trash2,
  Upload,
} from "lucide-react";
import { useApp } from "../app/state";
import { useUnsaved } from "../app/unsaved";
import { Failure, PageHeading } from "../app/common";
import { byRecent, openedAt } from "../app/recent";
import { call, desktop, errorText, type Project } from "../desktop";
import { useI18n } from "../i18n";

type Order = "name" | "recent";
const orders = [
  { value: "name", label: "projects.byName" },
  { value: "recent", label: "projects.byRecent" },
] as const;

type Edit =
  { kind: "create" } | { kind: "rename" | "copy" | "delete"; project: Project };

function ProjectDialog({ edit, close }: { edit: Edit; close: () => void }) {
  const { changeProjects, projectBusy, active } = useApp();
  const { guard } = useUnsaved();
  const { t } = useI18n();
  const formId = useId();
  const [name, setName] = useState(
    edit.kind === "create"
      ? ""
      : edit.kind === "copy"
        ? t("projectDialog.copyName", { name: edit.project.name })
        : edit.project.name,
  );
  const [description, setDescription] = useState(
    edit.kind === "create" ? "" : edit.project.description,
  );
  const [error, setError] = useState("");
  const title = t(
    (
      {
        create: "projectDialog.create",
        rename: "projectDialog.rename",
        copy: "projectDialog.copy",
        delete: "projectDialog.delete",
      } as const
    )[edit.kind],
  );
  async function submit(event: FormEvent) {
    event.preventDefault();
    setError("");
    try {
      switch (edit.kind) {
        case "create":
          await changeProjects("projects_create", {
            name: name.trim(),
            description: description.trim(),
          });
          break;
        case "rename":
          await changeProjects("projects_rename", {
            id: edit.project.id,
            name: name.trim(),
            description: description.trim(),
          });
          break;
        case "copy":
          await changeProjects("projects_copy", {
            id: edit.project.id,
            name: name.trim(),
          });
          break;
        case "delete": {
          const remove = () =>
            changeProjects("projects_delete", { id: edit.project.id });
          if (edit.project.id !== active?.id) await remove();
          else if (!(await guard("deleteProject", remove))) return;
          break;
        }
      }
      close();
    } catch (cause) {
      setError(errorText(cause));
    }
  }
  return (
    <Dialog
      open
      size="sm"
      title={title}
      closeDisabled={projectBusy}
      initialFocus={edit.kind === "delete" ? undefined : "first-field"}
      onOpenChange={(open) => {
        if (!open && !projectBusy) close();
      }}
      footer={
        <>
          <Button onClick={close} disabled={projectBusy}>
            {t("projectDialog.cancel")}
          </Button>
          <Button
            type="submit"
            form={formId}
            variant="filled"
            danger={edit.kind === "delete"}
            disabled={projectBusy || (edit.kind !== "delete" && !name.trim())}
          >
            {edit.kind === "delete" ? t("projectDialog.confirmDelete") : title}
          </Button>
        </>
      }
    >
      <form id={formId} className="form-stack" onSubmit={submit}>
        {edit.kind === "delete" ? (
          <Text as="p">
            {t("projectDialog.deletePrompt", { name: edit.project.name })}
          </Text>
        ) : (
          <>
            <TextField
              label={t("projectDialog.name")}
              required
              autoComplete="off"
              value={name}
              onChange={(e) => setName(e.target.value)}
            />
            {edit.kind !== "copy" && (
              <TextField
                label={t("projectDialog.description")}
                value={description}
                onChange={(e) => setDescription(e.target.value)}
              />
            )}
          </>
        )}
        <Failure text={error} />
      </form>
    </Dialog>
  );
}

export function ProjectsPage() {
  const { projects, active, changeProjects, projectBusy } = useApp();
  const { guard } = useUnsaved();
  const [edit, setEdit] = useState<Edit | null>(null);
  const [error, setError] = useState("");
  const [exporting, setExporting] = useState(false);
  const [order, setOrder] = useState<Order>("name");
  const { show } = useSnackbar();
  const { t, date } = useI18n();
  const busy = projectBusy || exporting;
  const perform = async (operation: () => Promise<unknown>) => {
    setError("");
    try {
      await operation();
    } catch (cause) {
      setError(errorText(cause));
    }
  };
  const exportProject = async (id: string) => {
    setExporting(true);
    try {
      const path = await call("projects_export", { id });
      if (path) show({ tone: "ok", text: t("projects.exported", { path }) });
    } finally {
      setExporting(false);
    }
  };
  const list =
    order === "recent"
      ? byRecent(projects.value)
      : (projects.value?.projects ?? []);
  return (
    <>
      <PageHeading title={t("projects.title")}>
        <Button
          variant="outlined"
          disabled={!desktop || busy}
          onClick={() => void perform(() => changeProjects("projects_import"))}
          leadingIcon={<Upload className="qs-ic" />}
        >
          {t("projects.import")}
        </Button>
        <Button
          variant="filled"
          disabled={!desktop || busy}
          onClick={() => setEdit({ kind: "create" })}
          leadingIcon={<Plus className="qs-ic" />}
        >
          {t("projects.create")}
        </Button>
      </PageHeading>
      <Failure text={error || projects.error} retry={projects.refresh} />
      <Card
        title={t("projects.local")}
        actions={
          <Stack>
            <SegmentedControl
              label={t("projects.order")}
              size="sm"
              value={order}
              options={orders.map(({ value, label }) => ({
                value,
                label: t(label),
              }))}
              onValueChange={(value) =>
                setOrder(value === "recent" ? "recent" : "name")
              }
            />
            <Text variant="label" muted>
              {t("projects.count", { count: list.length })}
            </Text>
          </Stack>
        }
      >
        {!desktop ? (
          <EmptyState
            icon={<FolderOpen />}
            title={t("projects.preview")}
            description={t("projects.previewHint")}
          />
        ) : !projects.value ? (
          <Text as="p" role="status">
            {t(projects.error ? "projects.unavailable" : "projects.loading")}
          </Text>
        ) : list.length === 0 ? (
          <EmptyState
            icon={<FolderOpen />}
            title={t("projects.empty")}
            description={t("projects.emptyHint")}
          />
        ) : (
          <List className="project-list">
            {list.map((project) => {
              const selected = active?.id === project.id;
              const opened = openedAt(projects.value, project.id);
              return (
                <ListItem
                  key={project.id}
                  selected={selected}
                  title={
                    <>
                      <strong>{project.name}</strong>
                      {selected && (
                        <>
                          {" "}
                          <Chip size="sm">{t("projects.current")}</Chip>
                        </>
                      )}
                    </>
                  }
                  description={
                    <>
                      {project.description && (
                        <>
                          {project.description}
                          <br />
                        </>
                      )}
                      <Text variant="data" muted>
                        {project.id}
                      </Text>
                      <br />
                      <Text variant="label" muted>
                        {opened === undefined
                          ? t("projects.neverOpened")
                          : t("projects.lastOpened", { time: date(opened) })}
                      </Text>
                    </>
                  }
                  leading={<Folder className="qs-ic" />}
                  trailing={
                    <Stack justify="flex-end">
                      {!selected && (
                        <Button
                          size="sm"
                          disabled={busy}
                          onClick={() =>
                            void perform(() =>
                              guard("switchProject", () =>
                                changeProjects("projects_switch", {
                                  id: project.id,
                                }),
                              ),
                            )
                          }
                        >
                          {t("projects.switch")}
                        </Button>
                      )}
                      {(
                        [
                          {
                            kind: "rename",
                            icon: Pencil,
                            label: "projects.rename",
                            named: "projects.renameProject",
                          },
                          {
                            kind: "copy",
                            icon: Copy,
                            label: "projects.copy",
                            named: "projects.copyProject",
                          },
                          {
                            kind: "export",
                            icon: Download,
                            label: "projects.export",
                            named: "projects.exportProject",
                          },
                          {
                            kind: "delete",
                            icon: Trash2,
                            label: "projects.delete",
                            named: "projects.deleteProject",
                          },
                        ] as const
                      ).map(({ kind, icon: Icon, label, named }) => (
                        <IconButton
                          key={kind}
                          size="sm"
                          title={t(label)}
                          aria-label={t(named, { name: project.name })}
                          disabled={busy}
                          onClick={() => {
                            if (kind === "export")
                              void perform(() => exportProject(project.id));
                            else setEdit({ kind, project });
                          }}
                        >
                          <Icon className="qs-ic" />
                        </IconButton>
                      ))}
                    </Stack>
                  }
                />
              );
            })}
          </List>
        )}
      </Card>
      {edit && <ProjectDialog edit={edit} close={() => setEdit(null)} />}
    </>
  );
}
