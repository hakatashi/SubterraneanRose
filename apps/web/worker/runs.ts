import { analyze } from "./analysis.ts";
import type { Env, RunMessage } from "./env.ts";

/** Must be the same as max_retries in wrangler.jsonc. */
export const MAX_RETRIES = 3;
/** Of the compressed log. */
export const MAX_UPLOAD_BYTES = 2_000_000;
/** A small file can expand to more than the memory of the Worker. */
const MAX_LOG_BYTES = 32_000_000;

export interface RunRow {
  status: "pending" | "done" | "failed";
  error: string | null;
  summary: string | null;
  analysisVersion: number | null;
}

/** How the PC of the player identifies a run. */
type ClientRun = Pick<RunMessage, "userId" | "clientRunId">;

const key = ({ userId, clientRunId }: ClientRun, name: "log.gz" | "detail.json") => `runs/${userId}/${clientRunId}/${name}`;

/** Stores a compressed log, queues its analysis and returns the ID of the run. If this fails halfway, sending the same run again completes it. */
export async function receiveRun(env: Env, run: ClientRun, body: ReadableStream): Promise<string> {
  // The log is the original record, so an existing one is never overwritten.
  await env.BUCKET.put(key(run, "log.gz"), body, { onlyIf: new Headers({ "if-none-match": "*" }) });
  const now = new Date().toISOString();
  // "do nothing" would not return the ID of the existing run.
  const row = await env.DB.prepare(
    `insert into "run" ("id", "userId", "clientRunId", "status", "createdAt", "updatedAt") values (?, ?, ?, 'pending', ?, ?)
     on conflict ("userId", "clientRunId") do update set "updatedAt" = excluded."updatedAt" returning "id"`,
  ).bind(crypto.randomUUID(), run.userId, run.clientRunId, now, now).first<{ id: string }>();
  await env.QUEUE.send({ runId: row!.id, ...run });
  return row!.id;
}

/** Only finds runs of this user. */
export async function findRun(env: Env, userId: string, id: string) {
  const row = await env.DB.prepare(`select "clientRunId", "status", "error", "summary", "analysisVersion" from "run" where "id" = ? and "userId" = ?`)
    .bind(id, userId).first<RunRow & { clientRunId: string }>();
  if (!row) return null;
  const detail = row.status === "done" ? await env.BUCKET.get(key({ userId, clientRunId: row.clientRunId }, "detail.json")) : null;
  return { id, ...row, summary: row.summary && JSON.parse(row.summary), detail: detail && (await detail.json()) };
}

/** Analyzes a stored log. An exception makes the queue try again. */
export async function processRun(env: Env, module: WebAssembly.Module, run: RunMessage, attempts: number): Promise<void> {
  // Running out of CPU time or memory kills the Worker without a chance to record it. So the last attempt
  // records the failure first, and replaces it if it succeeds. The result of an earlier analysis stays.
  if (attempts > MAX_RETRIES) await finish(env, run, { status: "failed", error: "internal_error", summary: null, analysisVersion: null }, { keepDone: true });

  const stored = await env.BUCKET.get(key(run, "log.gz"));
  if (!stored) throw new Error("The log of a queued run is missing");
  const log = await decompress(stored.body);
  if (!log) return finish(env, run, { status: "failed", error: "too_large", summary: null, analysisVersion: null });

  const result = analyze(module, log);
  console.log({ message: "Analyzed a run", runId: run.runId, bytes: log.length, attempts, status: result.status });
  if (result.status !== "ok") {
    // Trying again would not help. The log stays, so that it can be analyzed after an update.
    const error = result.status === "invalid" ? "invalid_log" : result.status;
    return finish(env, run, { status: "failed", error, summary: null, analysisVersion: result.version });
  }
  await env.BUCKET.put(key(run, "detail.json"), JSON.stringify(result.detail), { httpMetadata: { contentType: "application/json" } });
  await finish(env, run, { status: "done", error: null, summary: JSON.stringify(result.summary), analysisVersion: result.version });
}

async function finish(env: Env, { userId, runId }: RunMessage, row: RunRow, { keepDone = false } = {}): Promise<void> {
  const { meta } = await env.DB.prepare(
    `update "run" set "status" = ?, "error" = ?, "summary" = ?, "analysisVersion" = ?, "updatedAt" = ? where "id" = ?${keepDone ? ` and "status" <> 'done'` : ""}`,
  ).bind(row.status, row.error, row.summary, row.analysisVersion, new Date().toISOString(), runId).run();
  if (!meta.changes) return;
  try {
    await env.NOTIFIER.getByName(userId).notifyRun(runId);
  } catch (error) {
    // Pages fetch the list again when they connect, so a lost notification must not fail the analysis.
    console.error("Could not send a notification", error);
  }
}

/** Returns null if the content is too large. */
async function decompress(body: ReadableStream): Promise<Uint8Array | null> {
  const chunks: Uint8Array[] = [];
  let length = 0;
  for await (const chunk of body.pipeThrough(new DecompressionStream("gzip")) as ReadableStream<Uint8Array>) {
    length += chunk.length;
    if (length > MAX_LOG_BYTES) return null;
    chunks.push(chunk);
  }
  const all = new Uint8Array(length);
  let at = 0;
  for (const chunk of chunks) {
    all.set(chunk, at);
    at += chunk.length;
  }
  return all;
}
