import { call, desktop, errorText } from "../desktop";

export type ErrorKind = "render" | "error" | "rejection";

const WINDOW_MS = 10_000;
const PER_WINDOW = 10;
const MAX_MESSAGE = 4 * 1024;
const MAX_STACK = 16 * 1024;

let windowStart = 0;
let sent = 0;

const clip = (text: string, max: number) =>
  text.length > max ? `${text.slice(0, max)}…` : text;

const route = () => window.location.hash.replace(/^#/, "") || "/";

export function reportError(
  kind: ErrorKind,
  error: unknown,
  componentStack?: string | null,
) {
  if (!desktop) return;
  const now = Date.now();
  if (now - windowStart >= WINDOW_MS) {
    windowStart = now;
    sent = 0;
  }
  if (sent >= PER_WINDOW) return;
  sent++;
  const stack = [
    error instanceof Error ? error.stack : undefined,
    // i18n-exempt 写入运行日志，日志内容保持中文
    componentStack ? `组件栈：${componentStack}` : undefined,
  ]
    .filter(Boolean)
    .join("\n");
  call("log_frontend_error", {
    kind,
    message: clip(errorText(error), MAX_MESSAGE),
    stack: stack ? clip(stack, MAX_STACK) : null,
    route: route(),
  }).catch(() => {});
}

export function installErrorReporting() {
  if (!desktop) return;
  window.addEventListener("error", (event) =>
    reportError("error", event.error ?? event.message),
  );
  window.addEventListener("unhandledrejection", (event) =>
    reportError("rejection", event.reason),
  );
}
