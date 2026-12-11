import { createRoot } from "react-dom/client";
import "qing-steel/react.css";
import "./styles.css";
import App from "./app/App";
import { installErrorReporting } from "./app/errors";
import { installHeartbeat } from "./app/recovery";

installErrorReporting();
installHeartbeat();

createRoot(document.getElementById("root")!).render(<App />);
