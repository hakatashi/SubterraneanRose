import type { Config } from "@react-router/dev/config";

// Only static files are generated. The Worker does not run React Router.
export default {
  ssr: false,
  prerender: ["/", "/login", "/device", "/devices", "/runs"],
} satisfies Config;
