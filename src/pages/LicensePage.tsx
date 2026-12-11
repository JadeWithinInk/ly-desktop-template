import { useState } from "react";
import {
  Button,
  Card,
  StatusBadge,
  Text,
  TextField,
  type StatusBadgeTone,
} from "qing-steel";
import { PageHeading, Failure } from "../app/common";
import { useApp } from "../app/state";
import { call, desktop, errorText, type License } from "../desktop";
import { useI18n, type Key } from "../i18n";

const licenseStates = {
  unconfigured: { label: "license.unconfigured", tone: "neutral" },
  unactivated: { label: "license.unactivated", tone: "off" },
  valid: { label: "license.valid", tone: "ok" },
  expiring: { label: "license.expiring", tone: "warn" },
  expired: { label: "license.expired", tone: "ng" },
  invalid: { label: "license.invalid", tone: "ng" },
  recovery: { label: "license.recovery", tone: "warn" },
} satisfies Record<License["state"], { label: Key; tone: StatusBadgeTone }>;

export function LicensePage() {
  const { license } = useApp();
  const [id, setId] = useState("");
  const [secret, setSecret] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const { t, date } = useI18n();
  const value = license.value;
  const status = value ? licenseStates[value.state] : undefined;
  const act = async (activate: boolean) => {
    setError("");
    setBusy(true);
    try {
      const next = activate
        ? await call("license_activate", {
            licenseId: id.trim(),
            activationSecret: secret.trim(),
          })
        : await call("license_sync");
      license.accept(next);
      if (activate) setSecret("");
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <>
      <PageHeading title={t("license.title")} />
      <Card
        headingLevel={2}
        title={t("license.local")}
        actions={
          <StatusBadge tone={status?.tone ?? "neutral"}>
            {status
              ? t(status.label)
              : t(desktop ? "common.notLoaded" : "common.desktopOnly")}
          </StatusBadge>
        }
      >
        <Failure
          text={license.error || error}
          retry={license.error ? license.refresh : undefined}
        />
        {value && (
          <>
            <Text as="p">{value.message}</Text>
            <dl className="detail-list">
              {value.licenseId && (
                <>
                  <dt>{t("license.id")}</dt>
                  <dd>
                    <Text variant="data">{value.licenseId}</Text>
                  </dd>
                </>
              )}
              {value.expiresAt && (
                <>
                  <dt>{t("license.expiresAt")}</dt>
                  <dd>{date(value.expiresAt, "timestamp")}</dd>
                </>
              )}
            </dl>
          </>
        )}
        {value?.configured && value.licenseId && (
          <Button
            variant="tonal"
            disabled={busy}
            onClick={() => void act(false)}
          >
            {t("license.sync")}
          </Button>
        )}
        {value?.configured &&
          (!value.licenseId ||
            value.state === "invalid" ||
            value.state === "recovery") && (
            <form
              className="form-stack compact"
              onSubmit={(e) => {
                e.preventDefault();
                void act(true);
              }}
            >
              <TextField
                label={t("license.id")}
                value={id}
                required
                onChange={(e) => setId(e.target.value)}
              />
              <TextField
                label={t("license.secret")}
                type="password"
                autoComplete="off"
                required
                value={secret}
                onChange={(e) => setSecret(e.target.value)}
              />
              <div>
                <Button
                  type="submit"
                  variant="filled"
                  disabled={busy || !id.trim() || !secret.trim()}
                >
                  {t("license.activate")}
                </Button>
              </div>
            </form>
          )}
      </Card>
    </>
  );
}
