import { readdirSync, readFileSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";
import type { Env } from "../worker/env.ts";

const MIGRATIONS = new URL("../migrations/", import.meta.url);

/** SQLite in memory with all migrations applied. Better Auth accepts it in place of D1. */
export function migratedDatabase(): DatabaseSync {
  const db = new DatabaseSync(":memory:");
  for (const file of readdirSync(MIGRATIONS).filter((f) => f.endsWith(".sql")).sort()) {
    db.exec(readFileSync(new URL(file, MIGRATIONS), "utf8"));
  }
  return db;
}

export function testEnv(db: DatabaseSync, overrides: Partial<Env> = {}): Env {
  return {
    DB: db as unknown as D1Database,
    ASSETS: { fetch: async () => new Response("page") } as unknown as Fetcher,
    APP_HOST: "app.test",
    MOD_HOST: "mod.test",
    BETTER_AUTH_URL: "https://app.test",
    BETTER_AUTH_SECRET: "only-for-tests-only-for-tests-only-for-tests",
    ALLOWED_EMAILS: "Allowed@example.com, second@example.com",
    GOOGLE_CLIENT_ID: "google-id",
    GOOGLE_CLIENT_SECRET: "google-secret",
    DISCORD_CLIENT_ID: "discord-id",
    DISCORD_CLIENT_SECRET: "discord-secret",
    ...overrides,
  } as Env;
}
