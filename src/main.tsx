import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { ToastProvider } from "./components/ui";
import { TestModeBar } from "./components/TestMode";
// The app's typeface is bundled inside it, so it looks the same on every PC
// and never needs the internet. Atkinson Hyperlegible is built for reading at
// a distance and keeps 0/O and 1/l/I clearly apart (GCash references, barcodes).
// Four weights, because the gap from normal straight to bold was too big a
// jump: almost everything had to be bold to stand out at all. 500 and 600 give
// the quiet middle the screens actually needed.
import "@fontsource/atkinson-hyperlegible-next/400.css";
import "@fontsource/atkinson-hyperlegible-next/500.css";
import "@fontsource/atkinson-hyperlegible-next/600.css";
import "@fontsource/atkinson-hyperlegible-next/700.css";
import "@fontsource/atkinson-hyperlegible-next/800.css";
import "@fontsource/atkinson-hyperlegible-mono/400.css";
import "./styles.css";

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <ToastProvider>
      {/* Above every screen, login and first-run included. Shows only in test mode. */}
      <TestModeBar />
      <App />
    </ToastProvider>
  </React.StrictMode>
);
