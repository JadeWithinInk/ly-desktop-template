import { useEffect, useState } from "react";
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
} from "qing-steel";
import { Monitor, Moon, Sun } from "lucide-react";
import { Failure, PageHeading, ProjectLink } from "../app/common";
import { useApp } from "../app/state";
import { call, desktop, errorText, type Mcp } from "../desktop";
import { useI18n, type Language } from "../i18n";
import { languageNames } from "../i18n/languages.messages";
import { projectSettingsForms, settingsCards } from "../product/settings";
import { TrayAutostartCard } from "./TrayAutostartCard";

const themes = [
  { value: "system", label: "settings.system", icon: Monitor },
  { value: "light", label: "settings.light", icon: Sun },
  { value: "dark", label: "settings.dark", icon: Moon },
] as const;

export function SettingsPage() {
  const { theme, setTheme, language, setLanguage, settings } = useApp();
  const [themeError, setThemeError] = useState("");
  const [savingTheme, setSavingTheme] = useState(false);
  const { t, text, locales } = useI18n();
  const languageOptions: { value: Language; label: string }[] = [
    { value: "system", label: t("settings.system") },
    ...Object.entries(languageNames)
      .filter(([value]) => locales.includes(value))
      .map(([value, label]) => ({ value: value as Language, label })),
  ];
  const themeOptions = themes.map(({ value, label, icon: Icon }) => ({
    value,
    label: (
      <>
        <Icon className="qs-ic" />
        {t(label)}
      </>
    ),
  }));
  async function save(change: () => Promise<void>) {
    setSavingTheme(true);
    setThemeError("");
    try {
      await change();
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
              if (option) void save(() => setTheme(option.value));
            }}
          />
          {languageOptions.length > 2 && (
            <SegmentedControl
              label={t("settings.language")}
              value={language}
              options={languageOptions}
              disabled={savingTheme}
              onValueChange={(value) => {
                const option = languageOptions.find(
                  (option) => option.value === value,
                );
                if (option) void save(() => setLanguage(option.value));
              }}
            />
          )}
          {languageOptions.length > 2 && (
            <Text as="p">{t("settings.languageHint")}</Text>
          )}
          {settings.value?.problem && (
            <Alert tone="warn">{text(settings.value.problem)}</Alert>
          )}
          <Failure
            text={themeError || settings.error}
            retry={settings.refresh}
          />
        </Stack>
      </Card>
      <TrayAutostartCard />
      <McpSettings />
      {settingsCards.map((Settings, index) => (
        <Settings key={index} />
      ))}
      {projectSettingsForms.length > 0 && <ProjectSettings />}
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
        projectSettingsForms.map((Form, index) => (
          <Form key={`${active.id}:${index}`} projectId={active.id} />
        ))
      ) : (
        <Stack direction="column" align="start" wrap={false}>
          <Text as="p">{t("settings.project.empty")}</Text>
          <ProjectLink />
        </Stack>
      )}
    </Card>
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
