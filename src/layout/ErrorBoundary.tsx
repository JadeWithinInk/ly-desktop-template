import { Component, type ErrorInfo, type ReactNode } from "react";
import { Button, Card, EmptyState } from "qing-steel";
import { reportError } from "../app/errors";
import { PageLoadError } from "../app/lazy";
import { useI18n } from "../i18n";

function RenderFailure({ error, retry }: { error: Error; retry: () => void }) {
  const { t } = useI18n();
  const loading = error instanceof PageLoadError;
  return (
    <Card role="alert">
      <EmptyState
        title={t(loading ? "shell.pageLoadFailed" : "shell.pageError")}
        description={loading ? t("shell.pageLoadFailedHint") : error.message}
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
        retry={() => {
          if (this.state.error instanceof PageLoadError)
            this.state.error.reset();
          this.setState({ error: null });
        }}
      />
    ) : (
      this.props.children
    );
  }
}
