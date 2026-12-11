import { useEffect, useState } from "react";
import { Alert, Card, Checkbox, Stack, Text } from "qing-steel";
import { Failure } from "../app/common";
import { call, desktop, errorText, type TrayAutostart } from "../desktop";
import { useI18n } from "../i18n";

type Choice = Pick<
  TrayAutostart,
  "closeToTray" | "launchAtLogin" | "startHidden"
>;

export function TrayAutostartCard() {
  const [status, setStatus] = useState<TrayAutostart | null>(null);
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const [retry, setRetry] = useState(0);
  const { t } = useI18n();
  useEffect(() => {
    if (!desktop) return;
    let active = true;
    call("tray_autostart_status")
      .then((next) => {
        if (active) {
          setStatus(next);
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
  if (!status)
    return error ? (
      <Card title={t("tray.title")}>
        <Failure text={error} retry={() => setRetry((n) => n + 1)} />
      </Card>
    ) : null;
  if (!status.tray && !status.autostart) return null;
  const current = status;
  async function change(patch: Partial<Choice>) {
    setSaving(true);
    setError("");
    try {
      setStatus(
        await call("tray_autostart_set", {
          closeToTray: current.closeToTray,
          launchAtLogin: current.launchAtLogin,
          startHidden: current.startHidden,
          ...patch,
        }),
      );
    } catch (e) {
      setError(errorText(e));
    } finally {
      setSaving(false);
    }
  }
  return (
    <Card title={t("tray.title")} description={t("tray.description")}>
      <Stack direction="column" align="stretch" wrap={false}>
        {status.tray && (
          <>
            <Checkbox
              label={t("tray.closeToTray")}
              checked={status.closeToTray}
              disabled={saving}
              onCheckedChange={(closeToTray) => void change({ closeToTray })}
            />
            <Text as="p" variant="label" muted>
              {t("tray.closeToTrayHint")}
            </Text>
          </>
        )}
        {status.autostart && (
          <Checkbox
            label={t("tray.launchAtLogin")}
            checked={status.launchAtLogin}
            disabled={saving}
            onCheckedChange={(launchAtLogin) => void change({ launchAtLogin })}
          />
        )}
        {status.autostart && status.tray && (
          <>
            <Checkbox
              label={t("tray.startHidden")}
              checked={status.startHidden}
              disabled={saving || !status.launchAtLogin}
              onCheckedChange={(startHidden) => void change({ startHidden })}
            />
            <Text as="p" variant="label" muted>
              {t("tray.startHiddenHint")}
            </Text>
          </>
        )}
        {status.notice && (
          <Alert tone="warn">{t(`tray.${status.notice}`)}</Alert>
        )}
        <Failure text={error} />
      </Stack>
    </Card>
  );
}
