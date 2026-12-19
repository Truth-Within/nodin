import React from "react";
import { createRoot } from "react-dom/client";
import { invoke } from "@tauri-apps/api/core";
import "@xyflow/react/dist/style.css";
import "./style.css";
import { App } from "./App";

createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);

invoke<boolean>("smoke_enabled")
  .then((enabled) => {
    if (enabled) import("./smoke").then((m) => m.runSmoke());
  })
  .catch(() => {});
