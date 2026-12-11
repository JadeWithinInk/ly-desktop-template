import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { useLocation } from "react-router-dom";
import { useI18n } from "../i18n";

export const mainContentId = "main-content";

export function focusMain() {
  document.getElementById(mainContentId)?.focus({ preventScroll: true });
}

type Announce = (text: string, options?: { assertive?: boolean }) => void;

const Context = createContext<Announce>(() => {});

export const useAnnounce = () => useContext(Context);

const modalOpen = () => !!document.querySelector(".qs-modal-content");

function useSnackbarLiveRegion() {
  useEffect(() => {
    const container = document.querySelector(".qs-snackbars");
    if (!container) return;
    container.setAttribute("aria-live", "polite");
    const adopt = (snackbar: Element) => {
      if (snackbar.closest(".qs-snackbar-exit")) return;
      snackbar.removeAttribute("aria-live");
      if (snackbar.matches(".ng, .fault"))
        snackbar.setAttribute("role", "alert");
      else snackbar.removeAttribute("role");
    };
    container.querySelectorAll(".qs-snackbar").forEach(adopt);
    const observer = new MutationObserver((records) => {
      for (const record of records)
        for (const node of record.addedNodes) {
          if (!(node instanceof Element)) continue;
          if (node.matches(".qs-snackbar")) adopt(node);
          node.querySelectorAll(".qs-snackbar").forEach(adopt);
        }
    });
    observer.observe(container, { childList: true, subtree: true });
    return () => {
      observer.disconnect();
      container.removeAttribute("aria-live");
    };
  }, []);
}

function useFocusRescue() {
  useEffect(() => {
    let last: Element | null = null;
    let parked: HTMLElement | null = null;
    let timer = 0;
    const lost = () =>
      (!document.activeElement || document.activeElement === document.body) &&
      !modalOpen();
    const rescue = () => {
      timer = 0;
      if (!lost() || !last || last.isConnected) return;
      last = null;
      focusMain();
    };
    const track = (event: FocusEvent) => {
      if (event.target instanceof Element) last = event.target;
      parked = null;
    };
    const observer = new MutationObserver(() => {
      if (parked && !parked.matches(":disabled")) {
        const target = parked;
        parked = null;
        if (target.isConnected && lost()) target.focus();
      }
      if (
        last instanceof HTMLElement &&
        last.isConnected &&
        last.matches(":disabled")
      )
        parked = last;
      if (timer || !last || last.isConnected) return;
      timer = window.setTimeout(rescue, 50);
    });
    document.addEventListener("focusin", track);
    observer.observe(document.body, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: ["disabled"],
    });
    return () => {
      document.removeEventListener("focusin", track);
      observer.disconnect();
      window.clearTimeout(timer);
    };
  }, []);
}

export function AnnouncerProvider({ children }: { children: ReactNode }) {
  const [messages, setMessages] = useState({ polite: "", assertive: "" });
  const timers = useRef(new Set<number>());
  const announce = useCallback<Announce>((text, options) => {
    const key = options?.assertive ? "assertive" : "polite";
    setMessages((m) => ({ ...m, [key]: "" }));
    const timer = window.setTimeout(() => {
      timers.current.delete(timer);
      setMessages((m) => ({ ...m, [key]: text }));
    }, 50);
    timers.current.add(timer);
  }, []);
  useEffect(() => {
    const pending = timers.current;
    return () => pending.forEach((timer) => window.clearTimeout(timer));
  }, []);
  useSnackbarLiveRegion();
  useFocusRescue();
  return (
    <Context.Provider value={announce}>
      {children}
      <div className="qs-sr-only" aria-live="polite" aria-atomic="true">
        {messages.polite}
      </div>
      <div className="qs-sr-only" aria-live="assertive" aria-atomic="true">
        {messages.assertive}
      </div>
    </Context.Provider>
  );
}

export function SkipLink() {
  const { t } = useI18n();
  return (
    <a
      className="skip-link"
      href={`#${mainContentId}`}
      onClick={(event) => {
        event.preventDefault();
        focusMain();
      }}
    >
      {t("a11y.skipToContent")}
    </a>
  );
}

export function RouteAnnouncer() {
  const { pathname } = useLocation();
  const announce = useAnnounce();
  const { t } = useI18n();
  const previous = useRef(pathname);
  const latest = useRef({ announce, t });
  useEffect(() => {
    latest.current = { announce, t };
  });
  useEffect(() => {
    if (previous.current === pathname) return;
    previous.current = pathname;
    let tries = 0;
    let timer = 0;
    const probe = () => {
      const title = document
        .querySelector(`#${mainContentId} h1`)
        ?.textContent?.trim();
      if (title) {
        const { announce, t } = latest.current;
        announce(t("a11y.pageOpened", { title }));
      } else if (++tries < 20) timer = window.setTimeout(probe, 100);
    };
    timer = window.setTimeout(probe, 0);
    return () => window.clearTimeout(timer);
  }, [pathname]);
  return null;
}
