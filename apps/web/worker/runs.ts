import { ANALYSIS_VERSION, analyze, type StoredDetail, type Summary } from "./analysis.ts";
import type { Env, RunMessage } from "./env.ts";

/** Must be the same as max_retries in wrangler.jsonc. */
export const MAX_RETRIES = 3;
/** Of a compressed log, or of a replay. */
export const MAX_UPLOAD_BYTES = 2_000_000;
/** Of all files that one user can store per day (UTC). */
export const MAX_DAILY_BYTES = 50_000_000;
/** A small file can expand to more than the memory of the Worker. */
const MAX_LOG_BYTES = 32_000_000;
const DAY = 24 * 60 * 60 * 1000;
/** How long a run that did not change is left alone before it is queued again. All attempts of an analysis take about 30 seconds. */
export const REQUEUE_AFTER = 10 * 60 * 1000;

export interface RunRow {
  status: "pending" | "done" | "failed";
  error: string | null;
  summary: string | null;
  analysisVersion: number | null;
}

/** How the PC of the player identifies a run. */
type ClientRun = Pick<RunMessage, "userId" | "clientRunId">;

/** The files that the PC sends. They are stored once, and never overwritten. */
type FileName = "log.gz" | "replay.rpy";
const key = ({ userId, clientRunId }: ClientRun, name: FileName | `detail-v${number}.json`) =>
  `runs/${userId}/${clientRunId}/${name}`;
/** Each version has its own place. So if the database cannot be updated, its old summary still has the old detail. */
const detailName = (version: number) => `detail-v${version}.json` as const;

export interface Upload {
  body: ReadableStream;
  /** Size of the body */
  bytes: number;
  /** Of the body, in lowercase hex */
  sha256: string;
}
export type Received = { id: string } | { error: "bad_digest" | "different_log" | "daily_limit" };

/** Stores a compressed log, queues its analysis and returns the ID of the run. If this fails halfway, sending the same run again completes it. */
export async function receiveRun(env: Env, run: ClientRun, upload: Upload): Promise<Received> {
  // The log is the original record, so an existing one is never overwritten.
  // Together with the key, the ID is enough to register the run again (design.md, section 18.4).
  const stored = await storeOnce(env, key(run, "log.gz"), run.userId, upload, {
    runId: crypto.randomUUID(),
  });
  if ("error" in stored) {
    return stored.error === "different" ? { error: "different_log" } : { error: stored.error };
  }

  // The ID comes from the stored log, so that a run gets the same one if the database is lost.
  const id = stored.customMetadata?.runId ?? crypto.randomUUID();
  const now = new Date().toISOString();
  // "do nothing" would not return the existing run.
  const row = await env.DB.prepare(
    `insert into "run" ("id", "userId", "clientRunId", "status", "createdAt", "updatedAt") values (?, ?, ?, 'pending', ?, ?)
     on conflict ("userId", "clientRunId") do update set "updatedAt" = excluded."updatedAt" returning "id", "status"`,
  )
    .bind(id, run.userId, run.clientRunId, now, now)
    .first<{ id: string; status: RunRow["status"] }>();
  // A run that is still pending may never have reached the queue.
  if (row!.status === "pending") {
    await env.QUEUE.send({ runId: row!.id, ...run });
  }
  return { id: row!.id };
}

/** Whether the replay goes up to the end of the run. The recorder also saves it from time to time, in case the game crashes. */
export const REPLAY_STATES = ["complete", "partial"] as const;
export type ReplayState = (typeof REPLAY_STATES)[number];
export type ReceivedReplay =
  | { id: string }
  | { error: "run_not_found" | "bad_digest" | "different_replay" | "daily_limit" };

/** Stores the replay of a run that is already registered. There is only one per run, and the first one stays. */
export async function receiveReplay(
  env: Env,
  run: ClientRun,
  state: ReplayState,
  upload: Upload,
): Promise<ReceivedReplay> {
  const row = await env.DB.prepare(
    `select "id" from "run" where "userId" = ? and "clientRunId" = ?`,
  )
    .bind(run.userId, run.clientRunId)
    .first<{ id: string }>();
  if (!row) {
    return { error: "run_not_found" };
  }
  const stored = await storeOnce(env, key(run, "replay.rpy"), run.userId, upload, { state });
  if ("error" in stored) {
    return stored.error === "different" ? { error: "different_replay" } : { error: stored.error };
  }
  return { id: row.id };
}

/** "unknown" if the metadata of the file was lost. */
const replayState = ({ customMetadata }: R2Object): ReplayState | "unknown" =>
  REPLAY_STATES.find((s) => s === customMetadata?.state) ?? "unknown";

/** Returns the stored file, which may have been there before, or "different" if that one is not the same. */
async function storeOnce(
  env: Env,
  path: string,
  userId: string,
  upload: Upload,
  metadata: Record<string, string>,
): Promise<R2Object | { error: "bad_digest" | "different" | "daily_limit" }> {
  const stored =
    (await env.BUCKET.head(path)) ?? (await storeNew(env, path, userId, upload, metadata));
  if ("error" in stored) {
    return stored;
  }
  // A success would make the PC treat its file as delivered, although this one is not stored anywhere.
  return (await storedHash(env, path, stored)) === upload.sha256 ? stored : { error: "different" };
}

async function storedHash(env: Env, path: string, { checksums }: R2Object): Promise<string> {
  let hash = checksums.sha256;
  if (!hash) {
    // R2 only knows the hash if it was given when storing. Copying a file back from a backup can lose it.
    const object = await env.BUCKET.get(path);
    if (!object) {
      throw new Error("The stored file is missing");
    }
    hash = await crypto.subtle.digest("SHA-256", await object.arrayBuffer());
  }
  return Buffer.from(hash).toString("hex");
}

/** Returns the stored object, which is that of another request if it was faster. */
async function storeNew(
  env: Env,
  path: string,
  userId: string,
  { body, bytes, sha256 }: Upload,
  customMetadata: Record<string, string>,
): Promise<R2Object | { error: "bad_digest" | "daily_limit" }> {
  const day = new Date().toISOString().slice(0, 10);
  // Counting before storing keeps parallel requests within the limit.
  if (!(await countUpload(env, userId, day, bytes))) {
    return { error: "daily_limit" };
  }
  let stored: R2Object | null = null;
  try {
    stored = await env.BUCKET.put(path, body, {
      onlyIf: new Headers({ "if-none-match": "*" }),
      sha256,
      customMetadata,
    });
  } catch (error) {
    // The code of R2 for a wrong checksum
    if (error instanceof Error && error.message.includes("(10037)")) {
      return { error: "bad_digest" };
    }
    throw error;
  } finally {
    if (!stored) {
      await uncountUpload(env, userId, day, bytes);
    }
  }
  if (stored) {
    return stored;
  }
  const other = await env.BUCKET.head(path);
  if (!other) {
    throw new Error("The file that prevented storing another one is missing");
  }
  return other;
}

/** Returns false, and counts nothing, if this would exceed the limit of the day. */
async function countUpload(env: Env, userId: string, day: string, bytes: number): Promise<boolean> {
  const { meta } = await env.DB.prepare(
    `insert into "upload" ("userId", "day", "bytes") values (?, ?, ?)
     on conflict ("userId", "day") do update set "bytes" = "bytes" + excluded."bytes" where "bytes" + excluded."bytes" <= ?`,
  )
    .bind(userId, day, bytes, MAX_DAILY_BYTES)
    .run();
  return meta.changes > 0;
}

async function uncountUpload(env: Env, userId: string, day: string, bytes: number): Promise<void> {
  try {
    await env.DB.prepare(
      `update "upload" set "bytes" = "bytes" - ? where "userId" = ? and "day" = ?`,
    )
      .bind(bytes, userId, day)
      .run();
  } catch (error) {
    // The user can send a bit less today. The original error matters more.
    console.error("Could not correct the size of the uploads", error);
  }
}

/** For Retry-After. */
export const secondsUntilNextDay = (now = Date.now()) => Math.ceil((DAY - (now % DAY)) / 1000);

/** Only finds runs of this user. */
export async function findRun(env: Env, userId: string, id: string) {
  const row = await env.DB.prepare(
    `select "clientRunId", "status", "error", "summary", "analysisVersion", "createdAt" from "run" where "id" = ? and "userId" = ?`,
  )
    .bind(id, userId)
    .first<RunRow & { clientRunId: string; createdAt: string }>();
  if (!row) {
    return null;
  }
  const detail =
    row.status === "done" && row.analysisVersion !== null
      ? await env.BUCKET.get(
          key({ userId, clientRunId: row.clientRunId }, detailName(row.analysisVersion)),
        )
      : null;
  return {
    id,
    ...row,
    summary: row.summary === null ? null : (JSON.parse(row.summary) as Partial<Summary>),
    detail: detail && (await detail.json<StoredDetail>()),
  };
}

/** A run as the pages see it. The IDs that the PC made are left out, because only the public one is for pages. */
export interface RunOverview {
  id: string;
  status: RunRow["status"];
  error: string | null;
  /** When the server received it. */
  createdAt: string;
  /** Older versions of the analysis did not have all values. */
  summary: Partial<Omit<Summary, "previous">> | null;
}
export interface RunResult extends RunOverview {
  /** null if there is none, also for a run that was only analyzed by version 0. */
  detail: StoredDetail | null;
  /** null if there is none. */
  replay: ReplayState | "unknown" | null;
}

/** JSON leaves out what is undefined. */
const withoutPrevious = (summary: Partial<Summary> | null) =>
  summary && { ...summary, previous: undefined };

export async function readRun(env: Env, userId: string, id: string): Promise<RunResult | null> {
  const run = await findRun(env, userId, id);
  if (!run) {
    return null;
  }
  if (run.analysisVersion !== null && run.analysisVersion < ANALYSIS_VERSION) {
    try {
      await reanalyze(env, { runId: id, userId, clientRunId: run.clientRunId });
    } catch (e) {
      // The old result can still be shown, and a view after REQUEUE_AFTER tries again.
      console.error("Could not queue an outdated run", e);
    }
  }
  const { status, error, createdAt, summary, detail } = run;
  const replay = await env.BUCKET.head(key({ userId, clientRunId: run.clientRunId }, "replay.rpy"));
  return {
    id,
    status,
    error,
    createdAt,
    summary: withoutPrevious(summary),
    detail,
    replay: replay && replayState(replay),
  };
}

/** Only for the owner of the run. null if there is no such run, or if it has no replay. */
export async function readReplay(env: Env, userId: string, id: string) {
  const row = await env.DB.prepare(
    `select "clientRunId", "summary" from "run" where "id" = ? and "userId" = ?`,
  )
    .bind(id, userId)
    .first<{ clientRunId: string; summary: string | null }>();
  const object =
    row && (await env.BUCKET.get(key({ userId, clientRunId: row.clientRunId }, "replay.rpy")));
  if (!object) {
    return null;
  }
  // The game only lists files with such a name, and any four characters at the end. It is not known before the
  // analysis. The PC sent it, so it must not get into a header unchecked.
  const game = row.summary && (JSON.parse(row.summary) as Partial<Summary>).game;
  const name = game && /^th\d{2,3}$/.test(game) ? `${game}_ud${id.slice(0, 4)}` : id;
  return { body: object.body, bytes: object.size, name: `${name}.rpy` };
}

/**
 * Queues a run whose result is from an older version, unless that was done recently. Only "updatedAt" changes, so
 * the old result stays visible until there is a new one.
 */
async function reanalyze(env: Env, run: RunMessage): Promise<void> {
  const now = Date.now();
  // The condition is part of the update, so that of several views at the same time only one queues the run.
  const { meta } = await env.DB.prepare(
    `update "run" set "updatedAt" = ? where "id" = ? and "analysisVersion" < ? and "updatedAt" < ?`,
  )
    .bind(
      new Date(now).toISOString(),
      run.runId,
      ANALYSIS_VERSION,
      new Date(now - REQUEUE_AFTER).toISOString(),
    )
    .run();
  if (meta.changes) {
    await env.QUEUE.send(run);
  }
}

export const RUNS_PER_PAGE = 50;
/**
 * The latest runs of this user, or those that came before the run with the given ID. Within a category, this is about
 * when they began, and otherwise about when the server received them.
 */
export async function listRuns(
  env: Env,
  userId: string,
  { before, category }: { before?: string; category?: string } = {},
): Promise<{ runs: RunOverview[]; more: boolean }> {
  // A comparison with null would lose the runs without a date. This is also what the index has.
  const date = category === undefined ? `"createdAt"` : `ifnull("startedAt", '')`;
  const { results } = await env.DB.prepare(
    `select "id", "status", "error", "createdAt", "summary" from "run" where "userId" = ?${
      category === undefined ? "" : ` and "category" = ?`
    }${
      before === undefined
        ? ""
        : ` and (${date}, "id") < (select ${date}, "id" from "run" where "id" = ? and "userId" = ?)`
    } order by ${date} desc, "id" desc limit ?`,
  )
    .bind(
      userId,
      ...(category === undefined ? [] : [category]),
      ...(before === undefined ? [] : [before, userId]),
      RUNS_PER_PAGE + 1,
    )
    .all<Omit<RunOverview, "summary"> & { summary: string | null }>();
  return {
    runs: results.slice(0, RUNS_PER_PAGE).map((run) => ({
      ...run,
      summary: withoutPrevious(run.summary === null ? null : JSON.parse(run.summary)),
    })),
    more: results.length > RUNS_PER_PAGE,
  };
}

/** Analyzes a stored log. An exception makes the queue try again. */
export async function processRun(
  env: Env,
  module: WebAssembly.Module,
  run: RunMessage,
  attempts: number,
): Promise<void> {
  const before = await env.DB.prepare(`select "status" from "run" where "id" = ?`)
    .bind(run.runId)
    .first<Pick<RunRow, "status">>();
  // Analyzing a run again must not announce it as a new one.
  const notify = before?.status === "pending";

  // Running out of CPU time or memory kills the Worker without a chance to record it. So the last attempt
  // records the failure first, and replaces it if it succeeds. The result of an earlier analysis stays,
  // and so does an earlier reason for a failure, because it tells whether a new version can help.
  if (attempts > MAX_RETRIES) {
    await finish(
      env,
      run,
      { status: "failed", error: "internal_error", summary: null, analysisVersion: null },
      { notify, replaces: ["pending"] },
    );
  }

  const stored = await env.BUCKET.get(key(run, "log.gz"));
  if (!stored) {
    throw new Error("The log of a queued run is missing");
  }
  const log = await decompress(stored.body);
  // A result that an older version could get is worth more than the failure of this one.
  const failure = { notify, replaces: ["pending", "failed"] } as const;
  if (!log) {
    return finish(
      env,
      run,
      { status: "failed", error: "too_large", summary: null, analysisVersion: null },
      failure,
    );
  }

  const result = analyze(module, log);
  console.log({
    message: "Analyzed a run",
    runId: run.runId,
    bytes: log.length,
    attempts,
    status: result.status,
  });
  if (result.status !== "ok") {
    // Trying again would not help. The log stays, so that a newer version can analyze it.
    const error = result.status === "invalid" ? "invalid_log" : result.status;
    return finish(
      env,
      run,
      { status: "failed", error, summary: null, analysisVersion: result.version },
      failure,
    );
  }
  await env.BUCKET.put(key(run, detailName(result.version)), JSON.stringify(result.detail), {
    httpMetadata: { contentType: "application/json" },
  });
  await finish(
    env,
    run,
    {
      status: "done",
      error: null,
      summary: result.summary,
      analysisVersion: result.version,
    },
    { notify, replaces: ["pending", "failed", "done"] },
  );
}

/** In UTC, so that the texts can be compared. null if it is not a time with an offset from UTC. */
function startedAt(started: string | null | undefined): string | null {
  const time = /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?(?:Z|[+-]\d\d:\d\d)$/.test(started ?? "")
    ? Date.parse(started!)
    : Number.NaN;
  return Number.isNaN(time) ? null : new Date(time).toISOString();
}

/** Does nothing if the status of the run is not one of `replaces`. */
async function finish(
  env: Env,
  { userId, runId }: RunMessage,
  row: Omit<RunRow, "summary"> & { summary: Summary | null },
  { notify, replaces }: { notify: boolean; replaces: readonly RunRow["status"][] },
): Promise<void> {
  const { meta } = await env.DB.prepare(
    `update "run" set "status" = ?, "error" = ?, "summary" = ?, "analysisVersion" = ?, "category" = ?, "kind" = ?,
     "startedAt" = ?, "updatedAt" = ?
     where "id" = ? and "status" in (${replaces.map(() => "?").join(", ")})`,
  )
    .bind(
      row.status,
      row.error,
      row.summary && JSON.stringify(row.summary),
      row.analysisVersion,
      row.summary?.category ?? null,
      row.summary?.kind ?? null,
      startedAt(row.summary?.started),
      new Date().toISOString(),
      runId,
      ...replaces,
    )
    .run();
  if (!meta.changes || !notify) {
    return;
  }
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
  for await (const chunk of body.pipeThrough(
    new DecompressionStream("gzip"),
  ) as ReadableStream<Uint8Array>) {
    length += chunk.length;
    if (length > MAX_LOG_BYTES) {
      return null;
    }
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
