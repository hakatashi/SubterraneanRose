import type { DatabaseSync } from "node:sqlite";
import { makeSignature } from "better-auth/crypto";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import app from "../worker/app.ts";
import { getAuth } from "../worker/auth.ts";
import type { Env } from "../worker/env.ts";
import { migratedDatabase, testEnv } from "./support.ts";

const APP = "https://app.test";
const MOD = "https://mod.test";
/** Of "x" */
const SHA256 = "2d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881";
const RUN = "/v1/runs/01941f29-7c00-7000-8000-000000000001";
let db: DatabaseSync;
let env: Env;
let received: string[];
/** Cookies of two people who are logged in. */
let alice: string;
let bob: string;

async function logIn(id: string, email: string): Promise<string> {
  db.prepare(
    `insert into "user" ("id", "name", "email", "emailVerified", "createdAt", "updatedAt") values (?, ?, ?, 1, ?, ?)`,
  ).run(id, id, email, "2026-01-01", "2026-01-01");
  const { internalAdapter, authCookies, secret } = await getAuth(env).$context;
  const { token } = await internalAdapter.createSession(id);
  return `${authCookies.sessionToken.name}=${encodeURIComponent(`${token}.${await makeSignature(token, secret)}`)}`;
}

beforeEach(async () => {
  vi.useFakeTimers({ toFake: ["Date"] });
  db = migratedDatabase();
  received = [];
  env = testEnv(db, {
    BUCKET: {
      head: async () => null,
      put: async (key: string, _: unknown, { sha256, customMetadata }: R2PutOptions) => {
        received.push(key);
        return { checksums: { sha256: Buffer.from(sha256 as string, "hex") }, customMetadata };
      },
    } as unknown as R2Bucket,
    QUEUE: { send: async () => {} } as unknown as Env["QUEUE"],
  });
  alice = await logIn("alice", "allowed@example.com");
  bob = await logIn("bob", "second@example.com");
});
afterEach(() => vi.useRealTimers());

const later = (seconds: number) => vi.setSystemTime(Date.now() + seconds * 1000);
const mod = (path: string, body?: unknown) =>
  app.request(
    `${MOD}${path}`,
    { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) },
    env,
  );
const web = (cookie: string, method: string, path: string, body?: unknown) =>
  app.request(
    `${APP}${path}`,
    {
      method,
      headers: { cookie, origin: APP, "content-type": "application/json" },
      ...(body ? { body: JSON.stringify(body) } : {}),
    },
    env,
  );
const send = async (token: string) =>
  (
    await app.request(
      `${MOD}${RUN}`,
      {
        method: "PUT",
        body: "x",
        headers: {
          authorization: `Bearer ${token}`,
          "content-length": "1",
          "x-content-sha256": SHA256,
        },
      },
      env,
    )
  ).status;

interface Code {
  deviceCode: string;
  userCode: string;
  verificationUrl: string;
  expiresIn: number;
  interval: number;
}
const request = async () => (await (await mod("/v1/device/code")).json()) as Code;
const open = (cookie: string, { userCode }: Code) =>
  web(cookie, "GET", `/api/auth/device?user_code=${userCode}`);
const approve = (cookie: string, { userCode }: Code, name = "Desktop") =>
  web(cookie, "POST", "/api/devices/approve", { userCode, name });
/** Waits for the polling interval first. */
const redeem = async ({ deviceCode }: Code) => {
  later(6);
  const res = await mod("/v1/device/token", { deviceCode });
  return { status: res.status, ...((await res.json()) as { token?: string; error?: string }) };
};
async function pair(cookie: string, name?: string): Promise<string> {
  const code = await request();
  await open(cookie, code);
  expect((await approve(cookie, code, name)).status).toBe(200);
  return (await redeem(code)).token!;
}
const devices = async (cookie: string) =>
  (
    (await (await web(cookie, "GET", "/api/devices")).json()) as {
      devices: { id: string; name: string; lastUsedAt: string | null }[];
    }
  ).devices;

test("an approved code becomes a token that can send runs", async () => {
  const code = await request();
  expect(code).toMatchObject({
    verificationUrl: `${APP}/device?user_code=${code.userCode}`,
    expiresIn: 600,
    interval: 5,
  });
  expect(await redeem(code)).toEqual({ status: 400, error: "authorization_pending" });
  expect(await (await open(alice, code)).json()).toMatchObject({ status: "pending" });
  expect(await redeem(code)).toEqual({ status: 400, error: "authorization_pending" });
  expect((await approve(alice, code, " My PC ")).status).toBe(200);
  const { token } = await redeem(code);
  expect(token).toMatch(/^throse_[\w-]{43}$/);
  expect(await send(token!)).toBe(202);
  expect(received).toEqual([expect.stringMatching(/^runs\/alice\//)]);
  expect(await devices(alice)).toMatchObject([{ name: "My PC", lastUsedAt: expect.any(String) }]);
  // The code works only once.
  expect(await redeem(code)).toEqual({ status: 400, error: "invalid_grant" });
});

test("pairing creates no session, and the token is only stored as a hash", async () => {
  const sessions = () => db.prepare(`select count(*) as n from "session"`).get()!.n;
  const before = sessions();
  const token = await pair(alice);
  expect(sessions()).toBe(before);
  const tables = db
    .prepare(`select name from sqlite_master where type = 'table'`)
    .all()
    .map((t) => String(t.name));
  for (const table of tables) {
    expect(JSON.stringify(db.prepare(`select * from "${table}"`).all())).not.toContain(
      token.slice("throse_".length),
    );
  }
  expect(JSON.stringify(await devices(alice))).not.toMatch(/hash/i);
});

test("the standard ways to get a code, a session or an approval are closed", async () => {
  const code = await request();
  await open(alice, code);
  const grant = {
    grant_type: "urn:ietf:params:oauth:grant-type:device_code",
    device_code: code.deviceCode,
    client_id: "throse",
  };
  for (const suffix of ["", "/"]) {
    expect(
      (await web(alice, "POST", `/api/auth/device/approve${suffix}`, { userCode: code.userCode }))
        .status,
    ).toBe(404);
    expect(
      (
        await web("", "POST", `/api/auth/device/code${suffix}`, {
          client_id: "throse",
          user_id: "alice",
        })
      ).status,
    ).toBe(404);
  }
  await approve(alice, code);
  later(6);
  for (const path of [
    "/device/token",
    "/device/token/",
    "//device/token",
    "/device/%74oken",
    "/redeem-for-device-token",
  ]) {
    const res = await web("", "POST", `/api/auth${path}`, grant);
    expect([path, res.status, res.headers.getSetCookie()]).toEqual([path, 404, []]);
  }
  expect((await redeem(code)).token).toBeTruthy();
});

test("the token works nowhere else, and a session cannot send runs", async () => {
  const token = await pair(alice);
  const cookieName = alice.split("=")[0];
  for (const headers of [
    { authorization: `Bearer ${token}` },
    { cookie: `${cookieName}=${token}` },
  ] as Record<string, string>[]) {
    const status = async (method: string, path: string) =>
      (await app.request(`${APP}${path}`, { method, headers: { ...headers, origin: APP } }, env))
        .status;
    for (const [method, path] of [
      ["GET", "/api/devices"],
      ["DELETE", "/api/devices/x"],
      ["POST", "/api/devices/approve"],
      ["GET", "/api/diagnostics"],
      ["POST", "/api/diagnostics"],
      ["GET", "/api/diagnostics/runs/x"],
      ["GET", "/api/runs"],
      ["GET", "/api/runs/x"],
      ["GET", "/api/auth/list-sessions"],
    ] as const) {
      expect([path, await status(method, path)]).toEqual([path, 401]);
    }
    expect(
      await (await app.request(`${APP}/api/auth/get-session`, { headers }, env)).json(),
    ).toBeNull();
  }
  // Sending is all that the domain of the MOD accepts with a token.
  expect(
    (await app.request(`${MOD}${RUN}`, { headers: { authorization: `Bearer ${token}` } }, env))
      .status,
  ).toBe(404);
  const withSession = await app.request(
    `${MOD}${RUN}`,
    {
      method: "PUT",
      body: "x",
      headers: { cookie: alice, origin: APP, "content-length": "1", "x-content-sha256": SHA256 },
    },
    env,
  );
  expect(withSession.status).toBe(401);
  const sessionToken = decodeURIComponent(alice.split("=")[1]!);
  for (const wrong of [
    "",
    "x",
    sessionToken,
    sessionToken.split(".")[0]!,
    `${token}x`,
    `throse_${"A".repeat(43)}`,
  ]) {
    expect(await send(wrong)).toBe(401);
  }
});

test("a revoked token stops working, and other PCs go on", async () => {
  const [first, second] = [await pair(alice, "First"), await pair(alice, "Second")];
  const { id } = (await devices(alice)).find((d) => d.name === "First")!;
  expect((await web(alice, "DELETE", `/api/devices/${id}`)).status).toBe(200);
  expect(await send(first)).toBe(401);
  expect(await send(second)).toBe(202);
  expect((await devices(alice)).map((d) => d.name)).toEqual(["Second"]);
});

test("nobody can see or revoke the PC of another person", async () => {
  const token = await pair(alice);
  const [device] = await devices(alice);
  expect(await devices(bob)).toEqual([]);
  expect((await web(bob, "DELETE", `/api/devices/${device!.id}`)).status).toBe(404);
  expect((await web("", "DELETE", `/api/devices/${device!.id}`)).status).toBe(401);
  const foreign = await app.request(
    `${APP}/api/devices/${device!.id}`,
    { method: "DELETE", headers: { cookie: alice, origin: MOD } },
    env,
  );
  expect(foreign.status).toBe(403);
  expect(await send(token)).toBe(202);
});

test("nobody can approve or deny the PC that another person is pairing", async () => {
  const code = await request();
  await open(alice, code);
  await open(bob, code);
  expect((await approve(bob, code, "Bob's")).status).toBe(400);
  expect(
    (await web(bob, "POST", "/api/auth/device/deny", { userCode: code.userCode })).status,
  ).toBe(403);
  expect((await approve("", code)).status).toBe(401);
  expect(await redeem(code)).toMatchObject({ error: "authorization_pending" });
  expect((await approve(alice, code, "Alice's")).status).toBe(200);
  // An answer cannot be changed.
  expect((await approve(alice, code, "Other")).status).toBe(400);
  await redeem(code);
  expect(await devices(bob)).toEqual([]);
  expect(await devices(alice)).toMatchObject([{ name: "Alice's" }]);
});

test("a code cannot be approved without opening the page, from another site or without a name", async () => {
  const code = await request();
  expect((await approve(alice, code)).status).toBe(400);
  await open(alice, code);
  for (const name of ["", "  ", "x".repeat(51)]) {
    expect((await approve(alice, code, name)).status).toBe(400);
  }
  const foreign = await app.request(
    `${APP}/api/devices/approve`,
    {
      method: "POST",
      headers: { cookie: alice, origin: "https://evil.test" },
      body: JSON.stringify({ userCode: code.userCode, name: "x" }),
    },
    env,
  );
  expect(foreign.status).toBe(403);
  expect(await redeem(code)).toMatchObject({ error: "authorization_pending" });
});

test("denied, expired and unknown codes give no token", async () => {
  const denied = await request();
  await open(alice, denied);
  expect(
    (await web(alice, "POST", "/api/auth/device/deny", { userCode: denied.userCode })).status,
  ).toBe(200);
  expect(await redeem(denied)).toEqual({ status: 400, error: "access_denied" });

  const expired = await request();
  await open(alice, expired);
  await approve(alice, expired);
  later(601);
  expect(await redeem(expired)).toEqual({ status: 400, error: "expired_token" });

  expect(await redeem({ ...expired, deviceCode: "unknown" })).toEqual({
    status: 400,
    error: "invalid_grant",
  });
  for (const body of [undefined, {}, { deviceCode: 1 }]) {
    expect((await mod("/v1/device/token", body)).status).toBe(400);
  }
  expect(await devices(alice)).toEqual([]);
});

test("asking too often is refused", async () => {
  const code = await request();
  await redeem(code);
  expect(await (await mod("/v1/device/token", { deviceCode: code.deviceCode })).json()).toEqual({
    error: "slow_down",
  });
  for (const name of ["DEVICE_CODE_LIMITER", "DEVICE_TOKEN_LIMITER"] as const) {
    env[name] = { limit: async () => ({ success: false }) };
  }
  expect((await mod("/v1/device/code")).status).toBe(429);
  expect((await mod("/v1/device/token", { deviceCode: code.deviceCode })).status).toBe(429);
});

test("the limits count per address, and per /64 network for IPv6", async () => {
  const keys: string[] = [];
  for (const name of ["DEVICE_CODE_LIMITER", "DEVICE_TOKEN_LIMITER"] as const) {
    env[name] = { limit: async ({ key }) => (keys.push(key), { success: false }) };
  }
  const keyOf = async (path: string, address: string) => {
    await app.request(
      `${MOD}${path}`,
      { method: "POST", headers: { "cf-connecting-ip": address } },
      env,
    );
    return keys.pop();
  };
  for (const path of ["/v1/device/code", "/v1/device/token"]) {
    expect(await keyOf(path, "192.0.2.1")).toBe("192.0.2.1");
    expect(await keyOf(path, "192.0.2.2")).toBe("192.0.2.2");
    const network = await keyOf(path, "2001:db8:0:1::1");
    expect(await keyOf(path, "2001:db8:0:1:ffff::2")).toBe(network);
    expect(await keyOf(path, "2001:db8:0:2::1")).not.toBe(network);
  }
});

test("codes that nobody redeemed are deleted a day after they expired", async () => {
  const codes = () => db.prepare(`select count(*) as n from "deviceCode"`).get()!.n;
  await request();
  later(23 * 60 * 60);
  await request();
  expect(codes()).toBe(2);
  later(2 * 60 * 60);
  await request();
  expect(codes()).toBe(2);
});

test("removing someone from the list stops their PCs", async () => {
  const token = await pair(alice);
  env = { ...env, ALLOWED_EMAILS: "second@example.com" };
  expect(await send(token)).toBe(403);
  expect(received).toEqual([]);
});

test("the last use is recorded once a day", async () => {
  const token = await pair(alice);
  const lastUse = async () => Date.parse((await devices(alice))[0]!.lastUsedAt!);
  await send(token);
  const first = await lastUse();
  later(60 * 60);
  await send(token);
  expect(await lastUse()).toBe(first);
  later(24 * 60 * 60);
  await send(token);
  expect(await lastUse()).toBeGreaterThan(first);
});
