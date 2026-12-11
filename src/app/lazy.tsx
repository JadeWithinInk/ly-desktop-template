import {
  createElement,
  use,
  useEffect,
  useState,
  type ComponentType,
} from "react";
import { Text } from "qing-steel";
import { errorText } from "../desktop";
import { useI18n } from "../i18n";

export type PageLoader = () => Promise<
  ComponentType | { default: ComponentType }
>;

export class PageLoadError extends Error {
  readonly reset: () => void;
  constructor(cause: unknown, reset: () => void) {
    super(errorText(cause), { cause });
    this.name = "PageLoadError";
    this.reset = reset;
  }
}

export type LazyPage = ComponentType & { preload: () => Promise<unknown> };

export function lazyPage(load: PageLoader): LazyPage {
  let loaded: ComponentType | undefined;
  let pending: Promise<ComponentType> | undefined;
  const preload = () =>
    (pending ??= load().then(
      (module) => (loaded = "default" in module ? module.default : module),
      (cause) => {
        throw new PageLoadError(cause, () => (pending = undefined));
      },
    ));
  function Page() {
    return createElement(loaded ?? use(preload()));
  }
  return Object.assign(Page, { preload });
}

const FALLBACK_DELAY_MS = 200;

export function PageFallback() {
  const { t } = useI18n();
  const [shown, show] = useState(false);
  useEffect(() => {
    const timer = setTimeout(() => show(true), FALLBACK_DELAY_MS);
    return () => clearTimeout(timer);
  }, []);
  return shown ? (
    <Text as="p" role="status">
      {t("shell.loadingPage")}
    </Text>
  ) : null;
}

const idle = (run: () => void) =>
  window.requestIdleCallback
    ? window.requestIdleCallback(run, { timeout: 3000 })
    : window.setTimeout(run, 1000);

export function prefetchWhenIdle(pages: LazyPage[]) {
  const [next, ...rest] = pages;
  if (!next) return;
  idle(() => {
    void next
      .preload()
      .catch((error) => error instanceof PageLoadError && error.reset())
      .finally(() => prefetchWhenIdle(rest));
  });
}
