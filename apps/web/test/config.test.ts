import { expect, test } from "vitest";
import { experimental_readRawConfig } from "wrangler";
import { MAX_RETRIES } from "../worker/runs.ts";

// Everything that the staging environment may use. Anything else, such as a resource of the
// production environment, fails CI. A new setting has to be added here on purpose.
const STAGING = {
  name: "subterranean-rose-dev",
  workers_dev: false,
  preview_urls: false,
  routes: [
    { pattern: "subrose-dev.hakatashi.com", custom_domain: true },
    { pattern: "throse-dev.hakatashi.com", custom_domain: true },
  ],
  vars: {
    APP_HOST: "subrose-dev.hakatashi.com",
    MOD_HOST: "throse-dev.hakatashi.com",
    BETTER_AUTH_URL: "https://subrose-dev.hakatashi.com",
  },
  d1_databases: [
    {
      binding: "DB",
      database_name: "subterranean-rose-dev",
      database_id: "fc37a3b2-c367-4a83-82cd-32a73d30ae65",
    },
  ],
  r2_buckets: [{ binding: "BUCKET", bucket_name: "subterranean-rose-dev" }],
  queues: {
    producers: [{ binding: "QUEUE", queue: "subterranean-rose-dev" }],
    consumers: [
      {
        queue: "subterranean-rose-dev",
        max_batch_size: 1,
        max_batch_timeout: 1,
        max_retries: MAX_RETRIES,
        retry_delay: 10,
      },
    ],
  },
  // Workers of the same account share the counts of a namespace.
  ratelimits: [
    { name: "DEVICE_CODE_LIMITER", namespace_id: "1601", simple: { limit: 5, period: 60 } },
    { name: "DEVICE_TOKEN_LIMITER", namespace_id: "1602", simple: { limit: 60, period: 60 } },
    { name: "RUN_LIMITER", namespace_id: "1603", simple: { limit: 120, period: 60 } },
  ],
  durable_objects: { bindings: [{ name: "NOTIFIER", class_name: "Notifier" }] },
  // A migration can take Durable Objects away from another Worker.
  migrations: [{ tag: "v1", new_sqlite_classes: ["Notifier"] }],
  // This can name other destinations for the logs.
  observability: { enabled: true },
};
// These cannot connect the Worker to another resource.
const HARMLESS = [
  "$schema",
  "main",
  "compatibility_date",
  "compatibility_flags",
  "dev",
  "assets",
  "secrets",
];

test("the staging environment uses only its own resources", () => {
  const { rawConfig } = experimental_readRawConfig({ config: "wrangler.jsonc" });
  const rest = Object.fromEntries(
    Object.entries(rawConfig).filter(([key]) => !HARMLESS.includes(key)),
  );
  expect(rest).toEqual(STAGING);
});
