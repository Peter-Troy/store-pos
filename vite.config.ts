import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Vite serves the UI during development; Tauri loads it from http://localhost:1420.
// strictPort: Tauri expects exactly this port, so fail loudly if it is taken.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
  },
  build: {
    target: "chrome110",
    outDir: "dist",
  },
});
