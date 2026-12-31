import { readdirSync, readFileSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";
import type { Env } from "../worker/env.ts";

const MIGRATIONS = new URL("../migrations/", import.meta.url);

/** SQLite in memory with all migrations applied, and with the part of D1 that the Worker uses. Better Auth accepts it as well. */
export function migratedDatabase(): DatabaseSync {
  const db = new DatabaseSync(":memory:");
  for (const file of readdirSync(MIGRATIONS)
    .filter((f) => f.endsWith(".sql"))
    .sort()) {
    db.exec(readFileSync(new URL(file, MIGRATIONS), "utf8"));
  }
  const prepare = db.prepare.bind(db);
  db.prepare = (sql: string) => {
    const statement = prepare(sql);
    return Object.assign(statement, {
      bind: (...values: (string | number | null)[]) => ({
        first: async () => statement.get(...values) ?? null,
        all: async () => ({ results: statement.all(...values) }),
        run: async () => ({ meta: { changes: Number(statement.run(...values).changes) } }),
      }),
    });
  };
  return db;
}

export function testEnv(db: DatabaseSync, overrides: Partial<Env> = {}): Env {
  return {
    DB: db as unknown as D1Database,
    ASSETS: { fetch: async () => new Response("page") } as unknown as Fetcher,
    APP_HOST: "app.test",
    MOD_HOST: "mod.test",
    DEVICE_CODE_LIMITER: { limit: async () => ({ success: true }) },
    DEVICE_TOKEN_LIMITER: { limit: async () => ({ success: true }) },
    RUN_LIMITER: { limit: async () => ({ success: true }) },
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
