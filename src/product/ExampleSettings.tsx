import { useEffect, useRef, useState } from "react";
import { Alert, Button, Card, NumberField, Stack, TextField } from "qing-steel";
import { Failure } from "../app/common";
import {
  desktop,
  errorText,
  moduleSettings,
  projectSettings,
  saveModuleSettings,
  saveProjectSettings,
  type ModuleSettings,
  type ProjectModuleSettings,
} from "../desktop";
import { useI18n } from "../i18n";
import type { ExampleProjectSettings, ExampleSettings } from "./types";

export function ExampleModuleSettings() {
  const [saved, setSaved] = useState<ModuleSettings<ExampleSettings> | null>(
    null,
  );
  const [pageSize, setPageSize] = useState<number | "">("");
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const [retry, setRetry] = useState(0);
  const { t, text } = useI18n();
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
        {saved?.problem && <Alert tone="warn">{text(saved.problem)}</Alert>}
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

export function ExampleProjectSettingsForm({
  projectId,
}: {
  projectId: string;
}) {
  const [saved, setSaved] =
    useState<ProjectModuleSettings<ExampleProjectSettings> | null>(null);
  const [title, setTitle] = useState("");
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const [retry, setRetry] = useState(0);
  const mounted = useRef(true);
  const { t, text } = useI18n();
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
      {saved?.problem && <Alert tone="warn">{text(saved.problem)}</Alert>}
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
