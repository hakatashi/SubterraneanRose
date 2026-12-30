// Sends logs through the pipeline of the staging environment (docs/procedures/pipeline-on-staging.md).
// Usage: SESSION_COOKIE='<name>=<value>' node scripts/measure-pipeline.ts [origin] [number of large logs]
import { readFileSync } from "node:fs";
import { isDeepStrictEqual } from "node:util";
import { gzipSync } from "node:zlib";

const [origin = "https://subrose-dev.hakatashi.com", count = "20"] = process.argv.slice(2);
const cookie = process.env.SESSION_COOKIE;
if (!cookie) throw new Error("SESSION_COOKIE is not set");
const SAMPLES = new URL("../../../packages/event-format/samples/", import.meta.url);
const headers = { cookie, origin };
/** A bit less than retry_delay in wrangler.jsonc. A notification that takes longer means that an attempt failed. */
const RETRY_MS = 9000;
let failures = 0;

function report(ok: boolean, text: string) {
  if (!ok) failures++;
  console.log(ok ? "ok    " : "FAILED", text);
}

/** About the size and the number of rows of a log of 6 stages of th11, with made-up values. */
function largeLog(): string {
  let seed = 1;
  const random = (n: number) => (seed = (seed * 48271) % 2147483647) % n;
  const [header] = readFileSync(new URL("continued.log", SAMPLES), "utf8").split("\n");
  const rows = [header!];
  let tick = 600;
  for (let stage = 1; stage <= 6; stage++) {
    for (let frame = 1; frame <= 15_000; frame++, tick++) {
      const now: string[] = [];
      if (frame === 1) now.push("ecl\t0\t6bc4608d", "player\t1", "lives\t2", "bombing\t0");
      if (random(9) === 0) now.push(`keys\t${random(512)}`);
      if (random(40) === 0) now.push(`main\t0\t${random(90_000)}\t${random(5000)}.000`);
      if (frame === 9000) now.push("miss\tplayer=4>2\tlives=2>1\tpower=40>20\tbombing=0");
      if (frame % 10 === 0) {
        now.push(`sample\t${tick * 97}\t5000000\t0\t${tick >> 5}\t${random(80)}\t${random(368) - 184}.${100 + random(900)}\t${random(448)}.${100 + random(900)}`);
        if (frame > 7500) now.push(`boss_hp\t0\t${random(20_000)}`, `timer\t${3600 - (frame % 3600)}`);
      }
      if (now.length) rows.push(`f\t${tick}\t${stage}\t${frame}`, ...now);
    }
  }
  return `${rows.join("\n")}\nend\tclear\n`;
}

/** When the notification of each run arrived. It can be earlier than the response that tells the ID. */
const arrived = new Map<string, number>();
const describe = (notice: number | null) =>
  notice === null ? " (no notification)" : notice >= RETRY_MS ? ` (retried, ${(notice / 1000).toFixed(0)} s)` : "";
const waiting = new Map<string, () => void>();
// Node.js accepts headers here, unlike browsers.
const socket = new WebSocket(`${origin.replace(/^http/, "ws")}/api/notifications`, { headers } as unknown as string[]);
await new Promise<void>((resolve, reject) => {
  socket.addEventListener("open", () => resolve());
  socket.addEventListener("error", () => reject(new Error("Could not connect to the notifications. Is the cookie still valid?")));
});
socket.addEventListener("message", ({ data }) => {
  const { id } = JSON.parse(String(data)) as { id: string };
  if (!arrived.has(id)) arrived.set(id, performance.now());
  waiting.get(id)?.();
});

/** Sends a log and waits for the notification. Returns the result and the times in milliseconds. */
async function run(body: Uint8Array, { timeout = 60_000, clientRunId = crypto.randomUUID() as string } = {}) {
  const start = performance.now();
  const sent = await fetch(`${origin}/api/diagnostics/runs/${clientRunId}`, { method: "PUT", body: body as BodyInit, headers });
  if (!sent.ok) throw new Error(`Sending failed: ${sent.status} ${await sent.text()}`);
  const accepted = performance.now();
  const { id } = (await sent.json()) as { id: string };
  if (!arrived.has(id)) {
    await new Promise<void>((resolve) => {
      const timer = setTimeout(resolve, timeout);
      waiting.set(id, () => (clearTimeout(timer), resolve()));
    });
  }
  const at = arrived.get(id) ?? null;
  const result = (await (await fetch(`${origin}/api/diagnostics/runs/${id}`, { headers })).json()) as Record<string, any>;
  return { id, result, upload: accepted - start, notice: at === null ? null : at - accepted };
}

const anonymous = await fetch(`${origin}/api/diagnostics/runs/${crypto.randomUUID()}`, { method: "PUT", body: "x", headers: { origin } });
report(anonymous.status === 401, `without a login: ${anonymous.status}`);

// Not gzip, so that every attempt throws an exception. This takes about 30 seconds, so it runs alongside the rest.
const breaking = run(Buffer.from("not gzip"), { timeout: 180_000 });

const expected = JSON.parse(readFileSync(new URL("expected.json", SAMPLES), "utf8")) as Record<string, { status: string }>;
for (const [name, { status, ...summary }] of Object.entries(expected)) {
  const { result, notice } = await run(gzipSync(readFileSync(new URL(name, SAMPLES))));
  const ok = status === "ok"
    ? result.status === "done" && isDeepStrictEqual(result.summary, summary) && Array.isArray(result.detail?.stages)
    : result.status === "failed" && result.error === (status === "invalid" ? "invalid_log" : status);
  report(ok && notice !== null && notice < RETRY_MS, `${name}: ${result.status} ${result.error ?? ""}${describe(notice)}`);
}

// The first log has to survive when the same run is sent again.
const clientRunId = crypto.randomUUID();
const [first, second] = ["gameover-continue.log", "continued.log"].map((name) => gzipSync(readFileSync(new URL(name, SAMPLES))));
const before = await run(first!, { clientRunId });
arrived.delete(before.id);
const after = await run(second!, { clientRunId });
report(after.id === before.id && after.notice !== null && after.result.status === "done" && after.result.summary.end === "gameover",
  "sending the same run again keeps the first log");

const text = largeLog();
const large = gzipSync(text);
console.log(`Large log: ${text.length} bytes, ${large.length} compressed, ${text.split("\n").length - 1} rows`);
const times: { upload: number; notice: number }[] = [];
for (let i = 0; i < Number(count); i++) {
  const { id, result, upload, notice } = await run(large);
  if (result.status !== "done" || notice === null || notice >= RETRY_MS) report(false, `large log ${id}: ${result.status} ${result.error ?? ""}${describe(notice)}`);
  else times.push({ upload, notice });
}
report(times.length === Number(count), `${times.length} of ${count} large logs analyzed at the first attempt and announced`);
for (const key of ["upload", "notice"] as const) {
  const v = times.map((t) => t[key]).sort((a, b) => a - b);
  if (v.length) console.log(`${key} (ms): median ${v[v.length >> 1]!.toFixed(0)}, max ${v.at(-1)!.toFixed(0)}`);
}

console.log("Waiting for the broken file to use up its attempts");
const broken = await breaking;
report(broken.result.status === "failed" && broken.result.error === "internal_error" && (broken.notice ?? 0) > 2 * RETRY_MS,
  `broken file: ${broken.result.status} ${broken.result.error ?? ""} after ${((broken.notice ?? NaN) / 1000).toFixed(0)} s`);

socket.close();
process.exitCode = failures ? 1 : 0;
