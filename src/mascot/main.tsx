import React from "react";
import ReactDOM from "react-dom/client";
import "../lib/typography";
import Mascot from "./Mascot";
import "./Mascot.css";
import "@/i18n";

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <Mascot />
  </React.StrictMode>,
);
