import { reactRouter } from "@react-router/dev/vite";
import { defineConfig } from "vite";

const worker = "http://localhost:8787";
export default defineConfig(({ mode }) => ({
  // Vitest runs plain modules and does not need the framework plugin.
  plugins: mode === "test" ? [] : [reactRouter()],
  server: { proxy: { "/api": { target: worker, ws: true }, "/v1": worker } },
}));
