import { readFileSync } from "node:fs";
import type { DatabaseSync } from "node:sqlite";
import { gzipSync } from "node:zlib";
import { beforeEach, expect, test, vi } from "vitest";
import app from "../worker/app.ts";
import type { Env, RunMessage } from "../worker/env.ts";
import { MAX_RETRIES, MAX_UPLOAD_BYTES, processRun } from "../worker/runs.ts";
import { migratedDatabase, testEnv } from "./support.ts";

// The login itself is tested in auth.test.ts. Here, the cookie is the ID of the user.
vi.mock("../worker/auth.ts", async (original) => ({
  ...(await original<typeof import("../worker/auth.ts")>()),
  getAuth: () => ({
    api: {
      getSession: async ({ headers }: { headers: Headers }) => {
        const id = headers.get("cookie");
        return { headers: new Headers(), response: id && { user: { id, email: `${id}@example.com` } } };
      },
    },
  }),
}));

const ORIGIN = "https://app.test";
const ID = "01941f29-7c00-7000-8000-000000000001";
const wasm = new WebAssembly.Module(readFileSync(new URL("../../../target/wasm32-unknown-unknown/release/subrose_analysis.wasm", import.meta.url)));
const sample = (name: string) => gzipSync(readFileSync(new URL(`../../../packages/event-format/samples/${name}`, import.meta.url)));

let db: DatabaseSync;
let env: Env;
let objects: Map<string, Uint8Array>;
let queue: RunMessage[];
let notices: string[];

/** The part of D1 that the Worker uses. */
function d1(db: DatabaseSync) {
  return {
    prepare: (sql: string) => ({
      bind: (...values: (string | number | null)[]) => ({
        first: async () => db.prepare(sql).get(...values) ?? null,
        run: async () => ({ meta: { changes: Number(db.prepare(sql).run(...values).changes) } }),
      }),
    }),
  } as unknown as D1Database;
}

beforeEach(() => {
  db = migratedDatabase();
  for (const id of ["allowed", "second"]) {
    db.prepare(`insert into "user" ("id", "name", "email", "emailVerified", "createdAt", "updatedAt") values (?, ?, ?, 1, '', '')`).run(id, id, `${id}@example.com`);
  }
  objects = new Map();
  queue = [];
  notices = [];
  env = testEnv(db, {
    DB: d1(db),
    BUCKET: {
      async put(key: string, value: ReadableStream | string, options?: R2PutOptions) {
        if (options?.onlyIf && objects.has(key)) return null;
        objects.set(key, new Uint8Array(await new Response(value).arrayBuffer()));
      },
      async get(key: string) {
        const data = objects.get(key);
        if (!data) return null;
        const response = new Response(data.slice());
        return { body: response.body, json: () => response.json() };
      },
    } as unknown as R2Bucket,
    QUEUE: { send: async (message: RunMessage) => void queue.push(message) } as unknown as Env["QUEUE"],
    NOTIFIER: { getByName: (user: string) => ({ notifyRun: async (id: string) => void notices.push(`${user} ${id}`) }) } as unknown as Env["NOTIFIER"],
  });
});

const url = (id = ID) => `${ORIGIN}/api/diagnostics/runs/${id}`;
const send = (body: Uint8Array, { user = "allowed", id = ID, headers = {} }: { user?: string; id?: string; headers?: Record<string, string> } = {}) =>
  app.request(url(id), {
    method: "PUT", body: body as BodyInit,
    headers: { cookie: user, origin: ORIGIN, "content-length": String(body.length), ...headers },
  }, env);
/** The ID that the server gave to the run of a user. */
const idOf = (user: string) => db.prepare(`select "id" from "run" where "userId" = ?`).get(user)?.id as string;
const read = async (user = "allowed", id = idOf(user)) => {
  const res = await app.request(url(id), { headers: { cookie: user } }, env);
  return res.ok ? ((await res.json()) as Record<string, any>) : res.status;
};
const work = async (attempts = 1) => {
  for (const message of queue.splice(0)) await processRun(env, wasm, message, attempts);
};

test("a log is stored, analyzed and announced", async () => {
  const log = sample("gameover-continue.log");
  const res = await send(log);
  expect(res.status).toBe(202);
  const { id } = (await res.json()) as { id: string };
  expect(id).not.toBe(ID);
  expect(await read()).toMatchObject({ status: "pending", summary: null, detail: null });
  expect(objects.get(`runs/allowed/${ID}/log.gz`)).toEqual(new Uint8Array(log));
  await work();
  expect(await read()).toMatchObject({
    status: "done", error: null, analysisVersion: 0,
    summary: { end: "gameover", misses: 2, bombs: 1 },
    detail: { stages: [{ stage: 1, misses: 2, bombs: 1 }] },
  });
  expect(notices).toEqual([`allowed ${id}`]);
});

test("sending a run again keeps the first log", async () => {
  const ids = [];
  for (const name of ["gameover-continue.log", "continued.log"]) ids.push(((await (await send(sample(name))).json()) as { id: string }).id);
  expect(ids[0]).toBe(ids[1]);
  await work();
  expect(await read()).toMatchObject({ status: "done", summary: { end: "gameover" } });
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

test.each([
  ["not-a-log.log", "invalid_log"],
  ["newer-version.log", "unsupported_version"],
])("%s is kept and marked as failed without retrying", async (name, error) => {
  await send(sample(name));
  await work();
  expect(await read()).toMatchObject({ status: "failed", error });
  expect(objects.has(`runs/allowed/${ID}/log.gz`)).toBe(true);
  expect(notices).toHaveLength(1);
});

test("a log that expands too much is marked as failed", async () => {
  await send(gzipSync(Buffer.alloc(33_000_000)));
  await work();
  expect(await read()).toMatchObject({ status: "failed", error: "too_large" });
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

test("a failure after sending a run again keeps the earlier result", async () => {
  await send(sample("gameover-continue.log"));
  await work();
  await send(sample("gameover-continue.log"));
  objects.delete(`runs/allowed/${ID}/log.gz`);
  await expect(work(MAX_RETRIES + 1)).rejects.toThrow();
  expect(await read()).toMatchObject({ status: "done", error: null, summary: { end: "gameover" } });
  expect(notices).toHaveLength(1);
});

test("a success at the last attempt replaces the failure", async () => {
  await send(sample("continued.log"));
  await work(MAX_RETRIES + 1);
  expect(await read()).toMatchObject({ status: "done", error: null });
});

test("a failed notification does not fail the analysis", async () => {
  env.NOTIFIER = { getByName: () => ({ notifyRun: async () => { throw new Error("down"); } }) } as unknown as Env["NOTIFIER"];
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
  expect(await status({ headers: { origin: "https://evil.test" } })).toBe(403);
  expect(await status({ id: "..%2Fx" })).toBe(400);
  expect(await status({ headers: { "content-length": "" } })).toBe(411);
  expect(await status({ headers: { "content-length": String(MAX_UPLOAD_BYTES + 1) } })).toBe(413);
  expect((await app.request(`https://mod.test/api/diagnostics/runs/${ID}`, { method: "PUT" }, env)).status).toBe(404);
  expect([objects.size, queue.length]).toEqual([0, 0]);
});

test("notifications need a WebSocket request from the own site and a login", async () => {
  const status = async (headers: Record<string, string>) => (await app.request(`${ORIGIN}/api/notifications`, { headers }, env)).status;
  expect(await status({ cookie: "allowed", origin: ORIGIN })).toBe(426);
  expect(await status({ cookie: "allowed", upgrade: "websocket", origin: "https://evil.test" })).toBe(403);
  expect(await status({ cookie: "allowed", upgrade: "websocket" })).toBe(403);
  expect(await status({ upgrade: "websocket", origin: ORIGIN })).toBe(401);
});
