import { useState } from "react";
import { Button, Card, Text } from "qing-steel";
import { FileText } from "lucide-react";
import { Failure, PageHeading } from "../app/common";
import { useApp } from "../app/state";
import { call, desktop, errorText } from "../desktop";
import { DiagnosticsCard } from "./DiagnosticsCard";
import { UpdateCard } from "./UpdateCard";

export function AboutPage() {
  const { info } = useApp();
  const [error, setError] = useState("");
  return (
    <>
      <PageHeading title="关于" />
      <Card title={info.value?.name ?? "桌面应用"}>
        <Failure text={info.error} retry={info.refresh} />
        <dl className="detail-list">
          <dt>版本</dt>
          <dd>{info.value?.version ?? "—"}</dd>
          <dt>源码修订</dt>
          <dd>
            <Text variant="data">{info.value?.commit ?? "—"}</Text>
          </dd>
          <dt>构建时间</dt>
          <dd>{info.value?.builtAt ?? "—"}</dd>
          <dt>数据目录</dt>
          <dd>
            <Text variant="data">{info.value?.dataDir ?? "—"}</Text>
          </dd>
          <dt>日志目录</dt>
          <dd>
            <Text variant="data">{info.value?.logDir ?? "—"}</Text>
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
          打开当前日志
        </Button>
      </Card>
      <DiagnosticsCard />
      <UpdateCard />
      <Failure text={error} />
    </>
  );
}
