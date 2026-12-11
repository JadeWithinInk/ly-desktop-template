import { useState } from "react";
import { Alert, Button, Card, Text } from "qing-steel";
import { PackageOpen } from "lucide-react";
import { Failure } from "../app/common";
import { call, desktop, errorText } from "../desktop";
import { useI18n } from "../i18n";
import { UploadSection } from "./DiagnosticsUpload";

type Export =
  | { state: "idle" }
  | { state: "running" }
  | { state: "saved"; path: string }
  | { state: "failed"; reason: string };

export function DiagnosticsCard() {
  const [status, setStatus] = useState<Export>({ state: "idle" });
  const { t, rich } = useI18n();
  const running = status.state === "running";
  const start = async () => {
    setStatus({ state: "running" });
    try {
      const path = await call("diagnostics_export");
      setStatus(path ? { state: "saved", path } : { state: "idle" });
    } catch (e) {
      setStatus({ state: "failed", reason: errorText(e) });
    }
  };
  return (
    <Card headingLevel={2} title={t("diagnostics.title")}>
      <Text as="p">{t("diagnostics.description")}</Text>
      {running && (
        <Text as="p" role="status">
          {t("diagnostics.running")}
        </Text>
      )}
      {status.state === "saved" && (
        <Alert tone="ok">
          {rich("diagnostics.saved", {
            path: <Text variant="data">{status.path}</Text>,
          })}
        </Alert>
      )}
      {status.state === "failed" && <Failure text={status.reason} />}
      <Button
        variant="outlined"
        leadingIcon={<PackageOpen className="qs-ic" />}
        disabled={!desktop || running}
        onClick={() => void start()}
      >
        {t(running ? "diagnostics.exporting" : "diagnostics.export")}
      </Button>
      <UploadSection />
    </Card>
  );
}
