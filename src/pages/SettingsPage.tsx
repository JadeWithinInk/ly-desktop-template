import { useEffect, useRef, useState } from "react";
import {
  Alert,
  Button,
  Card,
  Checkbox,
  NumberField,
  SegmentedControl,
  Stack,
  StatusBadge,
  Text,
  TextField,
} from "qing-steel";
import { Monitor, Moon, Sun } from "lucide-react";
import { Failure, PageHeading, ProjectLink } from "../app/common";
import { useApp } from "../app/state";
import {
  call,
  desktop,
  errorText,
  moduleSettings,
  projectSettings,
  saveModuleSettings,
  saveProjectSettings,
  type ExampleProjectSettings,
  type ExampleSettings,
  type Mcp,
  type ModuleSettings,
  type ProjectModuleSettings,
  type Theme,
} from "../desktop";
import { useI18n } from "../i18n";

const themes = [
  { value: "system", label: "settings.system", icon: Monitor },
  { value: "light", label: "settings.light", icon: Sun },
  { value: "dark", label: "settings.dark", icon: Moon },
] as const;

export function SettingsPage() {
  const { theme, setTheme, settings } = useApp();
  const [themeError, setThemeError] = useState("");
  const [savingTheme, setSavingTheme] = useState(false);
  const { t } = useI18n();
  const themeOptions = themes.map(({ value, label, icon: Icon }) => ({
    value,
    label: (
      <>
        <Icon className="qs-ic" />
        {t(label)}
      </>
    ),
  }));
  async function choose(mode: Theme) {
    setSavingTheme(true);
    setThemeError("");
    try {
      await setTheme(mode);
    } catch (e) {
      setThemeError(errorText(e));
    } finally {
      setSavingTheme(false);
    }
  }
  return (
    <>
      <PageHeading title={t("settings.title")} />
      <Card title={t("settings.appearance")}>
        <Stack direction="column" align="stretch" wrap={false}>
          <SegmentedControl
            label={t("settings.theme")}
            value={theme}
            options={themeOptions}
            disabled={savingTheme}
            onValueChange={(value) => {
              const option = themeOptions.find(
                (option) => option.value === value,
              );
              if (option) void choose(option.value);
            }}
          />
          {settings.value?.problem && (
            <Alert tone="warn">{settings.value.problem}</Alert>
          )}
          <Failure
            text={themeError || settings.error}
            retry={settings.refresh}
          />
        </Stack>
      </Card>
      <McpSettings />
      <ExampleModuleSettings />
      <ProjectSettings />
    </>
  );
}

function ProjectSettings() {
  const { active } = useApp();
  const { t } = useI18n();
  return (
    <Card
      title={t("settings.project.title")}
      description={
        active
          ? t("settings.project.description", { name: active.name })
          : undefined
      }
    >
      {active ? (
        <ExampleProjectSettingsForm key={active.id} projectId={active.id} />
      ) : (
        <Stack direction="column" align="start" wrap={false}>
          <Text as="p">{t("settings.project.empty")}</Text>
          <ProjectLink />
        </Stack>
      )}
    </Card>
  );
}

function ExampleProjectSettingsForm({ projectId }: { projectId: string }) {
  const [saved, setSaved] =
    useState<ProjectModuleSettings<ExampleProjectSettings> | null>(null);
  const [title, setTitle] = useState("");
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const [retry, setRetry] = useState(0);
  const mounted = useRef(true);
  const { t } = useI18n();
  function accept(next: ProjectModuleSettings<ExampleProjectSettings>) {
    setSaved(next);
    setTitle(next.value.reportTitle);
    setError("");
  }
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  useEffect(() => {
    if (!desktop) return;
    let active = true;
    projectSettings("example-report")
      .then((next) => {
        if (active && next.projectId === projectId) accept(next);
      })
      .catch((e) => {
        if (active) setError(errorText(e));
      });
    return () => {
      active = false;
    };
  }, [projectId, retry]);
  async function save() {
    if (!saved) return;
    setSaving(true);
    setError("");
    try {
      const next = await saveProjectSettings(projectId, "example-report", {
        ...saved.value,
        reportTitle: title,
      });
      if (mounted.current) accept(next);
    } catch (e) {
      if (mounted.current) setError(errorText(e));
    } finally {
      if (mounted.current) setSaving(false);
    }
  }
  return (
    <Stack className="compact" direction="column" align="stretch" wrap={false}>
      <TextField
        label={t("example.projectSettings.reportTitle")}
        autoComplete="off"
        value={title}
        onChange={(e) => setTitle(e.target.value)}
        disabled={!saved || saving}
      />
      {saved?.problem && <Alert tone="warn">{saved.problem}</Alert>}
      <Failure
        text={error}
        retry={!saved ? () => setRetry((n) => n + 1) : undefined}
      />
      <div>
        <Button
          variant="tonal"
          onClick={() => void save()}
          disabled={!saved || saving || title === saved.value.reportTitle}
        >
          {t("example.projectSettings.save")}
        </Button>
      </div>
    </Stack>
  );
}

function McpSettings() {
  const [status, setStatus] = useState<Mcp | null>(null);
  const [enabled, setEnabled] = useState(false);
  const [port, setPort] = useState<number | "">("");
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const [retry, setRetry] = useState(0);
  const { t } = useI18n();
  useEffect(() => {
    if (!desktop) return;
    let active = true;
    call("mcp_status")
      .then((s) => {
        if (active) {
          setStatus(s);
          setEnabled(s.enabled);
          setPort(s.port);
          setError("");
        }
      })
      .catch((e) => {
        if (active) setError(errorText(e));
      });
    return () => {
      active = false;
    };
  }, [retry]);
  async function save() {
    if (port === "") return;
    setSaving(true);
    setError("");
    try {
      const next = await call("mcp_configure", { enabled, port });
      setStatus(next);
      setEnabled(next.enabled);
      setPort(next.port);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setSaving(false);
    }
  }
  return (
    <Card
      title={t("mcp.title")}
      description={t("mcp.description")}
      actions={
        <StatusBadge tone={!status ? "neutral" : status.enabled ? "ok" : "off"}>
          {t(
            !desktop
              ? "common.desktopOnly"
              : !status
                ? "common.notLoaded"
                : status.enabled
                  ? "mcp.running"
                  : "mcp.stopped",
          )}
        </StatusBadge>
      }
    >
      <Stack
        className="compact"
        direction="column"
        align="stretch"
        wrap={false}
      >
        <Checkbox
          label={t("mcp.enable")}
          checked={enabled}
          disabled={!status || saving}
          onCheckedChange={setEnabled}
        />
        <NumberField
          label={t("mcp.port")}
          min={1}
          max={65535}
          value={port}
          onValueChange={setPort}
          disabled={!status || saving}
        />
        {status?.url && (
          <Text as="p" variant="data" className="selectable">
            {status.url}
          </Text>
        )}
        <Failure
          text={error}
          retry={!status ? () => setRetry((n) => n + 1) : undefined}
        />
        <div>
          <Button
            variant="tonal"
            onClick={() => void save()}
            disabled={
              !status ||
              saving ||
              !Number.isInteger(port) ||
              Number(port) < 1 ||
              Number(port) > 65535 ||
              (enabled === status.enabled && port === status.port)
            }
          >
            {t("mcp.apply")}
          </Button>
        </div>
      </Stack>
    </Card>
  );
}

function ExampleModuleSettings() {
  const [saved, setSaved] = useState<ModuleSettings<ExampleSettings> | null>(
    null,
  );
  const [pageSize, setPageSize] = useState<number | "">("");
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const [retry, setRetry] = useState(0);
  const { t } = useI18n();
  function accept(next: ModuleSettings<ExampleSettings>) {
    setSaved(next);
    setPageSize(next.value.pageSize);
    setError("");
  }
  useEffect(() => {
    if (!desktop) return;
    let active = true;
    moduleSettings("example")
      .then((next) => {
        if (active) accept(next);
      })
      .catch((e) => {
        if (active) setError(errorText(e));
      });
    return () => {
      active = false;
    };
  }, [retry]);
  async function save() {
    if (!saved || pageSize === "") return;
    setSaving(true);
    setError("");
    try {
      accept(await saveModuleSettings("example", { ...saved.value, pageSize }));
    } catch (e) {
      setError(errorText(e));
    } finally {
      setSaving(false);
    }
  }
  return (
    <Card
      title={t("example.settings.title")}
      description={t("example.settings.description")}
    >
      <Stack
        className="compact"
        direction="column"
        align="stretch"
        wrap={false}
      >
        <NumberField
          label={t("example.settings.pageSize")}
          min={10}
          max={200}
          value={pageSize}
          onValueChange={setPageSize}
          disabled={!saved || saving}
        />
        {saved?.problem && <Alert tone="warn">{saved.problem}</Alert>}
        <Failure
          text={error}
          retry={!saved ? () => setRetry((n) => n + 1) : undefined}
        />
        <div>
          <Button
            variant="tonal"
            onClick={() => void save()}
            disabled={
              !saved ||
              saving ||
              !Number.isInteger(pageSize) ||
              pageSize === saved.value.pageSize
            }
          >
            {t("example.settings.save")}
          </Button>
        </div>
      </Stack>
    </Card>
  );
}
