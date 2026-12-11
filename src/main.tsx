import { createRoot } from "react-dom/client";
import "qing-steel/react.css";
import "./styles.css";
import App from "./app/App";
import { installErrorReporting } from "./app/errors";
import { installHeartbeat } from "./app/recovery";
import { loadLocale, localeOf, rememberedLanguage } from "./i18n";

installErrorReporting();
installHeartbeat();

const render = () =>
  createRoot(document.getElementById("root")!).render(<App />);
loadLocale(localeOf(rememberedLanguage())).then(render, render);
