import { index, route, type RouteConfig } from "@react-router/dev/routes";

export default [
  index("routes/landing.tsx"),
  route("login", "routes/login.tsx"),
  route("device", "routes/device.tsx"),
  route("devices", "routes/devices.tsx"),
  route("runs", "routes/runs.tsx"),
  route("runs/:id", "routes/run.tsx"),
] satisfies RouteConfig;
