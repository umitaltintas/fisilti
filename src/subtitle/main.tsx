import React from "react";
import ReactDOM from "react-dom/client";
import "../lib/typography";
import SubtitleOverlay from "./SubtitleOverlay";

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <SubtitleOverlay />
  </React.StrictMode>,
);
