import React from "react";
import ReactDOM from "react-dom/client";
import "../lib/typography";
import MeetingPrompt from "./MeetingPrompt";
import "./MeetingPrompt.css";
import "@/i18n";

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <MeetingPrompt />
  </React.StrictMode>,
);
