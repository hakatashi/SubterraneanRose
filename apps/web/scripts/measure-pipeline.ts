// Sends logs through the pipeline of the staging environment (docs/procedures/pipeline-on-staging.md).
// Usage: SESSION_COOKIE='<name>=<value>' node scripts/measure-pipeline.ts [origin of the pages] [origin for the MOD] [number of large logs]
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { isDeepStrictEqual } from "node:util";
import { gzipSync } from "node:zlib";

const [
  origin = "https://subrose-dev.hakatashi.com",
  modOrigin = "https://throse-dev.hakatashi.com",
  count = "20",
] = process.argv.slice(2);
const cookie = process.env.SESSION_COOKIE;
if (!cookie) {
  throw new Error("SESSION_COOKIE is not set");
}
const SAMPLES = new URL("../../../packages/event-format/samples/", import.meta.url);
const headers = { cookie, origin };
/** A bit less than retry_delay in wrangler.jsonc. A notification that takes longer means that an attempt failed. */
const RETRY_MS = 9000;
let failures = 0;

function report(ok: boolean, text: string) {
  if (!ok) {
    failures++;
  }
  console.log(ok ? "ok    " : "FAILED", text);
}

interface StageFiles {
  files: { layout: string; size: number; regions: { at: number; script?: true }[] }[];
}
const { stages: STAGES } = JSON.parse(
  readFileSync(new URL("../../../packages/sections/th11.json", import.meta.url), "utf8"),
) as { stages: StageFiles[] };

/** About the size and the number of rows of a log of 6 stages of th11, with made-up values. */
function largeLog(): string {
  let seed = 1;
  const random = (n: number) => (seed = (seed * 48271) % 2147483647) % n;
  const [header] = readFileSync(new URL("continued.log", SAMPLES), "utf8").split("\n");
  const rows = [header!];
  let tick = 600;
  for (let stage = 1; stage <= 6; stage++) {
    // Real scripts, so that the analysis has to find the sections.
    const { layout, size, regions } = STAGES[stage - 1]!.files[0]!;
    const script = regions.find((r) => r.script)!.at;
    for (let frame = 1; frame <= 15_000; frame++, tick++) {
      const now: string[] = [];
      if (frame === 1) {
        now.push(`ecl\t0\t${layout}`, "player\t1", "lives\t2", "bombing\t0");
      }
      if (random(9) === 0) {
        now.push(`keys\t${random(512)}`);
      }
      if (random(40) === 0) {
        now.push(`main\t0\t${script + random(size - script)}\t${random(5000)}.000`);
        if (frame > 7500) {
          now.push(`boss\t0\t0\t${regions[random(regions.length)]!.at}`);
        }
      }
      if (frame === 9000) {
        now.push("miss\tplayer=4>2\tlives=2>1\tpower=40>20\tbombing=0");
      }
      if (frame % 10 === 0) {
        now.push(
          `sample\t${tick * 97}\t5000000\t0\t${tick >> 5}\t${random(80)}\t${random(368) - 184}.${100 + random(900)}\t${random(448)}.${100 + random(900)}`,
        );
        if (frame > 7500) {
          now.push(`boss_hp\t0\t${random(20_000)}`, `timer\t0\t${3600 - (frame % 3600)}`);
        }
      }
      if (now.length) {
        rows.push(`f\t${tick}\t${stage}\t${frame}`, ...now);
      }
    }
  }
  return `${rows.join("\n")}\nend\tclear\n`;
}

interface Device {
  id: string;
  name: string;
}
const post = (url: string, body?: object, extra?: Record<string, string>) =>
  fetch(url, {
    method: "POST",
    headers: { "content-type": "application/json", ...extra },
    body: JSON.stringify(body ?? {}),
  });

/** Does what the sender and the approval page do. Returns the token of the new PC. */
async function pair(name: string): Promise<string> {
  const code = (await (await post(`${modOrigin}/v1/device/code`)).json()) as {
    deviceCode: string;
    userCode: string;
    verificationUrl: string;
    interval: number;
  };
  const redeem = async () => {
    await new Promise((resolve) => setTimeout(resolve, code.interval * 1000 + 500));
    return (await (
      await post(`${modOrigin}/v1/device/token`, { deviceCode: code.deviceCode })
    ).json()) as { token?: string; error?: string };
  };
  report(
    code.verificationUrl === `${origin}/device?user_code=${code.userCode}`,
    `approval page: ${code.verificationUrl}`,
  );
  const early = await redeem();
  report(early.error === "authorization_pending", `before the approval: ${early.error}`);
  const standard = await post(
    `${origin}/api/auth/device/token`,
    {
      grant_type: "urn:ietf:params:oauth:grant-type:device_code",
      device_code: code.deviceCode,
      client_id: "throse",
    },
    { origin },
  );
  report(standard.status === 404, `standard exchange: ${standard.status}`);
  await fetch(`${origin}/api/auth/device?user_code=${code.userCode}`, { headers });
  const approved = await post(
    `${origin}/api/devices/approve`,
    { userCode: code.userCode, name },
    headers,
  );
  if (!approved.ok) {
    throw new Error(`Approving failed: ${approved.status} ${await approved.text()}`);
  }
  const { token, error } = await redeem();
  if (!token) {
    throw new Error(`No token: ${error}`);
  }
  return token;
}

const deviceName = `measure-pipeline ${crypto.randomUUID().slice(0, 8)}`;
const token = await pair(deviceName);
const authorization = `Bearer ${token}`;
const misused = await fetch(`${origin}/api/devices`, { headers: { authorization, origin } });
report(misused.status === 401, `the token on the API of the pages: ${misused.status}`);

/** When the notification of each run arrived. It can be earlier than the response that tells the ID. */
const arrived = new Map<string, number>();
const describe = (notice: number | null) =>
  notice === null
    ? " (no notification)"
    : notice >= RETRY_MS
      ? ` (retried, ${(notice / 1000).toFixed(0)} s)`
      : "";
const waiting = new Map<string, () => void>();
// Node.js accepts headers here, unlike browsers.
const socket = new WebSocket(`${origin.replace(/^http/, "ws")}/api/notifications`, {
  headers,
} as unknown as string[]);
await new Promise<void>((resolve, reject) => {
  socket.addEventListener("open", () => resolve());
  socket.addEventListener("error", () =>
    reject(new Error("Could not connect to the notifications. Is the cookie still valid?")),
  );
});
socket.addEventListener("message", ({ data }) => {
  const { id } = JSON.parse(String(data)) as { id: string };
  if (!arrived.has(id)) {
    arrived.set(id, performance.now());
  }
  waiting.get(id)?.();
});

const put = (clientRunId: string, body: Uint8Array, digestOf = body) =>
  fetch(`${modOrigin}/v1/runs/${clientRunId}`, {
    method: "PUT",
    body: body as BodyInit,
    headers: {
      authorization,
      "x-content-sha256": createHash("sha256").update(digestOf).digest("hex"),
    },
  });

/** Sends a log and waits for the notification. Returns the result and the times in milliseconds. */
async function run(
  body: Uint8Array,
  { timeout = 60_000, clientRunId = crypto.randomUUID() as string } = {},
) {
  const start = performance.now();
  const sent = await put(clientRunId, body);
  if (!sent.ok) {
    throw new Error(`Sending failed: ${sent.status} ${await sent.text()}`);
  }
  const accepted = performance.now();
  const { id } = (await sent.json()) as { id: string };
  if (!arrived.has(id)) {
    await new Promise<void>((resolve) => {
      const timer = setTimeout(resolve, timeout);
      waiting.set(id, () => (clearTimeout(timer), resolve()));
    });
  }
  const at = arrived.get(id) ?? null;
  const result = (await (
    await fetch(`${origin}/api/diagnostics/runs/${id}`, { headers })
  ).json()) as Record<string, any>;
  return { id, result, upload: accepted - start, notice: at === null ? null : at - accepted };
}

/** The status of a request that must not get through. */
const refused = async (extra: Record<string, string>) =>
  (
    await fetch(`${modOrigin}/v1/runs/${crypto.randomUUID()}`, {
      method: "PUT",
      body: "x",
      headers: extra,
    })
  ).status;
for (const [name, extra] of [
  ["without a token", {}],
  ["with a session", headers],
] as const) {
  const status = await refused(extra);
  report(status === 401, `${name}: ${status}`);
}

// Not gzip, so that every attempt throws an exception. This takes about 30 seconds, so it runs alongside the rest.
const breaking = run(Buffer.from("not gzip"), { timeout: 180_000 });

const expected = JSON.parse(readFileSync(new URL("expected.json", SAMPLES), "utf8")) as Record<
  string,
  { status: string }
>;
for (const [name, { status, ...summary }] of Object.entries(expected)) {
  const { result, notice } = await run(gzipSync(readFileSync(new URL(name, SAMPLES))));
  const ok =
    status === "ok"
      ? result.status === "done" &&
        Object.entries(summary).every(([k, v]) => isDeepStrictEqual(result.summary[k], v)) &&
        Array.isArray(result.detail?.stages)
      : result.status === "failed" &&
        result.error === (status === "invalid" ? "invalid_log" : status);
  report(
    ok && notice !== null && notice < RETRY_MS,
    `${name}: ${result.status} ${result.error ?? ""}${describe(notice)}`,
  );
}

// Any bytes are fine, because the server does not look into a replay.
const sendReplay = async (clientRunId: string, body: string, digestOf = body) =>
  answer(
    await fetch(`${modOrigin}/v1/runs/${clientRunId}/replay`, {
      method: "PUT",
      body,
      headers: {
        authorization,
        "x-content-sha256": createHash("sha256").update(digestOf).digest("hex"),
        "x-replay-state": "partial",
      },
    }),
  );

// The first log has to survive, whatever arrives for the same run afterwards.
const clientRunId = crypto.randomUUID();
const [first, second] = ["gameover-continue.log", "continued.log"].map((name) =>
  gzipSync(readFileSync(new URL(name, SAMPLES))),
);
const answer = async (response: Response) => {
  const { id, error } = (await response.json()) as { id?: string; error?: string };
  return `${response.status} ${id ?? error}`;
};
const damaged = await answer(await put(clientRunId, first!.subarray(0, 100), first));
report(damaged === "400 bad_digest", `a damaged log: ${damaged}`);
const { id } = await run(first!, { clientRunId });
const again = await answer(await put(clientRunId, first!));
report(again === `202 ${id}`, `the same log again: ${again}`);
const different = await answer(await put(clientRunId, second!));
report(different === "409 different_log", `a different log for the same run: ${different}`);
const kept = (await (
  await fetch(`${origin}/api/diagnostics/runs/${id}`, { headers })
).json()) as Record<string, any>;
report(kept.status === "done" && kept.summary.end === "gameover", "the first log stays");

const early = await sendReplay(crypto.randomUUID(), "replay");
report(early === "404 run_not_found", `a replay without a log: ${early}`);
const cut = await sendReplay(clientRunId, "rep", "replay");
report(cut === "400 bad_digest", `a damaged replay: ${cut}`);
for (const name of ["a replay", "the same replay again"]) {
  const got = await sendReplay(clientRunId, "replay");
  report(got === `202 ${id}`, `${name}: ${got}`);
}
const other = await sendReplay(clientRunId, "other");
report(other === "409 different_replay", `a different replay for the same run: ${other}`);
const replayUrl = `${origin}/api/runs/${id}/replay`;
const downloaded = await fetch(replayUrl, { headers });
report(
  (await downloaded.text()) === "replay",
  `the first replay stays: ${downloaded.headers.get("content-disposition")}`,
);
const anonymous = await fetch(replayUrl);
report(anonymous.status === 401, `the replay without a session: ${anonymous.status}`);

const text = largeLog();
const large = gzipSync(text);
console.log(
  `Large log: ${text.length} bytes, ${large.length} compressed, ${text.split("\n").length - 1} rows`,
);
const times: { upload: number; notice: number }[] = [];
for (let i = 0; i < Number(count); i++) {
  const { id, result, upload, notice } = await run(large);
  if (result.status !== "done" || notice === null || notice >= RETRY_MS) {
    report(false, `large log ${id}: ${result.status} ${result.error ?? ""}${describe(notice)}`);
  } else {
    times.push({ upload, notice });
  }
}
report(
  times.length === Number(count),
  `${times.length} of ${count} large logs analyzed at the first attempt and announced`,
);
for (const key of ["upload", "notice"] as const) {
  const v = times.map((t) => t[key]).sort((a, b) => a - b);
  if (v.length) {
    console.log(`${key} (ms): median ${v[v.length >> 1]!.toFixed(0)}, max ${v.at(-1)!.toFixed(0)}`);
  }
}

console.log("Waiting for the broken file to use up its attempts");
const broken = await breaking;
report(
  broken.result.status === "failed" &&
    broken.result.error === "internal_error" &&
    (broken.notice ?? 0) > 2 * RETRY_MS,
  `broken file: ${broken.result.status} ${broken.result.error ?? ""} after ${((broken.notice ?? NaN) / 1000).toFixed(0)} s`,
);

const { devices } = (await (await fetch(`${origin}/api/devices`, { headers })).json()) as {
  devices: Device[];
};
const device = devices.find((d) => d.name === deviceName);
const revoked = await fetch(`${origin}/api/devices/${device?.id}`, { method: "DELETE", headers });
const afterwards = await refused({ authorization });
report(revoked.ok && afterwards === 401, `after revoking the token: ${afterwards}`);

socket.close();
process.exitCode = failures ? 1 : 0;
