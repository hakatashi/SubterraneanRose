import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import type { DatabaseSync } from "node:sqlite";
import { gunzipSync, gzipSync } from "node:zlib";
import { beforeEach, expect, test, vi } from "vitest";
import { type Api, findRuns, requeue } from "../scripts/requeue-runs.ts";
import { ANALYSIS_VERSION } from "../worker/analysis.ts";
import app from "../worker/app.ts";
import type { Env, RunMessage } from "../worker/env.ts";
import {
  MAX_DAILY_BYTES,
  MAX_RETRIES,
  MAX_UPLOAD_BYTES,
  processRun,
  REQUEUE_AFTER,
  RUNS_PER_PAGE,
  secondsUntilNextDay,
} from "../worker/runs.ts";
import { migratedDatabase, testEnv } from "./support.ts";

// The login itself is tested in auth.test.ts, and the tokens in devices.test.ts. Here, the cookie or the token is
// the ID of the user.
vi.mock("../worker/devices.ts", async (original) => ({
  ...(await original<typeof import("../worker/devices.ts")>()),
  authenticateDevice: async (_: Env, authorization?: string) => {
    const id = authorization?.match(/^Bearer (.+)$/)?.[1];
    return id ? { userId: id, email: `${id}@example.com` } : null;
  },
}));
vi.mock("../worker/auth.ts", async (original) => ({
  ...(await original<typeof import("../worker/auth.ts")>()),
  getAuth: () => ({
    api: {
      getSession: async ({ headers }: { headers: Headers }) => {
        const id = headers.get("cookie");
        return {
          headers: new Headers(),
          response: id && { user: { id, email: `${id}@example.com` } },
        };
      },
    },
  }),
}));

const ORIGIN = "https://app.test";
const ID = "01941f29-7c00-7000-8000-000000000001";
const wasm = new WebAssembly.Module(
  readFileSync(
    new URL(
      "../../../target/wasm32-unknown-unknown/release/subrose_analysis.wasm",
      import.meta.url,
    ),
  ),
);
const sample = (name: string) =>
  gzipSync(
    readFileSync(new URL(`../../../packages/event-format/samples/${name}`, import.meta.url)),
  );

const sha256 = (data: Uint8Array) => createHash("sha256").update(data).digest("hex");
const PATH = `runs/allowed/${ID}/log.gz`;

let db: DatabaseSync;
let env: Env;
let objects: Map<string, Uint8Array>;
let metadata: Map<string, Pick<R2Object, "checksums" | "customMetadata">>;
let queue: RunMessage[];
let notices: string[];

beforeEach(() => {
  db = migratedDatabase();
  for (const id of ["allowed", "second"]) {
    db.prepare(
      `insert into "user" ("id", "name", "email", "emailVerified", "createdAt", "updatedAt") values (?, ?, ?, 1, '', '')`,
    ).run(id, id, `${id}@example.com`);
  }
  objects = new Map();
  metadata = new Map();
  queue = [];
  notices = [];
  env = testEnv(db, {
    BUCKET: {
      async put(key: string, value: ReadableStream | string, options?: R2PutOptions) {
        const data = new Uint8Array(await new Response(value).arrayBuffer());
        // What R2 answers, according to a trial with wrangler.
        if (options?.sha256 && options.sha256 !== sha256(data)) {
          throw new Error(
            "put: The SHA-256 checksum you specified did not match what we received. (10037)",
          );
        }
        if (options?.onlyIf && objects.has(key)) {
          return null;
        }
        objects.set(key, data);
        metadata.set(key, {
          checksums: (options?.sha256
            ? { sha256: new Uint8Array(Buffer.from(options.sha256 as string, "hex")).buffer }
            : {}) as R2Checksums,
          customMetadata: options?.customMetadata,
        });
        return metadata.get(key);
      },
      head: async (key: string) => metadata.get(key) ?? null,
      async get(key: string) {
        const data = objects.get(key);
        if (!data) {
          return null;
        }
        const response = new Response(data.slice());
        return {
          ...metadata.get(key),
          size: data.length,
          body: response.body,
          json: () => response.json(),
          arrayBuffer: () => response.arrayBuffer(),
        };
      },
    } as unknown as R2Bucket,
    QUEUE: {
      send: async (message: RunMessage) => void queue.push(message),
    } as unknown as Env["QUEUE"],
    NOTIFIER: {
      getByName: (user: string) => ({
        notifyRun: async (id: string) => void notices.push(`${user} ${id}`),
      }),
    } as unknown as Env["NOTIFIER"],
  });
});

const send = (
  body: Uint8Array,
  {
    user = "allowed",
    id = ID,
    headers = {},
    file = "",
  }: { user?: string; id?: string; headers?: Record<string, string>; file?: string } = {},
) =>
  app.request(
    `https://mod.test/v1/runs/${id}${file}`,
    {
      method: "PUT",
      body: body as BodyInit,
      headers: {
        authorization: `Bearer ${user}`,
        "content-length": String(body.length),
        "x-content-sha256": sha256(body),
        ...headers,
      },
    },
    env,
  );
const sendReplay = (
  body: Uint8Array,
  state = "complete",
  { headers, ...options }: Parameters<typeof send>[1] = {},
) => send(body, { ...options, file: "/replay", headers: { "x-replay-state": state, ...headers } });
/** The ID that the server gave to the run of a user. */
const idOf = (user: string) =>
  db.prepare(`select "id" from "run" where "userId" = ?`).get(user)?.id as string;
const read = async (user = "allowed", id = idOf(user)) => {
  const res = await app.request(
    `${ORIGIN}/api/diagnostics/runs/${id}`,
    { headers: { cookie: user } },
    env,
  );
  return res.ok ? ((await res.json()) as Record<string, any>) : res.status;
};
const page = async (path: string, user = "allowed") => {
  const res = await app.request(`${ORIGIN}${path}`, { headers: { cookie: user } }, env);
  return res.ok ? ((await res.json()) as Record<string, any>) : res.status;
};
/** What counts towards the limit of the day. */
const counted = () => db.prepare(`select sum("bytes") as "bytes" from "upload"`).get()?.bytes ?? 0;
const work = async (attempts = 1) => {
  for (const message of queue.splice(0)) {
    await processRun(env, wasm, message, attempts);
  }
};

test("a log is stored, analyzed and announced", async () => {
  const log = sample("gameover-continue.log");
  const res = await send(log);
  expect(res.status).toBe(202);
  const { id } = (await res.json()) as { id: string };
  expect(id).not.toBe(ID);
  expect(await read()).toMatchObject({ status: "pending", summary: null, detail: null });
  expect(objects.get(PATH)).toEqual(new Uint8Array(log));
  await work();
  expect(await read()).toMatchObject({
    status: "done",
    error: null,
    analysisVersion: ANALYSIS_VERSION,
    summary: { end: "gameover", misses: 2, bombs: 1 },
    detail: { stages: [{ stage: 1, misses: 2, bombs: 1 }] },
  });
  expect(notices).toEqual([`allowed ${id}`]);
});

test("sending a run again changes nothing", async () => {
  const log = sample("gameover-continue.log");
  const first = await (await send(log)).json();
  await work();
  const again = await send(log);
  expect([again.status, await again.json()]).toEqual([202, first]);
  expect(queue).toEqual([]);
  expect(db.prepare(`select count(*) as "n" from "run"`).get()?.n).toBe(1);
  expect(counted()).toBe(log.length);
});

test("a different log for the same run is refused, and the first one stays", async () => {
  const log = sample("gameover-continue.log");
  await send(log);
  const res = await send(sample("continued.log"));
  expect([res.status, await res.json()]).toEqual([409, { error: "different_log" }]);
  expect(objects.get(PATH)).toEqual(new Uint8Array(log));
  expect(counted()).toBe(log.length);
});

test("of two different logs that arrive at the same time, one is refused", async () => {
  const logs = [sample("gameover-continue.log"), sample("continued.log")];
  // Neither request sees the log of the other one before storing its own.
  const head = env.BUCKET.head.bind(env.BUCKET);
  let early = 2;
  env.BUCKET.head = async (key: string) => (early-- > 0 ? null : head(key));
  const statuses = await Promise.all(logs.map(async (log) => (await send(log)).status));
  expect([...statuses].sort((a, b) => a - b)).toEqual([202, 409]);
  const winner = logs[statuses.indexOf(202)]!;
  expect(objects.get(PATH)).toEqual(new Uint8Array(winner));
  expect(counted()).toBe(winner.length);
});

test("a log that was damaged on the way is not stored, so that it can be sent again", async () => {
  const log = sample("continued.log");
  const res = await send(log.subarray(0, 100), { headers: { "x-content-sha256": sha256(log) } });
  expect([res.status, await res.json()]).toEqual([400, { error: "bad_digest" }]);
  expect([objects.size, queue.length, counted()]).toEqual([0, 0, 0]);
  expect((await send(log)).status).toBe(202);
});

test("a run that was stored but not registered or queued is completed by sending it again", async () => {
  vi.spyOn(console, "error").mockImplementation(() => {});
  const log = sample("continued.log");
  const { QUEUE } = env;
  env.QUEUE = {
    send: async () => {
      throw new Error("down");
    },
  } as unknown as Env["QUEUE"];
  expect((await send(log)).status).toBe(500);
  env.QUEUE = QUEUE;
  expect((await send(log)).status).toBe(202);
  expect(queue).toHaveLength(1);
  expect(counted()).toBe(log.length);
});

test("the stored log tells the ID of the run, in case the database is lost", async () => {
  const log = sample("continued.log");
  const { id } = (await (await send(log)).json()) as { id: string };
  expect(metadata.get(PATH)?.customMetadata).toEqual({ runId: id });
  db.exec(`delete from "run"`);
  expect(await (await send(log)).json()).toEqual({ id });
});

test("a stored log without a recorded hash, such as one from a backup, is compared by its content", async () => {
  const log = sample("continued.log");
  await send(log);
  metadata.set(PATH, { ...metadata.get(PATH)!, checksums: {} as R2Checksums });
  expect((await send(log)).status).toBe(202);
  expect((await send(sample("gameover-continue.log"))).status).toBe(409);
});

test("a failure of the storage does not use up the limit", async () => {
  vi.spyOn(console, "error").mockImplementation(() => {});
  env.BUCKET.put = async () => {
    throw new Error("down");
  };
  expect((await send(sample("continued.log"))).status).toBe(500);
  expect(counted()).toBe(0);
});

test("what exceeds the limit of the day is refused until the next day", async () => {
  vi.useFakeTimers({ now: Date.parse("2027-01-01T23:00:00Z"), toFake: ["Date"] });
  try {
    const log = sample("continued.log");
    const used = MAX_DAILY_BYTES - log.length;
    db.prepare(`insert into "upload" values ('allowed', '2027-01-01', ?)`).run(used + 1);
    const res = await send(log);
    expect([res.status, res.headers.get("retry-after"), await res.json()]).toEqual([
      429,
      "3600",
      { error: "daily_limit" },
    ]);
    expect([objects.size, queue.length, counted()]).toEqual([0, 0, used + 1]);
    expect((await send(log, { user: "second" })).status).toBe(202);

    // Exactly up to the limit is fine, and sending it again still works.
    db.prepare(`update "upload" set "bytes" = ? where "userId" = 'allowed'`).run(used);
    expect((await send(log)).status).toBe(202);
    expect((await send(log)).status).toBe(202);
    const other = { id: ID.replace(/1$/, "2") };
    expect((await send(log, other)).status).toBe(429);
    vi.setSystemTime(Date.parse("2027-01-02T00:00:00Z"));
    expect((await send(log, other)).status).toBe(202);
  } finally {
    vi.useRealTimers();
  }
  expect(secondsUntilNextDay(Date.parse("2027-01-01T00:00:00Z"))).toBe(86_400);
});

test("too many requests of one user are refused", async () => {
  const keys: string[] = [];
  env.RUN_LIMITER = { limit: async ({ key }) => (keys.push(key), { success: false }) };
  const res = await send(sample("continued.log"));
  expect([res.status, res.headers.get("retry-after"), await res.json()]).toEqual([
    429,
    "60",
    { error: "rate_limited" },
  ]);
  expect([keys, objects.size]).toEqual([["allowed"], 0]);
});

test("the same client ID of another person is a different run", async () => {
  await send(sample("gameover-continue.log"));
  await work();
  expect(await read("second", idOf("allowed"))).toBe(404);
  await send(sample("continued.log"), { user: "second" });
  expect(idOf("second")).not.toBe(idOf("allowed"));
  await work();
  expect(await read()).toMatchObject({ summary: { end: "gameover" } });
  expect(await read("second")).toMatchObject({ summary: { end: "title" } });
  expect(await read("second", idOf("allowed"))).toBe(404);
  expect(await read("second", ID)).toBe(404);
});

const REPLAY = Buffer.from("t11r complete");
const REPLAY_PATH = `runs/allowed/${ID}/replay.rpy`;
const download = (user = "allowed", id = idOf("allowed")) =>
  app.request(`${ORIGIN}/api/runs/${id}/replay`, { headers: { cookie: user } }, env);

test("a replay is stored once, and only its owner can get it", async () => {
  const log = sample("gameover-continue.log");
  const run = await (await send(log)).json();
  expect(await page(`/api/runs/${idOf("allowed")}`)).toMatchObject({ replay: null });
  expect((await download()).status).toBe(404);
  for (let i = 0; i < 2; i++) {
    const res = await sendReplay(REPLAY);
    expect([res.status, await res.json()]).toEqual([202, run]);
  }
  expect(counted()).toBe(log.length + REPLAY.length);
  // Nothing but the log is analyzed.
  expect(queue).toHaveLength(1);

  // The game is not known yet.
  const id = idOf("allowed");
  expect((await download()).headers.get("content-disposition")).toBe(
    `attachment; filename="${id}.rpy"`,
  );
  await work();
  const res = await download();
  expect(Buffer.from(await res.arrayBuffer())).toEqual(REPLAY);
  expect(res.headers.get("content-disposition")).toBe(
    `attachment; filename="th11_ud${id.slice(0, 4)}.rpy"`,
  );
  expect(res.headers.get("cache-control")).toBe("private, no-store");
  expect(await page(`/api/runs/${id}`)).toMatchObject({ replay: "complete", status: "done" });

  expect((await download("second")).status).toBe(404);
  expect((await download("")).status).toBe(401);
  // The token of a PC can only send.
  const withToken = await app.request(
    `${ORIGIN}/api/runs/${id}/replay`,
    { headers: { authorization: "Bearer allowed" } },
    env,
  );
  expect(withToken.status).toBe(401);
});

test("a name of a game that the PC made up does not get into the header", async () => {
  await send(sample("gameover-continue.log"));
  await sendReplay(REPLAY);
  db.prepare(`update "run" set "summary" = ?`).run(
    JSON.stringify({ game: 'th11"; filename="y.exe' }),
  );
  expect((await download()).headers.get("content-disposition")).toBe(
    `attachment; filename="${idOf("allowed")}.rpy"`,
  );
});

test("a different replay for the same run is refused, and the first one stays", async () => {
  await send(sample("gameover-continue.log"));
  expect((await sendReplay(Buffer.from("partial"), "partial")).status).toBe(202);
  const res = await sendReplay(REPLAY);
  expect([res.status, await res.json()]).toEqual([409, { error: "different_replay" }]);
  expect(Buffer.from(objects.get(REPLAY_PATH)!)).toEqual(Buffer.from("partial"));
  expect(await page(`/api/runs/${idOf("allowed")}`)).toMatchObject({ replay: "partial" });
});

test("a replay needs a registered run of the same person", async () => {
  const missing = async (user?: string) => {
    const res = await sendReplay(REPLAY, "complete", user ? { user } : {});
    return [res.status, await res.json()];
  };
  expect(await missing()).toEqual([404, { error: "run_not_found" }]);
  await send(sample("continued.log"));
  expect(await missing("second")).toEqual([404, { error: "run_not_found" }]);
  expect([...objects.keys()]).toEqual([PATH]);
  expect((await sendReplay(REPLAY)).status).toBe(202);
});

test("a replay that is refused changes nothing about the run", async () => {
  const log = sample("gameover-continue.log");
  await send(log);
  const error = async (res: Response) => [res.status, ((await res.json()) as any).error];
  expect(await error(await sendReplay(REPLAY, "other"))).toEqual([400, "bad_replay_state"]);
  const cut = { headers: { "x-content-sha256": sha256(REPLAY) } };
  expect(await error(await sendReplay(REPLAY.subarray(0, 4), "complete", cut))).toEqual([
    400,
    "bad_digest",
  ]);
  const large = { headers: { "content-length": String(MAX_UPLOAD_BYTES + 1) } };
  expect(await error(await sendReplay(REPLAY, "complete", large))).toEqual([413, "too_large"]);
  db.prepare(`update "upload" set "bytes" = ?`).run(MAX_DAILY_BYTES);
  const limited = await sendReplay(REPLAY);
  expect(Number(limited.headers.get("retry-after"))).toBeGreaterThan(0);
  expect(await error(limited)).toEqual([429, "daily_limit"]);

  expect([objects.size, counted()]).toEqual([1, MAX_DAILY_BYTES]);
  await work();
  expect(await page(`/api/runs/${idOf("allowed")}`)).toMatchObject({
    status: "done",
    replay: null,
  });
  expect(notices).toHaveLength(1);
});

test.each([
  ["crashed.log", "done", null],
  ["damaged.log", "done", null],
  ["power-loss.log", "done", null],
  ["not-a-log.log", "failed", "invalid_log"],
  ["bad-header.log", "failed", "invalid_log"],
  ["newer-version.log", "failed", "unsupported_version"],
])("%s is kept and analyzed without retrying", async (name, status, error) => {
  const log = sample(name);
  expect((await send(log)).status).toBe(202);
  await work();
  expect(await read()).toMatchObject({ status, error });
  expect(objects.get(PATH)).toEqual(new Uint8Array(log));
  expect(notices).toHaveLength(1);
});

test("a log that expands too much is marked as failed", async () => {
  await send(gzipSync(Buffer.alloc(33_000_000)));
  await work();
  expect(await read()).toMatchObject({ status: "failed", error: "too_large" });
});

test("a new version of the analysis replaces the old result, and only as a whole", async () => {
  await send(sample("gameover-continue.log"));
  const [message] = queue;
  await work();
  const current = await read();
  // As if an older version had analyzed it.
  const detail = { stages: [], old: true };
  const path = PATH.replace("log.gz", "detail-v0.json");
  objects.set(path, Buffer.from(JSON.stringify(detail)));
  db.exec(`update "run" set "analysisVersion" = 0, "summary" = '{"old":true}'`);
  expect(await read()).toMatchObject({ summary: { old: true }, detail });

  const { DB } = env;
  env.DB = {
    prepare: () => {
      throw new Error("down");
    },
  } as unknown as D1Database;
  await expect(processRun(env, wasm, message!, 1)).rejects.toThrow("down");
  env.DB = DB;
  expect(await read()).toMatchObject({ summary: { old: true }, detail });

  await processRun(env, wasm, message!, 1);
  expect(await read()).toEqual(current);
});

test("a run is marked as failed only at the last attempt", async () => {
  await send(Buffer.from("not gzip"));
  const [message] = queue;
  for (let attempts = 1; attempts <= MAX_RETRIES; attempts++) {
    await expect(processRun(env, wasm, message!, attempts)).rejects.toThrow();
    expect(await read()).toMatchObject({ status: "pending" });
  }
  await expect(processRun(env, wasm, message!, MAX_RETRIES + 1)).rejects.toThrow();
  expect(await read()).toMatchObject({ status: "failed", error: "internal_error" });
  expect(notices).toHaveLength(1);
});

test("a failure when a message is delivered again keeps the earlier result", async () => {
  await send(sample("gameover-continue.log"));
  const [message] = queue;
  await work();
  queue.push(message!);
  objects.delete(PATH);
  await expect(work(MAX_RETRIES + 1)).rejects.toThrow();
  expect(await read()).toMatchObject({ status: "done", error: null, summary: { end: "gameover" } });
  expect(notices).toHaveLength(1);
});

/** As scripts/requeue-runs.ts sees Cloudflare. */
const target = { databaseId: "db", queueName: "runs" };
let batches: number[];
const api: Api = async (path, body) => {
  if (path === "/d1/database/db/query") {
    const { sql, params } = body as { sql: string; params: (string | number)[] };
    return [{ results: db.prepare(sql).all(...params) }];
  }
  if (path.startsWith("/queues?")) {
    return ["other", "runs"].map((name) => ({ queue_id: `id-of-${name}`, queue_name: name }));
  }
  expect(path).toBe("/queues/id-of-runs/messages/batch");
  const { messages } = body as { messages: { body: RunMessage; content_type: string }[] };
  expect(messages.every((m) => m.content_type === "json")).toBe(true);
  queue.push(...messages.map((m) => m.body));
  batches.push(messages.length);
  return {};
};
beforeEach(() => void (batches = []));
const later = () => Date.now() + REQUEUE_AFTER + 1000;

test("a run that stayed pending because the database was down is found and analyzed", async () => {
  await send(sample("gameover-continue.log"));
  const [message] = queue.splice(0);
  const { DB } = env;
  env.DB = {
    prepare: () => {
      throw new Error("down");
    },
  } as unknown as D1Database;
  for (let attempts = 1; attempts <= MAX_RETRIES + 1; attempts++) {
    await expect(processRun(env, wasm, message!, attempts)).rejects.toThrow("down");
  }
  env.DB = DB;
  expect(await read()).toMatchObject({ status: "pending" });

  // It could still be on its way.
  expect(await findRuns(api, target)).toEqual([]);
  const runs = await findRuns(api, target, { now: later() });
  expect(runs).toMatchObject([{ runId: idOf("allowed"), status: "pending" }]);
  await requeue(api, target, runs);
  expect(queue).toEqual([message]);
  await work();
  const result = await read();
  expect(result).toMatchObject({ status: "done", summary: { end: "gameover" } });

  // The list can be out of date. Neither a success nor a failure loses the result.
  await requeue(api, target, runs);
  await work();
  expect(await read()).toEqual(result);
  await requeue(api, target, runs);
  env.BUCKET.get = async () => {
    throw new Error("down");
  };
  await expect(work(MAX_RETRIES + 1)).rejects.toThrow("down");
  expect(db.prepare(`select "status", "error" from "run"`).get()).toEqual({
    status: "done",
    error: null,
  });
  expect(await findRuns(api, target, { failed: true, now: later() })).toEqual([]);
});

test("a run that failed for an internal reason can be analyzed after the cause is gone", async () => {
  await send(sample("gameover-continue.log"));
  const get = env.BUCKET.get.bind(env.BUCKET);
  env.BUCKET.get = async () => {
    throw new Error("down");
  };
  await expect(work(MAX_RETRIES + 1)).rejects.toThrow("down");
  env.BUCKET.get = get;
  // The log itself is the reason here, so trying again would not help.
  await send(sample("not-a-log.log"), { user: "second" });
  await work();

  expect(await findRuns(api, target, { now: later() })).toEqual([]);
  const runs = await findRuns(api, target, { failed: true, now: later() });
  expect(runs).toMatchObject([{ runId: idOf("allowed"), status: "failed" }]);
  await requeue(api, target, runs);
  await work();
  expect(await read()).toMatchObject({
    status: "done",
    error: null,
    summary: { end: "gameover" },
    detail: { stages: [{ stage: 1 }] },
  });
});

/** As if an older version had analyzed the run of this user a while ago. */
const age = (user = "allowed") => {
  objects.set(
    `runs/${user}/${ID}/detail-v0.json`,
    Buffer.from(JSON.stringify({ stages: [], old: true })),
  );
  db.prepare(
    `update "run" set "analysisVersion" = 0, "updatedAt" = '2026-01-01T00:00:00.000Z',
     "summary" = case "status" when 'done' then '{"old":true}' end where "userId" = ?`,
  ).run(user);
};
const old = { status: "done", summary: { old: true }, detail: { old: true } };

test("seeing an outdated run analyzes it again, without announcing it", async () => {
  await send(sample("gameover-continue.log"));
  const [message] = queue;
  await work();
  const path = `/api/runs/${idOf("allowed")}`;
  const current = await page(path);
  await page(path);
  expect(queue).toEqual([]);

  age();
  // Another person does not see it.
  expect(await page(path, "second")).toBe(404);
  expect(queue).toEqual([]);
  // The old result is there until the new one is, and several views queue the run only once.
  expect(await Promise.all([page(path), page(path)])).toMatchObject([old, old]);
  expect(await page(path)).toMatchObject(old);
  expect(queue).toEqual([message]);
  await work();
  expect(await page(path)).toEqual(current);
  expect(await read()).toMatchObject({ analysisVersion: ANALYSIS_VERSION });
  expect(queue).toEqual([]);
  expect(notices).toHaveLength(1);
});

test("an outdated run stays visible if it cannot be queued or analyzed, and is tried again later", async () => {
  vi.spyOn(console, "error").mockImplementation(() => {});
  await send(sample("gameover-continue.log"));
  await work();
  age();
  const path = `/api/runs/${idOf("allowed")}`;
  const { QUEUE } = env;
  env.QUEUE = {
    send: async () => {
      throw new Error("down");
    },
  } as unknown as Env["QUEUE"];
  expect(await page(path)).toMatchObject(old);
  env.QUEUE = QUEUE;

  // No matter whether the analysis breaks off or cannot read the log any more.
  for (const log of [Buffer.from("not gzip"), sample("not-a-log.log")]) {
    age();
    expect(await page(path)).toMatchObject(old);
    expect(queue).toHaveLength(1);
    objects.set(PATH, new Uint8Array(log));
    await work(MAX_RETRIES + 1).catch(() => {});
    expect(await page(path)).toMatchObject(old);
    expect(queue).toEqual([]);
  }
});

test("a log that was too new is analyzed again when seen after an update", async () => {
  const path = () => `/api/runs/${idOf("allowed")}`;
  await send(sample("newer-version.log"));
  await work();
  expect(await page(path())).toMatchObject({ status: "failed", error: "unsupported_version" });
  expect(queue).toEqual([]);
  age();
  await page(path());
  expect(queue).toHaveLength(1);

  // An internal error must not hide that a new version can help.
  objects.delete(PATH);
  await expect(work(MAX_RETRIES + 1)).rejects.toThrow();
  expect(await page(path())).toMatchObject({ error: "unsupported_version" });

  age();
  await page(path());
  // As if this version could read it.
  objects.set(PATH, new Uint8Array(sample("gameover-continue.log")));
  await work();
  expect(await page(path())).toMatchObject({ status: "done", summary: { end: "gameover" } });
  expect(notices).toHaveLength(1);
});

test("the script finds the outdated runs that nobody looked at", async () => {
  await send(sample("gameover-continue.log"));
  await send(sample("newer-version.log"), { user: "second" });
  await work();
  const now = later();
  expect(await findRuns(api, target, { outdated: true, now })).toEqual([]);
  age("allowed");
  age("second");
  expect(await findRuns(api, target, { failed: true, now })).toEqual([]);
  const runs = await findRuns(api, target, { outdated: true, now });
  expect(runs.map((r) => r.status).sort()).toEqual(["done", "failed"]);
  await requeue(api, target, runs);
  await work();
  expect(await read()).toMatchObject({ summary: { end: "gameover" } });
  expect(await findRuns(api, target, { outdated: true, now })).toEqual([]);
  expect(notices).toHaveLength(2);
});

test("many runs are queued again in batches", async () => {
  const runs = Array.from({ length: 201 }, (_, i) => ({
    runId: `run-${i}`,
    userId: "allowed",
    clientRunId: `${i}`,
    status: "pending" as const,
    updatedAt: "",
  }));
  await requeue(api, target, runs);
  expect(batches).toEqual([100, 100, 1]);
  expect(queue.map((m) => m.runId)).toEqual(runs.map((r) => r.runId));
  await expect(requeue(api, { ...target, queueName: "missing" }, runs)).rejects.toThrow("missing");
});

test("a success at the last attempt replaces the failure", async () => {
  await send(sample("continued.log"));
  await work(MAX_RETRIES + 1);
  expect(await read()).toMatchObject({ status: "done", error: null });
});

test("a failed notification does not fail the analysis", async () => {
  env.NOTIFIER = {
    getByName: () => ({
      notifyRun: async () => {
        throw new Error("down");
      },
    }),
  } as unknown as Env["NOTIFIER"];
  vi.spyOn(console, "error").mockImplementation(() => {});
  await send(sample("continued.log"));
  await work();
  expect(await read()).toMatchObject({ status: "done" });
});

test("only an allowed person can send a log, and only within the limits", async () => {
  const log = sample("continued.log");
  const status = async (options: Parameters<typeof send>[1]) => (await send(log, options)).status;
  expect(await status({ user: "" })).toBe(401);
  expect(await status({ user: "stranger" })).toBe(403);
  expect(await status({ id: "..%2Fx" })).toBe(400);
  for (const digest of ["", "x", sha256(log).toUpperCase()]) {
    expect(await status({ headers: { "x-content-sha256": digest } })).toBe(400);
  }
  expect(await status({ headers: { "content-length": "" } })).toBe(411);
  expect(await status({ headers: { "content-length": String(MAX_UPLOAD_BYTES + 1) } })).toBe(413);
  expect(
    (
      await app.request(
        `${ORIGIN}/v1/runs/${ID}`,
        { method: "PUT", headers: { authorization: "Bearer allowed" } },
        env,
      )
    ).status,
  ).toBe(404);
  expect([objects.size, queue.length]).toEqual([0, 0]);
});

test("notifications need a WebSocket request from the own site and a login", async () => {
  const status = async (headers: Record<string, string>) =>
    (await app.request(`${ORIGIN}/api/notifications`, { headers }, env)).status;
  expect(await status({ cookie: "allowed", origin: ORIGIN })).toBe(426);
  expect(
    await status({ cookie: "allowed", upgrade: "websocket", origin: "https://evil.test" }),
  ).toBe(403);
  expect(await status({ cookie: "allowed", upgrade: "websocket" })).toBe(403);
  expect(await status({ upgrade: "websocket", origin: ORIGIN })).toBe(401);
});

test("the pages get the runs of the user, without the IDs of the PC", async () => {
  await send(sample("continued.log"));
  const id = idOf("allowed");
  expect(await page("/api/runs")).toMatchObject({
    runs: [{ id, status: "pending", summary: null }],
    more: false,
  });
  await work();
  const list = await page("/api/runs");
  const run = await page(`/api/runs/${id}`);
  expect(list).toMatchObject({ runs: [{ id, status: "done", summary: { kind: "continued" } }] });
  expect(run).toMatchObject({ id, status: "done", summary: { end: "title" } });
  expect(run).toHaveProperty("detail.stages.0.sections");
  // The log names both the run and the one before it.
  expect(await read()).toMatchObject({ clientRunId: ID, summary: { previous: ID } });
  expect(JSON.stringify([list, run])).not.toContain(ID);
});

test("nobody can see the runs of another person", async () => {
  await send(sample("gameover-continue.log"));
  await work();
  const id = idOf("allowed");
  expect(await page("/api/runs", "second")).toEqual({ runs: [], more: false });
  expect(await page(`/api/runs/${id}`, "second")).toBe(404);
  await send(sample("continued.log"), { user: "second" });
  // The run of the other person does not work as a position either, even if there are runs before it.
  db.exec(`update "run" set "createdAt" = '2026-01-01' where "userId" = 'second'`);
  expect(await page(`/api/runs?before=${id}`, "second")).toEqual({ runs: [], more: false });
  expect(await page("/api/runs", "second")).toMatchObject({ runs: [{ id: idOf("second") }] });
  for (const [user, status] of [
    ["", 401],
    ["stranger", 403],
  ] as const) {
    expect(await page("/api/runs", user)).toBe(status);
    expect(await page(`/api/runs/${id}`, user)).toBe(status);
  }
});

test("the list has the latest runs first, and older ones on request", async () => {
  const total = RUNS_PER_PAGE + 5;
  for (let i = 0; i < total; i++) {
    const n = String(i).padStart(3, "0");
    // Several runs can arrive at the same time.
    const at = `2027-01-01T00:00:${String(i >> 2).padStart(2, "0")}.000Z`;
    db.prepare(
      `insert into "run" ("id", "userId", "clientRunId", "status", "createdAt", "updatedAt") values (?, 'allowed', ?, 'pending', ?, ?)`,
    ).run(`run-${n}`, n, at, at);
  }
  const first = (await page("/api/runs")) as { runs: { id: string }[]; more: boolean };
  expect([first.runs.length, first.more]).toEqual([RUNS_PER_PAGE, true]);
  const rest = await page(`/api/runs?before=${first.runs.at(-1)!.id}`);
  expect(rest).toMatchObject({ more: false });
  const ids = [...first.runs, ...(rest as typeof first).runs].map((r) => r.id);
  expect(ids).toEqual(
    Array.from({ length: total }, (_, i) => `run-${String(total - 1 - i).padStart(3, "0")}`),
  );
});

/** A log with other values in its header. */
const sampleWith = (name: string, header: Record<string, unknown>) => {
  const [first, ...rows] = gunzipSync(sample(name)).toString().split("\n");
  const [magic, version, json] = first!.split("\t");
  const changed = JSON.stringify({ ...JSON.parse(json!), ...header });
  return gzipSync([[magic, version, changed].join("\t"), ...rows].join("\n"));
};
const clientId = (n: number) => `01941f29-7c00-7000-8000-${String(n).padStart(12, "0")}`;
/** Sends and analyzes runs, and returns their public IDs. */
const play = async (headers: Record<string, unknown>[], user = "allowed") => {
  const ids: string[] = [];
  for (const [i, header] of headers.entries()) {
    const log = sampleWith("gameover-continue.log", header);
    const res = await send(log, { user, id: clientId(i + 1) });
    ids.push(((await res.json()) as { id: string }).id);
  }
  await work();
  return ids;
};
const change = async (method: "POST" | "PUT", path: string, goal: unknown, user = "allowed") => {
  const res = await app.request(
    `${ORIGIN}/api/categories/${path}`,
    { method, headers: { cookie: user, origin: ORIGIN }, body: JSON.stringify({ goal }) },
    env,
  );
  return res.ok ? ((await res.json()) as Record<string, any>).challenges : res.status;
};
const REIMU_A = "th11.normal.reimu-a";
const MARISA_C = "th11.hard.marisa-c";
const marisaC = { difficulty: 2, character: 1, shot: 2 };

test("runs are assigned to categories, and never by a guess", async () => {
  const [first, , latest, unknown, undated] = await play([
    { started: "2027-01-01T12:00:00+09:00" },
    { ...marisaC, started: "2027-01-03T00:00:00+09:00" },
    // Later than the first one, although its local time is earlier.
    { kind: "continued", started: "2027-01-01T11:00:00+00:00" },
    { game: "th99", started: "2027-01-04T00:00:00+09:00" },
    { kind: "practice", started: "yesterday" },
  ]);
  const clear = [{ goal: ["clear"], selected: true }];
  expect(await page("/api/categories")).toEqual({
    categories: [
      {
        id: MARISA_C,
        runs: [{ kind: "full", count: 1 }],
        lastStartedAt: "2027-01-02T15:00:00.000Z",
        challenges: clear,
      },
      {
        id: REIMU_A,
        runs: [
          { kind: "continued", count: 1 },
          { kind: "full", count: 1 },
          { kind: "practice", count: 1 },
        ],
        lastStartedAt: "2027-01-01T11:00:00.000Z",
        challenges: clear,
      },
    ],
  });
  const list = await page(`/api/categories/${REIMU_A}/runs`);
  expect(list).toMatchObject({
    runs: [
      { id: latest, summary: { kind: "continued" } },
      { id: first, summary: { kind: "full" } },
      { id: undated, summary: { kind: "practice" } },
    ],
    more: false,
  });
  expect(JSON.stringify(list)).not.toContain(clientId(1));
  expect(await page(`/api/runs/${unknown}`)).toMatchObject({
    status: "done",
    summary: { game: "th99", category: null },
  });
});

test("the runs of a category are listed in parts, also those without a date", async () => {
  const total = RUNS_PER_PAGE * 2 + 5;
  for (let i = 0; i < total; i++) {
    const n = String(i).padStart(3, "0");
    const at =
      i < RUNS_PER_PAGE + 10 ? null : `2027-01-01T00:00:${String(i >> 2).padStart(2, "0")}.000Z`;
    db.prepare(
      `insert into "run" ("id", "userId", "clientRunId", "status", "category", "startedAt", "createdAt", "updatedAt")
       values (?, 'allowed', ?, 'done', ?, ?, '', '')`,
    ).run(`run-${n}`, n, i === 7 ? MARISA_C : REIMU_A, at);
  }
  const ids: string[] = [];
  let more = true;
  while (more) {
    const query = ids.length ? `?before=${ids.at(-1)}` : "";
    const part = (await page(`/api/categories/${REIMU_A}/runs${query}`)) as Record<string, any>;
    ids.push(...part.runs.map((r: { id: string }) => r.id));
    more = part.more;
  }
  const all = Array.from(
    { length: total },
    (_, i) => `run-${String(total - 1 - i).padStart(3, "0")}`,
  );
  expect(ids).toEqual(all.filter((id) => id !== "run-007"));
});

test("challenges can be added to a category, and one of them is selected", async () => {
  await play([{}, marisaC]);
  const challenges = `${REIMU_A}/challenges`;
  const selected = `${REIMU_A}/selected-challenge`;
  const clear = (now: boolean) => ({ goal: ["clear"], selected: now });
  const nmnb = (now: boolean) => ({ goal: ["clear", "no_bomb", "no_miss"], selected: now });
  const nb = (now: boolean) => ({ goal: ["clear", "no_bomb"], selected: now });

  expect(await change("PUT", selected, ["clear", "no_bomb"])).toBe(404);
  // The order and repetitions do not matter, and adding one again changes nothing.
  expect(await change("POST", challenges, ["no_miss", "clear", "no_bomb"])).toEqual([
    clear(true),
    nmnb(false),
  ]);
  expect(await change("PUT", selected, ["clear", "no_bomb", "no_miss"])).toEqual([
    clear(false),
    nmnb(true),
  ]);
  db.exec(`update "challenge" set "createdAt" = '2026-01-01'`);
  const again = ["clear", "no_bomb", "no_miss", "no_miss"];
  expect(await change("POST", challenges, again)).toEqual([clear(false), nmnb(true)]);
  expect(await change("POST", challenges, ["clear"])).toEqual([clear(false), nmnb(true)]);
  await change("POST", challenges, ["clear", "no_bomb"]);
  expect(await change("PUT", selected, ["no_bomb", "clear"])).toEqual([
    clear(false),
    nmnb(false),
    nb(true),
  ]);
  // One that does not exist must not take the selection away.
  expect(await change("PUT", selected, ["clear", "no_miss"])).toBe(404);
  expect((await page("/api/categories")) as object).toMatchObject({
    categories: expect.arrayContaining([
      expect.objectContaining({ id: REIMU_A, challenges: [clear(false), nmnb(false), nb(true)] }),
      expect.objectContaining({ id: MARISA_C, challenges: [clear(true)] }),
    ]),
  });
  expect(await change("PUT", selected, ["clear"])).toEqual([clear(true), nmnb(false), nb(false)]);

  for (const goal of [undefined, null, "clear", [], ["no_miss"], ["clear", "x"], ["clear", 1]]) {
    expect(await change("POST", challenges, goal)).toBe(400);
  }
  // Not played, or not a category at all.
  for (const category of ["th11.easy.reimu-a", "x"]) {
    expect(await change("POST", `${category}/challenges`, ["clear"])).toBe(404);
    expect(await change("PUT", `${category}/selected-challenge`, ["clear"])).toBe(404);
  }
});

test("nobody can see or change the categories and challenges of another person", async () => {
  const [id] = await play([marisaC, { ...marisaC, started: "2026-01-01T00:00:00Z" }]);
  const goal = ["clear", "no_miss"];
  await change("POST", `${MARISA_C}/challenges`, goal);
  await change("PUT", `${MARISA_C}/selected-challenge`, goal);
  const before = await page("/api/categories");

  expect(await page("/api/categories", "second")).toEqual({ categories: [] });
  const none = { runs: [], more: false };
  expect(await page(`/api/categories/${MARISA_C}/runs`, "second")).toEqual(none);
  expect(await change("POST", `${MARISA_C}/challenges`, goal, "second")).toBe(404);
  // After playing it too, there is still nothing to see of the other person.
  const [own] = await play([{ ...marisaC, started: "2020-01-01T00:00:00Z" }], "second");
  expect(await page(`/api/categories/${MARISA_C}/runs`, "second")).toMatchObject({
    runs: [{ id: own }],
  });
  expect(await page(`/api/categories/${MARISA_C}/runs?before=${id}`, "second")).toEqual(none);
  expect(await change("PUT", `${MARISA_C}/selected-challenge`, goal, "second")).toBe(404);
  const clear = [{ goal: ["clear"], selected: true }];
  expect(await change("PUT", `${MARISA_C}/selected-challenge`, ["clear"], "second")).toEqual(clear);
  await change("POST", `${MARISA_C}/challenges`, ["clear", "no_bomb"], "second");
  await change("PUT", `${MARISA_C}/selected-challenge`, ["clear", "no_bomb"], "second");
  // The goal of the other person does not take the own selection away.
  expect(await change("PUT", `${MARISA_C}/selected-challenge`, goal, "second")).toBe(404);
  expect(await page("/api/categories", "second")).toMatchObject({
    categories: [{ challenges: [{ selected: false }, { selected: true }] }],
  });
  expect(await page("/api/categories")).toEqual(before);

  for (const [user, status] of [
    ["", 401],
    ["stranger", 403],
  ] as const) {
    expect(await page("/api/categories", user)).toBe(status);
    expect(await page(`/api/categories/${MARISA_C}/runs`, user)).toBe(status);
    expect(await change("POST", `${MARISA_C}/challenges`, goal, user)).toBe(status);
    expect(await change("PUT", `${MARISA_C}/selected-challenge`, goal, user)).toBe(status);
  }
  const foreign = await app.request(
    `${ORIGIN}/api/categories/${MARISA_C}/challenges`,
    { method: "POST", headers: { cookie: "allowed" }, body: JSON.stringify({ goal }) },
    env,
  );
  expect(foreign.status).toBe(403);
});

test("a run from before there were categories gets one when it is analyzed again", async () => {
  const [id] = await play([marisaC]);
  // What version 1 left behind.
  db.exec(
    `update "run" set "analysisVersion" = 1, "updatedAt" = '2026-01-01', "category" = null, "kind" = null, "startedAt" = null,
     "summary" = json_remove("summary", '$.category', '$.started')`,
  );
  expect(await page("/api/categories")).toEqual({ categories: [] });
  await page(`/api/runs/${id}`);
  await work();
  expect(await page("/api/categories")).toMatchObject({
    categories: [{ id: MARISA_C, lastStartedAt: "2027-01-01T03:00:00.000Z" }],
  });
  expect(notices).toHaveLength(1);
});
