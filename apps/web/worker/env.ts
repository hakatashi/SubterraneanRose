import type { Notifier } from "./notifier.ts";

/** The bindings in wrangler.jsonc. */
export interface Env {
  ASSETS: Fetcher;
  DB: D1Database;
  BUCKET: R2Bucket;
  QUEUE: Queue<Message>;
  NOTIFIER: DurableObjectNamespace<Notifier>;
  DEVICE_CODE_LIMITER: RateLimit;
  DEVICE_TOKEN_LIMITER: RateLimit;
  RUN_LIMITER: RateLimit;
  APP_HOST: string;
  MOD_HOST: string;
  BETTER_AUTH_URL: string;
  BETTER_AUTH_SECRET: string;
  ALLOWED_EMAILS: string;
  GOOGLE_CLIENT_ID: string;
  GOOGLE_CLIENT_SECRET: string;
  DISCORD_CLIENT_ID: string;
  DISCORD_CLIENT_SECRET: string;
}

export type Message = DiagnosticsMessage | RunMessage;

/** Asks for the analysis of a stored log. */
export interface RunMessage {
  runId: string;
  userId: string;
  clientRunId: string;
}

export interface DiagnosticsMessage {
  userId: string;
  id: string;
}
