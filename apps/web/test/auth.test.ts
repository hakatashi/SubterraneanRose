import type { DatabaseSync } from "node:sqlite";
import { getMigrations } from "better-auth/db/migration";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import app from "../worker/app.ts";
import { authOptions, isAllowed } from "../worker/auth.ts";
import type { Env } from "../worker/env.ts";
import { migratedDatabase, testEnv } from "./support.ts";

const ORIGIN = "https://app.test";
let db: DatabaseSync;
let env: Env;

beforeEach(() => {
  db = migratedDatabase();
  env = testEnv(db);
});
afterEach(() => vi.unstubAllGlobals());

const count = (table: string) => db.prepare(`select count(*) as n from "${table}"`).get()!.n;
const cookies = (res: Response) =>
  res.headers
    .getSetCookie()
    .map((c) => c.split(";")[0])
    .join("; ");

interface Identity {
  id: string;
  email: string | null;
  verified: boolean;
}

const jwt = (claims: object) =>
  ["{}", JSON.stringify(claims), "x"].map((s) => Buffer.from(s).toString("base64url")).join(".");

/** Answers like the servers of Google and Discord. Any other request fails the test. */
function stubProviders({ id, email, verified }: Identity) {
  vi.stubGlobal("fetch", async (input: RequestInfo | URL) => {
    const url = new URL(input instanceof Request ? input.url : input);
    if (
      url.href.startsWith("https://discord.com/api/oauth2/token") ||
      url.hostname === "oauth2.googleapis.com"
    ) {
      const id_token = jwt({
        sub: id,
        email,
        email_verified: verified,
        name: "Tester",
        iss: "https://accounts.google.com",
        aud: "google-id",
      });
      return Response.json({
        access_token: "secret-access",
        refresh_token: "secret-refresh",
        id_token,
        token_type: "Bearer",
        expires_in: 3600,
      });
    }
    if (decodeURIComponent(url.href).startsWith("https://discord.com/api/users/@me")) {
      return Response.json({
        id,
        email,
        verified,
        username: "tester",
        global_name: "Tester",
        discriminator: "0",
        avatar: null,
      });
    }
    throw new Error(`Unexpected request to ${url.origin}${url.pathname}`);
  });
}

async function logIn(provider: "google" | "discord", identity: Identity, returnTo = "/login") {
  stubProviders(identity);
  const start = await app.request(
    `${ORIGIN}/api/auth/sign-in/social`,
    {
      method: "POST",
      headers: { "content-type": "application/json", origin: ORIGIN },
      body: JSON.stringify({ provider, callbackURL: returnTo, errorCallbackURL: returnTo }),
    },
    env,
  );
  expect(start.status).toBe(200);
  const target = new URL(((await start.json()) as { url: string }).url);
  expect(target.searchParams.get("redirect_uri")).toBe(`${ORIGIN}/api/auth/callback/${provider}`);
  const state = encodeURIComponent(target.searchParams.get("state")!);
  const res = await app.request(
    `${ORIGIN}/api/auth/callback/${provider}?code=x&state=${state}`,
    { headers: { cookie: cookies(start) } },
    env,
  );
  expect(res.status).toBe(302);
  return { location: new URL(res.headers.get("location")!, ORIGIN), cookie: cookies(res) };
}

const allowed: Identity = { id: "1", email: "allowed@example.com", verified: true };
const diagnostics = (cookie: string) =>
  app.request(
    `${ORIGIN}/api/diagnostics`,
    { method: "POST", headers: { cookie, origin: ORIGIN } },
    env,
  );

test("the list of allowed people", () => {
  expect(isAllowed(" A@example.com ,b@example.com", "a@EXAMPLE.com")).toBe(true);
  expect(isAllowed("a@example.com", "aa@example.com")).toBe(false);
  for (const list of [undefined, "", " , "]) {
    expect(isAllowed(list, "a@example.com")).toBe(false);
  }
  for (const email of [undefined, null, ""]) {
    expect(isAllowed("a@example.com,", email)).toBe(false);
  }
});

test.each(["google", "discord"] as const)(
  "an allowed person can log in with %s, and no provider token is stored",
  async (provider) => {
    for (let i = 0; i < 2; i++) {
      const { location, cookie } = await logIn(provider, allowed);
      expect(location.href).toBe(`${ORIGIN}/login`);
      const session = await app.request(
        `${ORIGIN}/api/auth/get-session`,
        { headers: { cookie } },
        env,
      );
      expect(await session.json()).toMatchObject({ user: { email: "allowed@example.com" } });
      // The second login updates the account instead of creating it.
      expect(db.prepare('select accessToken, refreshToken, idToken from "account"').all()).toEqual([
        { accessToken: null, refreshToken: null, idToken: null },
      ]);
    }
  },
);

test("logging in from the approval page leads back to it, with the code", async () => {
  const page = "/device?user_code=ABCDEFGH";
  expect((await logIn("google", allowed, page)).location.href).toBe(`${ORIGIN}${page}`);
  const { searchParams } = (await logIn("google", { ...allowed, email: "other@example.com" }, page))
    .location;
  expect([searchParams.get("user_code"), searchParams.get("error")]).toEqual([
    "ABCDEFGH",
    "not_allowed",
  ]);
});

test("both providers lead to the same user", async () => {
  await logIn("google", allowed);
  await logIn("discord", { ...allowed, id: "2" });
  expect([count("user"), count("account")]).toEqual([1, 2]);
});

test.each([
  ["someone not on the list", { ...allowed, email: "other@example.com" }, "not_allowed"],
  ["an unverified address", { ...allowed, verified: false }, "email_not_verified"],
])("rejects %s without creating anything", async (_, identity, error) => {
  for (const provider of ["google", "discord"] as const) {
    const { location, cookie } = await logIn(provider, identity);
    expect(location.pathname).toBe("/login");
    expect(location.searchParams.get("error")).toBe(error);
    expect(cookie).not.toMatch(/session_token=[^;]/);
  }
  expect([count("user"), count("account"), count("session")]).toEqual([0, 0, 0]);
});

test("rejects a Discord account without an address", async () => {
  const { location } = await logIn("discord", { ...allowed, email: null });
  expect(location.searchParams.get("error")).toBeTruthy();
  expect([count("user"), count("session")]).toEqual([0, 0]);
});

test("removing someone from the list stops new logins and existing sessions", async () => {
  const { cookie } = await logIn("discord", allowed);
  env = testEnv(db, { ALLOWED_EMAILS: "second@example.com" });
  expect((await diagnostics(cookie)).status).toBe(403);
  expect((await logIn("discord", allowed)).location.searchParams.get("error")).toBe("not_allowed");
});

test("logging in with a password is not possible", async () => {
  const res = await app.request(
    `${ORIGIN}/api/auth/sign-up/email`,
    {
      method: "POST",
      headers: { "content-type": "application/json", origin: ORIGIN },
      body: JSON.stringify({
        name: "x",
        email: "allowed@example.com",
        password: "long enough password",
      }),
    },
    env,
  );
  expect(res.ok).toBe(false);
  expect(count("user")).toBe(0);
});

test("diagnostics need a session and the origin of the site, and use the user's own ID", async () => {
  const put = vi.fn();
  const send = vi.fn();
  env = testEnv(db, {
    BUCKET: { put } as unknown as R2Bucket,
    QUEUE: { send } as unknown as Env["QUEUE"],
  });
  expect((await diagnostics("")).status).toBe(401);
  const { cookie } = await logIn("google", allowed);
  const foreign = await app.request(
    `${ORIGIN}/api/diagnostics`,
    { method: "POST", headers: { cookie, origin: "https://mod.test" } },
    env,
  );
  expect(foreign.status).toBe(403);
  expect(send).not.toHaveBeenCalled();
  const res = await diagnostics(cookie);
  expect(res.status).toBe(202);
  const { id } = (await res.json()) as { id: string };
  const userId = db.prepare('select id from "user"').get()!.id;
  expect(put).toHaveBeenCalledWith(`diagnostics/${String(userId)}`, id);
  expect(send).toHaveBeenCalledWith({ userId, id });
});

test("the migrations match what Better Auth expects", async () => {
  const { toBeCreated, toBeAdded } = await getMigrations(authOptions(env));
  expect([toBeCreated, toBeAdded]).toEqual([[], []]);
});
