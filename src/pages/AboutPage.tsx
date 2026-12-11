import { useState } from "react";
import { Button, Card, Text } from "qing-steel";
import { FileText } from "lucide-react";
import { Failure, PageHeading } from "../app/common";
import { useApp } from "../app/state";
import { call, desktop, errorText } from "../desktop";
import { useI18n } from "../i18n";
import { DiagnosticsCard } from "./DiagnosticsCard";
import { UpdateCard } from "./UpdateCard";

export function AboutPage() {
  const { info } = useApp();
  const { t } = useI18n();
  const empty = t("common.empty");
  const [error, setError] = useState("");
  return (
    <>
      <PageHeading title={t("about.title")} />
      <Card
        headingLevel={2}
        title={info.value?.name ?? t("about.fallbackName")}
      >
        <Failure text={info.error} retry={info.refresh} />
        <dl className="detail-list">
          <dt>{t("about.version")}</dt>
          <dd>{info.value?.version ?? empty}</dd>
          <dt>{t("about.commit")}</dt>
          <dd>
            <Text variant="data">{info.value?.commit ?? empty}</Text>
          </dd>
          <dt>{t("about.builtAt")}</dt>
          <dd>{info.value?.builtAt ?? empty}</dd>
          <dt>{t("about.dataDir")}</dt>
          <dd>
            <Text variant="data">{info.value?.dataDir ?? empty}</Text>
          </dd>
          <dt>{t("about.logDir")}</dt>
          <dd>
            <Text variant="data">{info.value?.logDir ?? empty}</Text>
          </dd>
        </dl>
        <Button
          variant="outlined"
          leadingIcon={<FileText className="qs-ic" />}
          disabled={!desktop}
          onClick={() => {
            setError("");
            void call("open_current_log").catch((e) => setError(errorText(e)));
          }}
        >
          {t("about.openLog")}
        </Button>
      </Card>
      <DiagnosticsCard />
      <UpdateCard />
      <Failure text={error} />
    </>
  );
}
