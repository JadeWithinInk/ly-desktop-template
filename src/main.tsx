import { createRoot } from "react-dom/client";
import "qing-steel/react.css";
import "./styles.css";
import App from "./app/App";
import { installErrorReporting } from "./app/errors";

installErrorReporting();

createRoot(document.getElementById("root")!).render(<App />);
