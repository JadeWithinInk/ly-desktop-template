import { useState } from "react";
import { Alert, Button, Card, Text } from "qing-steel";
import { PackageOpen } from "lucide-react";
import { Failure } from "../app/common";
import { call, desktop, errorText } from "../desktop";

type Export =
  | { state: "idle" }
  | { state: "running" }
  | { state: "saved"; path: string }
  | { state: "failed"; reason: string };

export function DiagnosticsCard() {
  const [status, setStatus] = useState<Export>({ state: "idle" });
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
    <Card title="诊断信息">
      <Text as="p">
        将运行日志、应用与设置信息、授权状态摘要和项目概况打包为
        zip，供技术支持排查问题。诊断包不含授权凭据、设备密钥和项目内容。
      </Text>
      {running && (
        <Text as="p" role="status">
          正在生成诊断包，可继续使用其他功能…
        </Text>
      )}
      {status.state === "saved" && (
        <Alert tone="ok">
          诊断包已保存到 <Text variant="data">{status.path}</Text>
        </Alert>
      )}
      {status.state === "failed" && <Failure text={status.reason} />}
      <Button
        variant="outlined"
        leadingIcon={<PackageOpen className="qs-ic" />}
        disabled={!desktop || running}
        onClick={() => void start()}
      >
        {running ? "正在导出…" : "导出诊断包"}
      </Button>
    </Card>
  );
}
