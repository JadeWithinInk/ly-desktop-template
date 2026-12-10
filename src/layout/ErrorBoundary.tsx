import { Component, type ErrorInfo, type ReactNode } from "react";
import { Button, Card, EmptyState } from "qing-steel";
import { reportError } from "../app/errors";
import { useI18n } from "../i18n";

function RenderFailure({ error, retry }: { error: Error; retry: () => void }) {
  const { t } = useI18n();
  return (
    <Card role="alert">
      <EmptyState
        title={t("shell.pageError")}
        description={error.message}
        action={<Button onClick={retry}>{t("common.retry")}</Button>}
      />
    </Card>
  );
}

export class ErrorBoundary extends Component<
  { children: ReactNode },
  { error: Error | null }
> {
  state: { error: Error | null } = { error: null };
  static getDerivedStateFromError(error: Error) {
    return { error };
  }
  componentDidCatch(error: Error, info: ErrorInfo) {
    reportError("render", error, info.componentStack);
  }
  render() {
    return this.state.error ? (
      <RenderFailure
        error={this.state.error}
        retry={() => this.setState({ error: null })}
      />
    ) : (
      this.props.children
    );
  }
}
